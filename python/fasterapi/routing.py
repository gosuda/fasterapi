"""FasterAPI routing module.

Re-exports the core routing types from the Rust-backed engine.
Uses lazy loading to break the circular dependency during _core init.
"""

from __future__ import annotations

import sys
from typing import Any

from starlette.routing import Mount as Mount

_ROUTE_NAMES = {
    "APIRoute",
    "APIWebSocketRoute",
    "get_request_handler",
    "get_websocket_app",
    "serialize_response",
}
_APP_NAMES = {"APIRouter"}


def __getattr__(name: str) -> Any:
    if name in _ROUTE_NAMES or name in _APP_NAMES:
        _core = sys.modules.get("fasterapi._core")
        if _core is None:
            from fasterapi._vendor import _load_core

            _core = _load_core()
        _mod = sys.modules[__name__]
        _app = _core.app
        _route = _app.route
        from fasterapi._wrappers import _ResponseModelMixin

        _RustRouter = _app.APIRouter

        class APIRouter(_ResponseModelMixin, _RustRouter):  # type: ignore[misc]
            pass

        _mod.APIRouter = APIRouter
        _mod.APIRoute = _route.APIRoute
        _mod.APIWebSocketRoute = _route.APIWebSocketRoute
        _mod.get_request_handler = _route.get_request_handler
        _mod.get_websocket_app = _route.get_websocket_app
        _mod.serialize_response = _route.serialize_response
        return getattr(_mod, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


# SSE keepalive interval — imported lazily from fasterapi.sse
try:
    from fasterapi.sse import _PING_INTERVAL
except ImportError:
    _PING_INTERVAL = 15.0


__all__ = [
    "_PING_INTERVAL",
    "APIRoute",
    "APIRouter",
    "APIWebSocketRoute",
    "Mount",
    "get_request_handler",
    "get_websocket_app",
    "serialize_response",
]
