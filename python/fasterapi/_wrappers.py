"""Python wrappers around Rust FastAPI/APIRouter classes.

Intercept ``response_model`` to distinguish "not provided" from "explicitly
None".  PyO3's ``Option<Py<PyAny>>`` collapses both to Rust ``None``.
When the user passes ``response_model=None``, we substitute a sentinel
object that survives the PyO3 round-trip as ``Some(sentinel)``.
``APIRoute.__init__`` in ROUTE_HELPER recognizes this sentinel by type name.
"""

from __future__ import annotations

from typing import Any

_UNSET = object()

# Sentinel that means "user explicitly passed response_model=None".
# Survives PyO3 Option<Py<PyAny>> as Some(sentinel) (not Option::None).
# APIRoute.__init__ checks type(response_model).__name__ == '_ResponseModelNone'.


class _ResponseModelNone:
    """Sentinel: response_model=None was explicitly set by the caller."""

    __slots__ = ()

    def __repr__(self) -> str:
        return "_RESPONSE_MODEL_NONE"


_RESPONSE_MODEL_NONE = _ResponseModelNone()


def _make_http_decorator(method_name: str, methods: list[str]):
    """Build a decorator wrapper that preserves explicit response_model."""

    def wrapper(self: Any, path: str, *, response_model: Any = _UNSET, **kwargs: Any) -> Any:
        if response_model is _UNSET:
            # Not provided — delegate to Rust (annotation check will run).
            for cls in type(self).__mro__:
                if cls is _ResponseModelMixin or cls is type(self):
                    continue
                rust_method = cls.__dict__.get(method_name)
                if rust_method is not None:
                    return rust_method(self, path, **kwargs)
            raise AttributeError(method_name)
        # Explicitly provided — convert None to sentinel.
        kwargs["response_model"] = _RESPONSE_MODEL_NONE if response_model is None else response_model
        kwargs["methods"] = methods

        def decorator(func: Any) -> Any:
            self.add_api_route(path, func, **kwargs)
            return func

        return decorator

    wrapper.__name__ = method_name
    return wrapper


class _ResponseModelMixin:
    """Mixin overriding HTTP decorators to preserve explicit ``response_model=None``."""

    get = _make_http_decorator("get", ["GET"])
    post = _make_http_decorator("post", ["POST"])
    put = _make_http_decorator("put", ["PUT"])
    delete = _make_http_decorator("delete", ["DELETE"])
    patch = _make_http_decorator("patch", ["PATCH"])
    options = _make_http_decorator("options", ["OPTIONS"])
    head = _make_http_decorator("head", ["HEAD"])
    trace = _make_http_decorator("trace", ["TRACE"])

    def api_route(self: Any, path: str, *, response_model: Any = _UNSET, **kwargs: Any) -> Any:
        if response_model is _UNSET:
            for cls in type(self).__mro__:
                if cls is _ResponseModelMixin or cls is type(self):
                    continue
                rust_method = cls.__dict__.get("api_route")
                if rust_method is not None:
                    return rust_method(self, path, **kwargs)
            raise AttributeError("api_route")
        kwargs["response_model"] = _RESPONSE_MODEL_NONE if response_model is None else response_model

        def decorator(func: Any) -> Any:
            self.add_api_route(path, func, **kwargs)
            return func

        return decorator

    def add_api_route(self: Any, path: str, endpoint: Any, *, response_model: Any = _UNSET, **kwargs: Any) -> Any:
        if response_model is not _UNSET:
            kwargs["response_model"] = _RESPONSE_MODEL_NONE if response_model is None else response_model
        # For FastAPI (has .router), delegate to router which has full param set.
        router = getattr(self, "router", None)
        if router is not None and router is not self:
            return router.add_api_route(path, endpoint, **kwargs)
        # For APIRouter, delegate to Rust base class.
        for cls in type(self).__mro__:
            if cls is _ResponseModelMixin or cls is type(self):
                continue
            rust_method = cls.__dict__.get("add_api_route")
            if rust_method is not None:
                return rust_method(self, path, endpoint, **kwargs)
        raise AttributeError("add_api_route")
