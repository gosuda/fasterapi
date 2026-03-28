#![allow(clippy::too_many_arguments)]

use std::ffi::CString;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule};

// ---------------------------------------------------------------------------
// Embedded Python helper
//
// This module implements the core request handling pipeline for FasterAPI
// routes.  It closely follows fastapi/routing.py but imports from our
// _core modules where available, falling back to vendored fastapi for
// functions not yet ported to Rust.
//
// Key functions:
//   get_request_handler  — builds the async `app(request)` callable
//   get_websocket_app    — builds the async `app(websocket)` callable
//   serialize_response   — validates & serializes endpoint return values
//   run_endpoint_function— dispatches sync/async endpoints
//   request_response     — wraps an async handler into an ASGI app
//   websocket_session    — wraps a WebSocket handler into an ASGI app
//   APIRoute             — route descriptor with DI pre-computation
//   APIWebSocketRoute    — WebSocket route descriptor
// ---------------------------------------------------------------------------

const ROUTE_HELPER: &str = r#"
import email.message
import inspect
import json
import anyio
import traceback
import typing
from contextlib import AsyncExitStack, asynccontextmanager

# ── Imports: prefer _core, fall back to vendored fastapi ─────────────

# --- DI ---
try:
    from fasterapi._core.di import (
        get_dependant,
        get_flat_dependant,
        get_body_field,
        get_typed_return_annotation,
        _should_embed_body_fields,
    )
except ImportError:
    from fasterapi.dependencies.utils import (
        get_dependant,
        get_flat_dependant,
        get_body_field,
        get_typed_return_annotation,
        _should_embed_body_fields,
    )

# solve_dependencies and get_parameterless_sub_dependant: the vendored
# version returns a richer SolvedDependency object (with .errors,
# .background_tasks, .response) that the routing pipeline relies on.
# Our Rust solve_dependencies is a simpler variant; use the vendored one
# until the full interface is ported.
try:
    from fasterapi.dependencies.utils import (
        solve_dependencies,
        get_parameterless_sub_dependant,
        get_stream_item_type,
    )
except ImportError:
    try:
        from fasterapi.dependencies.utils import (
            solve_dependencies,
            get_parameterless_sub_dependant,
            get_stream_item_type,
        )
    except ImportError:
        solve_dependencies = None
        get_parameterless_sub_dependant = None
        get_stream_item_type = None

# --- Compat ---
try:
    from fasterapi._compat import ModelField, Undefined, lenient_issubclass
except ImportError:
    from fasterapi._compat import ModelField, Undefined, lenient_issubclass

# --- Utils ---
try:
    from fasterapi.utils import (
        is_body_allowed_for_status_code,
        create_model_field,
        generate_unique_id,
    )
except ImportError:
    from fasterapi.utils import (
        is_body_allowed_for_status_code,
        create_model_field,
        generate_unique_id,
    )

# --- Encoders ---
try:
    from fasterapi.encoders import jsonable_encoder
except ImportError:
    from fasterapi.encoders import jsonable_encoder

# --- Exceptions ---
try:
    from fasterapi._core import (
        RequestValidationError,
        ResponseValidationError,
        WebSocketRequestValidationError,
        FastAPIError,
        HTTPException,
    )
except ImportError:
    from fasterapi.exceptions import (
        RequestValidationError,
        ResponseValidationError,
        WebSocketRequestValidationError,
        FastAPIError,
        HTTPException,
    )

# --- Types from starlette / fastapi ---
from starlette.requests import Request
from starlette.responses import Response, JSONResponse
from starlette.websockets import WebSocket
from starlette.concurrency import run_in_threadpool
from starlette.routing import compile_path, get_name, Match
from starlette._exception_handler import wrap_app_handling_exceptions

# --- SSE support ---
from starlette.responses import StreamingResponse
from starlette.concurrency import iterate_in_threadpool

try:
    from fasterapi.sse import EventSourceResponse, ServerSentEvent, format_sse_event, KEEPALIVE_COMMENT
    try:
        from fasterapi.routing import _PING_INTERVAL
    except ImportError:
        from fasterapi.sse import _PING_INTERVAL
except ImportError:
        EventSourceResponse = type(None)  # type: ignore[assignment,misc]
        ServerSentEvent = type(None)
        format_sse_event = lambda **kw: b""
        _PING_INTERVAL = 15.0
        KEEPALIVE_COMMENT = b": ping\n\n"

from starlette import routing as starlette_routing

# Import Rust-backed types for isinstance checks against return annotations.
# These are NOT starlette subclasses, so we must check them separately.
try:
    import fasterapi._core as _rust_core
    _RUST_RESPONSE_TYPES = (
        getattr(_rust_core.asgi, 'Response', type(None)),
        getattr(_rust_core.asgi, 'Request', type(None)),
        getattr(_rust_core.asgi, 'WebSocket', type(None)),
    )
except Exception:
    _RUST_RESPONSE_TYPES = ()

try:
    from fasterapi import params
except ImportError:
    from fasterapi import params

try:
    from fasterapi.datastructures import Default, DefaultPlaceholder
except ImportError:
    from fasterapi.datastructures import Default, DefaultPlaceholder

# EndpointContext: a TypedDict for error messages
try:
    from fasterapi.exceptions import EndpointContext
except ImportError:
    try:
        from fasterapi.exceptions import EndpointContext
    except ImportError:
        EndpointContext = dict


# ── Endpoint context extraction (cached) ──────────────────────────────

_endpoint_context_cache = {}

def _extract_endpoint_context(func):
    func_id = id(func)
    if func_id in _endpoint_context_cache:
        return _endpoint_context_cache[func_id]
    try:
        ctx = {}
        source_file = inspect.getsourcefile(func)
        if source_file is not None:
            ctx["file"] = source_file
        line_number = inspect.getsourcelines(func)[1]
        if line_number is not None:
            ctx["line"] = line_number
        func_name = getattr(func, "__name__", None)
        if func_name is not None:
            ctx["function"] = func_name
    except Exception:
        ctx = {}
    _endpoint_context_cache[func_id] = ctx
    return ctx


# ── Response helpers ──────────────────────────────────────────────────

async def serialize_response(
    *,
    field=None,
    response_content,
    include=None,
    exclude=None,
    by_alias=True,
    exclude_unset=False,
    exclude_defaults=False,
    exclude_none=False,
    is_coroutine=True,
    endpoint_ctx=None,
    dump_json=False,
):
    if field:
        if is_coroutine:
            value, errors = field.validate(response_content, {}, loc=("response",))
        else:
            value, errors = await run_in_threadpool(
                field.validate, response_content, {}, loc=("response",)
            )
        if errors:
            ctx = endpoint_ctx or {}
            raise ResponseValidationError(
                errors=errors,
                body=response_content,
                endpoint_ctx=ctx,
            )
        serializer = field.serialize_json if dump_json else field.serialize
        return serializer(
            value,
            include=include,
            exclude=exclude,
            by_alias=by_alias,
            exclude_unset=exclude_unset,
            exclude_defaults=exclude_defaults,
            exclude_none=exclude_none,
        )
    else:
        return jsonable_encoder(response_content)


async def run_endpoint_function(*, dependant, values, is_coroutine):
    assert dependant.call is not None, "dependant.call must be a function"
    if is_coroutine:
        return await dependant.call(**values)
    else:
        return await run_in_threadpool(dependant.call, **values)


def _build_response_args(*, status_code, solved_result):
    response_args = {"background": solved_result.background_tasks}
    current_status_code = (
        status_code if status_code else solved_result.response.status_code
    )
    if current_status_code is not None:
        response_args["status_code"] = current_status_code
    if solved_result.response.status_code:
        response_args["status_code"] = solved_result.response.status_code
    return response_args


# ── request_response / websocket_session ASGI wrappers ────────────────
#
# These are modified copies of starlette's wrappers that add the
# FastAPI-specific exit stacks to the ASGI scope.

def _is_async_callable(func):
    while isinstance(func, __import__("functools").partial):
        func = func.func
    if inspect.iscoroutinefunction(func) or inspect.isasyncgenfunction(func):
        return True
    call_method = getattr(func, "__call__", None)
    return inspect.iscoroutinefunction(call_method)


def request_response(func):
    import functools

    f = (
        func
        if _is_async_callable(func)
        else functools.partial(run_in_threadpool, func)
    )

    async def app(scope, receive, send):
        request = Request(scope, receive, send)

        async def inner(scope, receive, send):
            response_awaited = False
            async with AsyncExitStack() as request_stack:
                scope["fastapi_inner_astack"] = request_stack
                async with AsyncExitStack() as function_stack:
                    scope["fastapi_function_astack"] = function_stack
                    response = await f(request)
                await response(scope, receive, send)
                response_awaited = True
            if not response_awaited:
                raise FastAPIError(
                    "Response not awaited. There's a high chance that the "
                    "application code is raising an exception and a dependency "
                    "with yield has a block with a bare except, or a block "
                    "with except Exception, and is not raising the exception "
                    "again."
                )

        await wrap_app_handling_exceptions(inner, request)(scope, receive, send)

    return app


def websocket_session(func):
    async def app(scope, receive, send):
        session = WebSocket(scope, receive=receive, send=send)

        async def inner(scope, receive, send):
            async with AsyncExitStack() as request_stack:
                scope["fastapi_inner_astack"] = request_stack
                async with AsyncExitStack() as function_stack:
                    scope["fastapi_function_astack"] = function_stack
                    await func(session)

        await wrap_app_handling_exceptions(inner, session)(scope, receive, send)

    return app


# ── get_request_handler ───────────────────────────────────────────────

def get_request_handler(
    dependant,
    body_field=None,
    status_code=None,
    response_class=None,
    response_field=None,
    response_model_include=None,
    response_model_exclude=None,
    response_model_by_alias=True,
    response_model_exclude_unset=False,
    response_model_exclude_defaults=False,
    response_model_exclude_none=False,
    dependency_overrides_provider=None,
    embed_body_fields=False,
    strict_content_type=True,
    stream_item_field=None,
):
    """Build an async callable ``app(request) -> Response``.

    This is the core request-handling pipeline: read body, solve
    dependencies, call the endpoint, serialize/validate the response.
    """
    assert dependant.call is not None, "dependant.call must be a function"
    is_coroutine = dependant.is_coroutine_callable
    is_body_form = body_field and isinstance(body_field.field_info, params.Form)

    # Resolve DefaultPlaceholder for response_class
    if isinstance(response_class, DefaultPlaceholder):
        actual_response_class = response_class.value
    elif response_class is None:
        actual_response_class = JSONResponse
    else:
        actual_response_class = response_class
    # Detect SSE streaming before entering the request handler
    is_sse_stream = lenient_issubclass(actual_response_class, EventSourceResponse)
    # Detect JSONL streaming (generator + DefaultPlaceholder response class)
    is_generator = inspect.isasyncgenfunction(dependant.call) or inspect.isgeneratorfunction(dependant.call)
    is_json_stream = is_generator and isinstance(response_class, DefaultPlaceholder)


    # Resolve DefaultPlaceholder for strict_content_type
    if isinstance(strict_content_type, DefaultPlaceholder):
        actual_strict_content_type = strict_content_type.value
    else:
        actual_strict_content_type = strict_content_type

    async def app(request):
        response = None
        # Use the inner exit stack for file cleanup (managed by request_response wrapper).
        async_exit_stack = request.scope.get('fastapi_inner_astack')
        if not isinstance(async_exit_stack, AsyncExitStack):
            async_exit_stack = AsyncExitStack()

        endpoint_ctx = (
            _extract_endpoint_context(dependant.call)
            if dependant.call
            else {}
        )

        if dependant.path:
            mount_path = request.scope.get("root_path", "").rstrip("/")
            endpoint_ctx["path"] = f"{request.method} {mount_path}{dependant.path}"

        # Read body
        try:
            body = None
            if body_field:
                if is_body_form:
                    body = await request.form()
                    async_exit_stack.push_async_callback(body.close)
                else:
                    body_bytes = await request.body()
                    if body_bytes:
                        json_body = Undefined
                        content_type_value = request.headers.get("content-type")
                        if not content_type_value:
                            if not actual_strict_content_type:
                                json_body = await request.json()
                        else:
                            message = email.message.Message()
                            message["content-type"] = content_type_value
                            if message.get_content_maintype() == "application":
                                subtype = message.get_content_subtype()
                                if subtype == "json" or subtype.endswith("+json"):
                                    json_body = await request.json()
                        if json_body is not Undefined:
                            body = json_body
                        else:
                            body = body_bytes
        except json.JSONDecodeError as e:
            validation_error = RequestValidationError(
                [
                    {
                        "type": "json_invalid",
                        "loc": ("body", e.pos),
                        "msg": "JSON decode error",
                        "input": {},
                        "ctx": {"error": e.msg},
                    }
                ],
                body=e.doc,
                endpoint_ctx=endpoint_ctx,
            )
            raise validation_error from e
        except HTTPException:
            raise
        except Exception as e:
            http_error = HTTPException(
                status_code=400,
                detail="There was an error parsing the body",
            )
            raise http_error from e

        # Solve dependencies
        errors = []
        async_exit_stack = request.scope.get("fastapi_inner_astack")
        if not isinstance(async_exit_stack, AsyncExitStack):
            async_exit_stack = AsyncExitStack()

        solved_result = await solve_dependencies(
            request=request,
            dependant=dependant,
            body=body,
            dependency_overrides_provider=dependency_overrides_provider,
            async_exit_stack=async_exit_stack,
            embed_body_fields=embed_body_fields,
        )
        errors = solved_result.errors
        if not errors:
            raw_response = await run_endpoint_function(
                dependant=dependant,
                values=solved_result.values,
                is_coroutine=is_coroutine,
            )
            if isinstance(raw_response, Response):
                if raw_response.background is None:
                    raw_response.background = solved_result.background_tasks
                response = raw_response
            else:
                response_args = _build_response_args(
                    status_code=status_code,
                    solved_result=solved_result,
                )
                # Serialize a single stream item: validate against stream_item_field
                # if set, otherwise use jsonable_encoder.
                def _serialize_data(data):
                    field = stream_item_field or response_field
                    if field:
                        value, errors_ = field.validate(data, {}, loc=('response',))
                        if errors_:
                            ctx = endpoint_ctx or {}
                            raise ResponseValidationError(
                                errors=errors_,
                                body=data,
                                endpoint_ctx=ctx,
                            )
                        return field.serialize_json(
                            value,
                            include=response_model_include,
                            exclude=response_model_exclude,
                            by_alias=response_model_by_alias,
                            exclude_unset=response_model_exclude_unset,
                            exclude_defaults=response_model_exclude_defaults,
                            exclude_none=response_model_exclude_none,
                        )
                    else:
                        data = jsonable_encoder(data)
                        return json.dumps(data).encode('utf-8')

                if is_sse_stream:
                    # SSE: serialize items, wrap in SSE wire format, inject keepalives
                    def _serialize_sse_item(item):
                        if isinstance(item, ServerSentEvent):
                            if item.raw_data is not None:
                                data_str = item.raw_data
                            elif item.data is not None:
                                if hasattr(item.data, "model_dump_json"):
                                    data_str = item.data.model_dump_json()
                                else:
                                    data_str = json.dumps(jsonable_encoder(item.data))
                            else:
                                data_str = None
                            return format_sse_event(
                                data_str=data_str,
                                event=item.event,
                                id=item.id,
                                retry=item.retry,
                                comment=item.comment,
                            )
                        else:
                            return format_sse_event(
                                data_str=_serialize_data(item).decode("utf-8")
                            )

                    if inspect.isasyncgen(raw_response):
                        sse_aiter = raw_response.__aiter__()
                    else:
                        sse_aiter = iterate_in_threadpool(raw_response)

                    @asynccontextmanager
                    async def _sse_producer_cm():
                        send_stream, receive_stream = anyio.create_memory_object_stream(
                            max_buffer_size=1
                        )

                        async def _producer():
                            async with send_stream:
                                async for raw_item in sse_aiter:
                                    await send_stream.send(_serialize_sse_item(raw_item))

                        send_keepalive, receive_keepalive = anyio.create_memory_object_stream(
                            max_buffer_size=1
                        )

                        async def _keepalive_inserter():
                            async with send_keepalive, receive_stream:
                                try:
                                    while True:
                                        try:
                                            import fasterapi.routing as _rmod
                                            with anyio.fail_after(getattr(_rmod, '_PING_INTERVAL', _PING_INTERVAL)):
                                                data = await receive_stream.receive()
                                            await send_keepalive.send(data)
                                        except TimeoutError:
                                            await send_keepalive.send(KEEPALIVE_COMMENT)
                                except anyio.EndOfStream:
                                    pass

                        async with anyio.create_task_group() as tg:
                            tg.start_soon(_producer)
                            tg.start_soon(_keepalive_inserter)
                            yield receive_keepalive
                            tg.cancel_scope.cancel()

                    sse_receive_stream = await async_exit_stack.enter_async_context(
                        _sse_producer_cm()
                    )
                    async_exit_stack.push_async_callback(sse_receive_stream.aclose)

                    async def _sse_with_checkpoints(stream):
                        async for data in stream:
                            yield data
                            await anyio.sleep(0)

                    sse_stream_content = _sse_with_checkpoints(sse_receive_stream)
                    response = StreamingResponse(
                        sse_stream_content,
                        media_type="text/event-stream",
                        background=solved_result.background_tasks,
                    )
                    response.headers["Cache-Control"] = "no-cache"
                    response.headers["X-Accel-Buffering"] = "no"
                    response.headers.raw.extend(solved_result.response.headers.raw)
                elif is_json_stream:
                    # JSONL: serialize each item as a JSON line
                    # Both async and sync generators are handled by async function
                    # since iterate_in_threadpool is async
                    async def _json_stream():
                        if dependant.is_async_gen_callable:
                            async for item in raw_response:
                                yield _serialize_data(item) + b'\n'
                                await anyio.sleep(0)
                        else:
                            async for item in iterate_in_threadpool(raw_response):
                                yield _serialize_data(item) + b'\n'
                    stream_content = _json_stream()
                    response = StreamingResponse(
                        stream_content,
                        media_type='application/jsonl',
                        background=solved_result.background_tasks,
                    )
                    response.headers.raw.extend(solved_result.response.headers.raw)
                elif inspect.isasyncgen(raw_response) or inspect.isgenerator(raw_response):
                    # Raw streaming: pass generator directly to response class
                    response = actual_response_class(raw_response, **response_args)
                else:
                    # Use the fast path (dump_json) when no custom response
                    # class was set and a response field with a TypeAdapter
                    # exists.
                    use_dump_json = response_field is not None and isinstance(
                        response_class, DefaultPlaceholder
                    )
                    content = await serialize_response(
                        field=response_field,
                        response_content=raw_response,
                        include=response_model_include,
                        exclude=response_model_exclude,
                        by_alias=response_model_by_alias,
                        exclude_unset=response_model_exclude_unset,
                        exclude_defaults=response_model_exclude_defaults,
                        exclude_none=response_model_exclude_none,
                        is_coroutine=is_coroutine,
                        endpoint_ctx=endpoint_ctx,
                        dump_json=use_dump_json,
                    )
                    if use_dump_json:
                        response = Response(
                            content=content,
                            media_type='application/json',
                            **response_args,
                        )
                    else:
                        response = actual_response_class(content, **response_args)
                if not is_body_allowed_for_status_code(response.status_code):
                    response.body = b""
                response.headers.raw.extend(
                    solved_result.response.headers.raw
                )
        if errors:
            validation_error = RequestValidationError(
                errors, body=body, endpoint_ctx=endpoint_ctx
            )
            raise validation_error

        assert response is not None
        return response

    return app


# ── get_websocket_app ─────────────────────────────────────────────────

def get_websocket_app(
    dependant,
    dependency_overrides_provider=None,
    embed_body_fields=False,
):
    """Build an async callable ``app(websocket) -> None``."""
    async def app(websocket):
        endpoint_ctx = (
            _extract_endpoint_context(dependant.call)
            if dependant.call
            else {}
        )
        if dependant.path:
            mount_path = websocket.scope.get("root_path", "").rstrip("/")
            endpoint_ctx["path"] = f"WS {mount_path}{dependant.path}"
        async_exit_stack = websocket.scope.get("fastapi_inner_astack")
        if not isinstance(async_exit_stack, AsyncExitStack):
            async_exit_stack = AsyncExitStack()
        solved_result = await solve_dependencies(
            request=websocket,
            dependant=dependant,
            dependency_overrides_provider=dependency_overrides_provider,
            async_exit_stack=async_exit_stack,
            embed_body_fields=embed_body_fields,
        )
        if solved_result.errors:
            raise WebSocketRequestValidationError(
                solved_result.errors,
                endpoint_ctx=endpoint_ctx,
            )
        assert dependant.call is not None, "dependant.call must be a function"
        await dependant.call(**solved_result.values)

    return app


# ── APIRoute ──────────────────────────────────────────────────────────

_RESPONSE_MODEL_UNSET = object()  # Sentinel: 'response_model not provided by caller'

class APIRoute(starlette_routing.Route):
    """Pre-computes the dependency graph and builds the ASGI request handler."""

    def __init__(
        self,
        path,
        endpoint,
        *,
        response_model=_RESPONSE_MODEL_UNSET,
        status_code=None,
        tags=None,
        dependencies=None,
        summary=None,
        description=None,
        response_description="Successful Response",
        responses=None,
        deprecated=None,
        name=None,
        methods=None,
        operation_id=None,
        response_model_include=None,
        response_model_exclude=None,
        response_model_by_alias=True,
        response_model_exclude_unset=False,
        response_model_exclude_defaults=False,
        response_model_exclude_none=False,
        include_in_schema=True,
        response_class=None,
        dependency_overrides_provider=None,
        callbacks=None,
        openapi_extra=None,
        generate_unique_id_function=None,
        strict_content_type=True,
    ):
        # Resolve Default wrappers and sentinels.
        # _ResponseModelNone sentinel = user explicitly passed response_model=None.
        if type(response_model).__name__ == '_ResponseModelNone':
            response_model = None
            _response_model_default = False
        else:
            _response_model_default = response_model is _RESPONSE_MODEL_UNSET or isinstance(response_model, DefaultPlaceholder)
            if _response_model_default:
                response_model = None

        self.path = path
        self.endpoint = endpoint
        self.response_model = response_model
        self.summary = summary
        self.response_description = response_description
        self.deprecated = deprecated
        self.operation_id = operation_id
        self.response_model_include = response_model_include
        self.response_model_exclude = response_model_exclude
        self.response_model_by_alias = response_model_by_alias
        self.response_model_exclude_unset = response_model_exclude_unset
        self.response_model_exclude_defaults = response_model_exclude_defaults
        self.response_model_exclude_none = response_model_exclude_none
        self.include_in_schema = include_in_schema
        self.response_class = response_class if response_class is not None else Default(JSONResponse)
        self.dependency_overrides_provider = dependency_overrides_provider
        self.callbacks = callbacks
        self.openapi_extra = openapi_extra
        self.generate_unique_id_function = (
            generate_unique_id_function
            if generate_unique_id_function is not None
            else Default(generate_unique_id)
        )
        self.strict_content_type = strict_content_type if strict_content_type is not None else Default(True)
        self.tags = tags or []
        self.responses = responses or {}
        self.name = get_name(endpoint) if name is None else name
        self.path_regex, self.path_format, self.param_convertors = compile_path(path)

        if methods is None:
            methods = ["GET"]
        self.methods = {method.upper() for method in methods}

        # Unique ID
        if isinstance(self.generate_unique_id_function, DefaultPlaceholder):
            current_generate_unique_id = self.generate_unique_id_function.value
        else:
            current_generate_unique_id = self.generate_unique_id_function
        self.unique_id = self.operation_id or current_generate_unique_id(self)

        # Normalize status code
        from enum import IntEnum as _IntEnum
        if isinstance(status_code, _IntEnum):
            status_code = int(status_code)
        self.status_code = status_code

        # Response model → response field
        self.stream_item_type = None
        if _response_model_default:
            return_annotation = get_typed_return_annotation(endpoint)
            # Check for Pydantic v1 models in return annotation
            try:
                from pydantic.v1 import BaseModel as V1BaseModel
                if lenient_issubclass(return_annotation, V1BaseModel):
                    from fasterapi.exceptions import PydanticV1NotSupportedError
                    raise PydanticV1NotSupportedError()
            except ImportError:
                pass
            if (lenient_issubclass(return_annotation, Response)
                    or lenient_issubclass(return_annotation, _RUST_RESPONSE_TYPES)):
                response_model = None
            else:
                stream_item = get_stream_item_type(return_annotation)
                if stream_item is not None:
                    self.stream_item_type = stream_item
                    response_model = None
                else:
                    response_model = return_annotation
            self.response_model = response_model

        if response_model:
            if not is_body_allowed_for_status_code(status_code):
                if _response_model_default:
                    response_model = None
                    self.response_model = None
                else:
                    raise AssertionError(
                        f"Status code {status_code} must not have a response body"
                    )
            if response_model:
                response_name = "Response_" + self.unique_id
                self.response_field = create_model_field(
                    name=response_name,
                    type_=response_model,
                    mode='serialization',
                )
            else:
                self.response_field = None
        else:
            self.response_field = None

        if getattr(self, 'stream_item_type', None) is not None:
            import types as _types
            try:
                from fasterapi.sse import ServerSentEvent as _SSE_CLS
            except ImportError:
                _SSE_CLS = type(None)
            sit = self.stream_item_type
            # Strip ServerSentEvent from stream_item_type — it's the SSE
            # envelope, not user data to validate or include in OpenAPI.
            if lenient_issubclass(sit, _SSE_CLS):
                sit = None
            else:
                origin = getattr(sit, '__origin__', None)
                if (origin is typing.Union) or isinstance(sit, _types.UnionType):
                    args = [a for a in typing.get_args(sit)
                            if not lenient_issubclass(a, _SSE_CLS)]
                    if len(args) == 1:
                        sit = args[0]
                    elif len(args) == 0:
                        sit = None
            self.stream_item_type = sit
            if sit is not None:
                try:
                    self.stream_item_field = create_model_field(
                        name='stream_item', type_=sit, mode='serialization')
                except FastAPIError:
                    self.stream_item_field = None
            else:
                self.stream_item_field = None
        else:
            self.stream_item_field = None

        # Streaming type detection for OpenAPI schema generation
        try:
            from fasterapi.sse import EventSourceResponse as _ESR
        except ImportError:
            _ESR = type(None)
        try:
            from fasterapi.responses import StreamJsonResponse as _SJR
        except ImportError:
            _SJR = type(None)
        actual_rc = response_class.value if isinstance(response_class, DefaultPlaceholder) else (response_class or JSONResponse)
        self.is_sse_stream = lenient_issubclass(actual_rc, _ESR)
        _is_gen = inspect.isasyncgenfunction(endpoint) or inspect.isgeneratorfunction(endpoint)
        self.is_json_stream = (
            lenient_issubclass(actual_rc, _SJR)
            or (getattr(self, 'stream_item_type', None) is not None
                and not self.is_sse_stream
                and isinstance(response_class, DefaultPlaceholder))
            or (_is_gen and not self.is_sse_stream
                and isinstance(response_class, DefaultPlaceholder))
        )

        # Dependencies
        self.dependencies = list(dependencies or [])
        self.description = description or inspect.cleandoc(
            self.endpoint.__doc__ or ""
        )
        self.description = self.description.split("\f")[0].strip()

        # Additional response fields
        response_fields = {}
        for additional_status_code, resp in self.responses.items():
            assert isinstance(resp, dict), "An additional response must be a dict"
            model = resp.get("model")
            if model:
                assert is_body_allowed_for_status_code(additional_status_code), (
                    f"Status code {additional_status_code} must not have a response body"
                )
                rf_name = f"Response_{additional_status_code}_{self.unique_id}"
                rf = create_model_field(
                    name=rf_name, type_=model, mode="serialization"
                )
                response_fields[additional_status_code] = rf
        self.response_fields = response_fields

        # Build dependency graph
        assert callable(endpoint), "An endpoint must be a callable"
        self.dependant = get_dependant(
            path=self.path_format, call=self.endpoint
        )
        if get_parameterless_sub_dependant is not None:
            for depends in self.dependencies[::-1]:
                self.dependant.dependencies.insert(
                    0,
                    get_parameterless_sub_dependant(
                        depends=depends, path=self.path_format
                    ),
                )
        self._flat_dependant = get_flat_dependant(self.dependant)
        self._embed_body_fields = _should_embed_body_fields(
            self._flat_dependant.body_params
        )
        self.body_field = get_body_field(
            flat_dependant=self._flat_dependant,
            name=self.unique_id,
            embed_body_fields=self._embed_body_fields,
        )

        # Build the ASGI app
        self.app = request_response(self.get_route_handler())

    def rebuild_route_handler(self):
        """Rebuild the ASGI app with the current dependency_overrides_provider.
        
        This is called by the app's run_setup after setting dependency_overrides_provider
        on the router, to ensure existing routes pick up the correct provider reference.
        """
        self.app = request_response(self.get_route_handler())

    def get_route_handler(self):
        return get_request_handler(
            dependant=self.dependant,
            body_field=self.body_field,
            status_code=self.status_code,
            response_class=self.response_class,
            response_field=self.response_field,
            response_model_include=self.response_model_include,
            response_model_exclude=self.response_model_exclude,
            response_model_by_alias=self.response_model_by_alias,
            response_model_exclude_unset=self.response_model_exclude_unset,
            response_model_exclude_defaults=self.response_model_exclude_defaults,
            response_model_exclude_none=self.response_model_exclude_none,
            dependency_overrides_provider=self.dependency_overrides_provider,
            embed_body_fields=self._embed_body_fields,
            strict_content_type=self.strict_content_type,
            stream_item_field=self.stream_item_field,
        )

    def matches(self, scope):
        match, child_scope = super().matches(scope)
        if match != Match.NONE:
            child_scope["route"] = self
        return match, child_scope


# ── APIWebSocketRoute ─────────────────────────────────────────────────

class APIWebSocketRoute(starlette_routing.WebSocketRoute):
    """Pre-computes the dependency graph and builds the WebSocket handler."""

    def __init__(
        self,
        path,
        endpoint,
        *,
        name=None,
        dependencies=None,
        dependency_overrides_provider=None,
    ):
        self.path = path
        self.endpoint = endpoint
        self.name = get_name(endpoint) if name is None else name
        self.dependencies = list(dependencies or [])
        self.dependency_overrides_provider = dependency_overrides_provider
        self.path_regex, self.path_format, self.param_convertors = compile_path(path)
        self.dependant = get_dependant(
            path=self.path_format, call=self.endpoint
        )
        if get_parameterless_sub_dependant is not None:
            for depends in self.dependencies[::-1]:
                self.dependant.dependencies.insert(
                    0,
                    get_parameterless_sub_dependant(
                        depends=depends, path=self.path_format
                    ),
                )
        self._flat_dependant = get_flat_dependant(self.dependant)
        self._embed_body_fields = _should_embed_body_fields(
            self._flat_dependant.body_params
        )
        self.app = websocket_session(
            get_websocket_app(
                dependant=self.dependant,
                dependency_overrides_provider=self.dependency_overrides_provider,
                embed_body_fields=self._embed_body_fields,
            )
        )

    def rebuild_route_handler(self):
        """Rebuild the WebSocket ASGI app with the current dependency_overrides_provider."""
        self.app = websocket_session(
            get_websocket_app(
                dependant=self.dependant,
                dependency_overrides_provider=self.dependency_overrides_provider,
                embed_body_fields=self._embed_body_fields,
            )
        )

    def matches(self, scope):
        match, child_scope = super().matches(scope)
        if match != Match.NONE:
            child_scope["route"] = self
        return match, child_scope
"#;

// ---------------------------------------------------------------------------
// Module loading
// ---------------------------------------------------------------------------

fn load_route_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(ROUTE_HELPER).expect("route helper must not contain NUL bytes");
    let filename =
        CString::new("fasterapi_route_helper.py").expect("static filename must be valid");
    let name = CString::new("fasterapi_route_helper").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

// ---------------------------------------------------------------------------
// Rust-side pyfunction wrappers
//
// These thin wrappers load the embedded Python helper and delegate to it.
// The heavy lifting (async pipeline, response serialization, DI integration)
// lives in the Python helper above.
// ---------------------------------------------------------------------------

/// Build an async request handler that processes DI, calls the endpoint,
/// and returns an ASGI-compatible Response.
#[pyfunction]
#[pyo3(signature = (
    dependant,
    *,
    body_field = None,
    status_code = None,
    response_class = None,
    response_field = None,
    response_model_include = None,
    response_model_exclude = None,
    response_model_by_alias = true,
    response_model_exclude_unset = false,
    response_model_exclude_defaults = false,
    response_model_exclude_none = false,
    dependency_overrides_provider = None,
    embed_body_fields = false,
    strict_content_type = true,
))]
fn get_request_handler(
    py: Python<'_>,
    dependant: Py<PyAny>,
    body_field: Option<Py<PyAny>>,
    status_code: Option<u16>,
    response_class: Option<Py<PyAny>>,
    response_field: Option<Py<PyAny>>,
    response_model_include: Option<Py<PyAny>>,
    response_model_exclude: Option<Py<PyAny>>,
    response_model_by_alias: bool,
    response_model_exclude_unset: bool,
    response_model_exclude_defaults: bool,
    response_model_exclude_none: bool,
    dependency_overrides_provider: Option<Py<PyAny>>,
    embed_body_fields: bool,
    strict_content_type: bool,
) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("get_request_handler")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("dependant", dependant.bind(py))?;
    kwargs.set_item("body_field", body_field.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("status_code", status_code)?;
    kwargs.set_item(
        "response_class",
        response_class.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_field",
        response_field.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_model_include",
        response_model_include.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_model_exclude",
        response_model_exclude.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("response_model_by_alias", response_model_by_alias)?;
    kwargs.set_item("response_model_exclude_unset", response_model_exclude_unset)?;
    kwargs.set_item(
        "response_model_exclude_defaults",
        response_model_exclude_defaults,
    )?;
    kwargs.set_item("response_model_exclude_none", response_model_exclude_none)?;
    kwargs.set_item(
        "dependency_overrides_provider",
        dependency_overrides_provider.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("embed_body_fields", embed_body_fields)?;
    kwargs.set_item("strict_content_type", strict_content_type)?;

    let result = func.call((), Some(&kwargs))?;
    Ok(result.unbind())
}

/// Build an async WebSocket handler that processes DI and calls the endpoint.
#[pyfunction]
#[pyo3(signature = (
    dependant,
    *,
    dependency_overrides_provider = None,
    embed_body_fields = false,
))]
fn get_websocket_app(
    py: Python<'_>,
    dependant: Py<PyAny>,
    dependency_overrides_provider: Option<Py<PyAny>>,
    embed_body_fields: bool,
) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("get_websocket_app")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("dependant", dependant.bind(py))?;
    kwargs.set_item(
        "dependency_overrides_provider",
        dependency_overrides_provider.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("embed_body_fields", embed_body_fields)?;

    let result = func.call((), Some(&kwargs))?;
    Ok(result.unbind())
}

/// Validate and serialize a response value through a ModelField.
#[pyfunction]
#[pyo3(signature = (
    *,
    field = None,
    response_content,
    include = None,
    exclude = None,
    by_alias = true,
    exclude_unset = false,
    exclude_defaults = false,
    exclude_none = false,
    is_coroutine = true,
    endpoint_ctx = None,
    dump_json = false,
))]
fn serialize_response(
    py: Python<'_>,
    field: Option<Py<PyAny>>,
    response_content: Py<PyAny>,
    include: Option<Py<PyAny>>,
    exclude: Option<Py<PyAny>>,
    by_alias: bool,
    exclude_unset: bool,
    exclude_defaults: bool,
    exclude_none: bool,
    is_coroutine: bool,
    endpoint_ctx: Option<Py<PyAny>>,
    dump_json: bool,
) -> PyResult<Bound<'_, PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("serialize_response")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("field", field.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("response_content", response_content.bind(py))?;
    kwargs.set_item("include", include.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("exclude", exclude.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("by_alias", by_alias)?;
    kwargs.set_item("exclude_unset", exclude_unset)?;
    kwargs.set_item("exclude_defaults", exclude_defaults)?;
    kwargs.set_item("exclude_none", exclude_none)?;
    kwargs.set_item("is_coroutine", is_coroutine)?;
    kwargs.set_item("endpoint_ctx", endpoint_ctx.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("dump_json", dump_json)?;

    // serialize_response is async; return the coroutine for the caller to await
    let result = func.call((), Some(&kwargs))?;
    Ok(result)
}

/// Wrap an async request handler into a full ASGI application.
#[pyfunction]
fn request_response_wrapper(py: Python<'_>, func: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let rr = helper.getattr("request_response")?;
    let result = rr.call1((func.bind(py),))?;
    Ok(result.unbind())
}

/// Wrap an async WebSocket handler into a full ASGI application.
#[pyfunction]
fn websocket_session_wrapper(py: Python<'_>, func: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let ws = helper.getattr("websocket_session")?;
    let result = ws.call1((func.bind(py),))?;
    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = parent.py();
    let m = PyModule::new(py, "route")?;

    m.add_function(wrap_pyfunction!(get_request_handler, &m)?)?;
    m.add_function(wrap_pyfunction!(get_websocket_app, &m)?)?;
    m.add_function(wrap_pyfunction!(serialize_response, &m)?)?;
    m.add_function(wrap_pyfunction!(request_response_wrapper, &m)?)?;
    m.add_function(wrap_pyfunction!(websocket_session_wrapper, &m)?)?;

    // Expose the Python-side classes via the helper module so they can be
    // imported as ``from fasterapi._core.app.route import APIRoute``.
    let helper = load_route_helper(py)?;
    m.add("APIRoute", helper.getattr("APIRoute")?)?;
    m.add("APIWebSocketRoute", helper.getattr("APIWebSocketRoute")?)?;

    parent.add_submodule(&m)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the Python facade integration environment"]
    fn test_load_route_helper() {
        Python::initialize();
        Python::attach(|py| {
            let helper = load_route_helper(py).expect("helper module should load");
            // Verify key symbols exist
            assert!(helper.getattr("get_request_handler").is_ok());
            assert!(helper.getattr("get_websocket_app").is_ok());
            assert!(helper.getattr("serialize_response").is_ok());
            assert!(helper.getattr("request_response").is_ok());
            assert!(helper.getattr("websocket_session").is_ok());
            assert!(helper.getattr("APIRoute").is_ok());
            assert!(helper.getattr("APIWebSocketRoute").is_ok());
        });
    }
}
