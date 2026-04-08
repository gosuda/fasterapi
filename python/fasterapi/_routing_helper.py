# This file was extracted from embedded Python in src/app/router.rs. Do not edit inline.
from __future__ import annotations

import sys

# ---------------------------------------------------------------------------
# Resolve our Rust-backed core module first, fall back to vendored fastapi.
# ---------------------------------------------------------------------------
_core = None
for _mod_name in ("fasterapi._core", "_fasterapi"):
    if _mod_name in sys.modules:
        _core = sys.modules[_mod_name]
        break

try:
    from fasterapi.responses import JSONResponse
    from fasterapi.routing import APIRoute, APIWebSocketRoute
    from fasterapi.utils import generate_unique_id as _default_generate_unique_id
    from fasterapi.utils import get_value_or_default
except ImportError:
    try:
        from fasterapi.responses import JSONResponse
        from fasterapi.routing import APIRoute, APIWebSocketRoute
        from fasterapi.utils import generate_unique_id as _default_generate_unique_id
        from fasterapi.utils import get_value_or_default
    except ImportError:
        APIRoute = None
        APIWebSocketRoute = None
        JSONResponse = None
        _default_generate_unique_id = None

        def get_value_or_default(first_item, *extra_items):
            for item in (first_item,) + extra_items:
                if not hasattr(item, "value"):
                    return item
            return first_item


def _first_real_value(*items):
    """Return the first item that is not None and not a DefaultPlaceholder."""
    from fasterapi.datastructures import DefaultPlaceholder

    for item in items:
        if item is not None and not isinstance(item, DefaultPlaceholder):
            return item
    return items[-1] if items else None


def default_response_class():
    """Return the default response class (JSONResponse)."""
    return JSONResponse


def default_generate_unique_id_function():
    """Return the default generate_unique_id callable."""
    return _default_generate_unique_id


def _first_non_default_strict(*items):
    """Return the first strict_content_type that was explicitly set.

    Skips DefaultPlaceholder values (meaning 'inherited, not explicit').
    Raw True/False are considered explicit.
    """
    from fasterapi.datastructures import DefaultPlaceholder

    for item in items:
        if isinstance(item, DefaultPlaceholder):
            continue
        if item is not None:
            return item
    # All defaults — return None so caller omits it (route gets own default).
    return None


def merge_and_create_route(router, path, endpoint, route_class_override=None, **kwargs):
    """
    Merge router defaults with incoming args, then create the route.
    Ports the merge logic from fastapi.routing.APIRouter.add_api_route.
    """
    route_class = route_class_override or router.route_class or APIRoute

    # 1. Prefix path
    merged_path = router.prefix + path

    # 2. Merge tags (list)
    current_tags = list(router.tags or [])
    extra_tags = kwargs.pop("tags", None)
    if extra_tags:
        current_tags.extend(extra_tags)
    kwargs["tags"] = current_tags

    # 3. Merge dependencies (list)
    current_deps = list(router.dependencies or [])
    extra_deps = kwargs.pop("dependencies", None)
    if extra_deps:
        current_deps.extend(extra_deps)
    kwargs["dependencies"] = current_deps

    # 4. Merge callbacks (list)
    current_callbacks = list(router.callbacks or [])
    extra_callbacks = kwargs.pop("callbacks", None)
    if extra_callbacks:
        current_callbacks.extend(extra_callbacks)
    kwargs["callbacks"] = current_callbacks

    # 5. Merge responses (dict)
    responses = kwargs.pop("responses", None) or {}
    router_responses = dict(router.responses or {})
    combined_responses = {**router_responses, **responses}
    kwargs["responses"] = combined_responses

    # 6. response_class: None means 'use default from router'
    response_class = kwargs.pop("response_class", None)
    if response_class is not None and not hasattr(response_class, "value"):
        kwargs["response_class"] = response_class
    else:
        kwargs["response_class"] = get_value_or_default(getattr(router, "default_response_class", None))

    # 7. generate_unique_id_function: None means 'use default from router'
    gen_uid = kwargs.pop("generate_unique_id_function", None)
    if gen_uid is not None and not hasattr(gen_uid, "value"):
        kwargs["generate_unique_id_function"] = gen_uid
    else:
        kwargs["generate_unique_id_function"] = get_value_or_default(getattr(router, "generate_unique_id_function", None))

    # 8. deprecated
    deprecated = kwargs.get("deprecated")
    kwargs["deprecated"] = deprecated or getattr(router, "deprecated", None)

    # 9. include_in_schema (AND)
    kwargs["include_in_schema"] = kwargs.get("include_in_schema", True) and getattr(router, "include_in_schema", True)


    # 10. strict_content_type: None means 'use default from router'
    strict = kwargs.pop("strict_content_type", None)
    if strict is not None and not hasattr(strict, "value"):
        kwargs["strict_content_type"] = strict
    elif hasattr(getattr(router, "strict_content_type", None), "__class__"):
        router_strict = getattr(router, "strict_content_type", None)
        if router_strict is not None:
            kwargs["strict_content_type"] = router_strict

    # 11. dependency_overrides_provider
    kwargs["dependency_overrides_provider"] = getattr(router, "dependency_overrides_provider", None)

    route = route_class(merged_path, endpoint=endpoint, **kwargs)
    return route


def include_router_impl(
    self_router,
    router,
    *,
    prefix="",
    tags=None,
    dependencies=None,
    default_response_class=None,
    responses=None,
    callbacks=None,
    deprecated=None,
    include_in_schema=True,
    generate_unique_id_function=None,
):
    """
    Port of fastapi.routing.APIRouter.include_router.
    Reconstructs routes via self.add_api_route instead of copy.copy.
    """
    from fasterapi.datastructures import Default
    from fasterapi.exceptions import FastAPIError
    from starlette import routing

    if prefix:
        assert prefix.startswith("/"), "A path prefix must start with '/'"
        assert not prefix.endswith("/"), "A path prefix must not end with '/', as the routes will start with '/'"
    else:
        for r in router.routes:
            r_path = getattr(r, "path", None)
            name = getattr(r, "name", "unknown")
            if r_path is not None and not r_path:
                raise FastAPIError(f"Prefix and path cannot be both empty (path operation: {name})")

    if responses is None:
        responses = {}

    for route in router.routes:
        if isinstance(route, APIRoute):
            combined_responses = {**responses, **route.responses}
            use_response_class = _first_real_value(
                route.response_class,
                getattr(router, "default_response_class", None),
                default_response_class,
                self_router.default_response_class,
            )
            current_tags = []
            if tags:
                current_tags.extend(tags)
            if route.tags:
                current_tags.extend(route.tags)
            current_dependencies = []
            if dependencies:
                current_dependencies.extend(dependencies)
            if route.dependencies:
                current_dependencies.extend(route.dependencies)
            current_callbacks = []
            if callbacks:
                current_callbacks.extend(callbacks)
            if route.callbacks:
                current_callbacks.extend(route.callbacks)
            current_generate_unique_id = _first_real_value(
                route.generate_unique_id_function,
                getattr(router, "generate_unique_id_function", None),
                generate_unique_id_function,
                self_router.generate_unique_id_function,
            )
            self_router.add_api_route(
                prefix + route.path,
                route.endpoint,
                **({"response_model": route.response_model} if route.response_model is not None else {}),
                status_code=route.status_code,
                tags=current_tags,
                dependencies=current_dependencies,
                summary=route.summary,
                description=route.description,
                response_description=route.response_description,
                responses=combined_responses,
                deprecated=route.deprecated or deprecated or self_router.deprecated,
                methods=list(route.methods) if route.methods else None,
                operation_id=route.operation_id,
                response_model_include=route.response_model_include,
                response_model_exclude=route.response_model_exclude,
                response_model_by_alias=route.response_model_by_alias,
                response_model_exclude_unset=route.response_model_exclude_unset,
                response_model_exclude_defaults=route.response_model_exclude_defaults,
                response_model_exclude_none=route.response_model_exclude_none,
                include_in_schema=route.include_in_schema and self_router.include_in_schema and include_in_schema,
                response_class=use_response_class,
                name=route.name,
                route_class_override=type(route),
                callbacks=current_callbacks,
                openapi_extra=route.openapi_extra,
                generate_unique_id_function=current_generate_unique_id,
                strict_content_type=_first_non_default_strict(
                    route.strict_content_type,
                    getattr(router, "strict_content_type", True)
                    if getattr(router, "strict_content_type_is_set", False)
                    else Default(getattr(router, "strict_content_type", True)),
                    self_router.strict_content_type
                    if getattr(self_router, "strict_content_type_is_set", False)
                    else Default(getattr(self_router, "strict_content_type", True)),
                ),
            )
        elif isinstance(route, APIWebSocketRoute):
            current_dependencies = []
            if dependencies:
                current_dependencies.extend(dependencies)
            if route.dependencies:
                current_dependencies.extend(route.dependencies)
            self_router.add_api_websocket_route(
                prefix + route.path,
                route.endpoint,
                dependencies=current_dependencies,
                name=route.name,
            )
        elif isinstance(route, routing.Route):
            methods = list(route.methods or [])
            self_router.add_route(
                prefix + route.path,
                route.endpoint,
                methods=methods,
                include_in_schema=route.include_in_schema,
                name=route.name,
            )
        elif isinstance(route, routing.WebSocketRoute):
            self_router.add_websocket_route(prefix + route.path, route.endpoint, name=route.name)

    for handler in getattr(router, "on_startup", []):
        self_router.add_event_handler("startup", handler)
    for handler in getattr(router, "on_shutdown", []):
        self_router.add_event_handler("shutdown", handler)
    # Merge lifespan context managers from child router.
    child_lifespan = getattr(router, "lifespan", None)
    if child_lifespan is not None:
        self_router.append_child_lifespan(child_lifespan)
    # Also merge any child lifespans from nested include_router calls.
    for nested_ls in getattr(router, "child_lifespans", []):
        self_router.append_child_lifespan(nested_ls)


def create_api_route(path, endpoint, **kwargs):
    """Create a fastapi.routing.APIRoute with the given parameters."""
    return APIRoute(path, endpoint=endpoint, **kwargs)


def create_decorator(router_ref, path, methods, kwargs):
    """
    Return a decorator that, when applied to a function, calls
    ``router_ref.add_api_route`` with the resolved parameters.

    This mirrors ``fastapi.routing.APIRouter.get / .post / ...`` which
    return a decorator that registers the decorated function.
    """

    def decorator(func):
        merged = dict(kwargs)
        merged["methods"] = methods
        router_ref.add_api_route(path, func, **merged)
        return func

    return decorator


def create_api_route_decorator(router_ref, path, kwargs):
    """
    Return a decorator for ``api_route`` --- like ``create_decorator`` but
    without forcing methods (they may be in kwargs already).
    """

    def decorator(func):
        router_ref.add_api_route(path, func, **kwargs)
        return func

    return decorator
