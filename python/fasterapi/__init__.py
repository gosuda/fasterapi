"""FasterAPI — a Rust-backed drop-in replacement for FastAPI.

The core engine lives in ``fasterapi._core`` (Rust via PyO3). The Python
facade in this package re-exports types for API compatibility.

Application and routing types (FastAPI, APIRouter) are loaded lazily to
break the circular dependency during _core initialization.
"""

from __future__ import annotations

import sys
from typing import Any

from . import status as status

# Standalone facade modules — no _core dependency at import time.
from .background import BackgroundTasks as BackgroundTasks
from .datastructures import UploadFile as UploadFile
from .encoders import jsonable_encoder as jsonable_encoder
from .exceptions import HTTPException as HTTPException
from .exceptions import WebSocketException as WebSocketException
from .param_functions import Body as Body
from .param_functions import Cookie as Cookie
from .param_functions import Depends as Depends
from .param_functions import File as File
from .param_functions import Form as Form
from .param_functions import Header as Header
from .param_functions import Path as Path
from .param_functions import Query as Query
from .param_functions import Security as Security
from .requests import Request as Request
from .responses import Response as Response
from .websockets import WebSocket as WebSocket
from .websockets import WebSocketDisconnect as WebSocketDisconnect

# Version from Rust core (with fallback).
try:
    from ._vendor import _load_core as _lc

    __version__: str = _lc().__version__  # type: ignore[union-attr]
except Exception:
    __version__ = "0.1.0"

# Lazy-loaded symbols that depend on _core (to break circular import).
_LAZY = {"FastAPI", "FasterAPI", "APIRouter"}


def __getattr__(name: str) -> Any:
    if name in _LAZY:
        _core = sys.modules.get("fasterapi._core")
        if _core is None:
            from ._vendor import _load_core

            _core = _load_core()
        _app = _core.app
        _mod = sys.modules[__name__]

        # Wrap Rust classes with Python mixin for response_model sentinel.
        from fasterapi._wrappers import _ResponseModelMixin

        _RustFastAPI = _app.FastAPI
        _RustAPIRouter = _app.APIRouter

        class FastAPI(_ResponseModelMixin, _RustFastAPI):  # type: ignore[misc]
            pass

        class APIRouter(_ResponseModelMixin, _RustAPIRouter):  # type: ignore[misc]
            pass

        _mod.FastAPI = FastAPI
        _mod.FasterAPI = FastAPI
        _mod.APIRouter = APIRouter
        return getattr(_mod, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


__all__ = [
    "APIRouter",
    "BackgroundTasks",
    "Body",
    "Cookie",
    "Depends",
    "FastAPI",
    "FasterAPI",
    "File",
    "Form",
    "HTTPException",
    "Header",
    "Path",
    "Query",
    "Request",
    "Response",
    "Security",
    "UploadFile",
    "WebSocket",
    "WebSocketDisconnect",
    "WebSocketException",
    "jsonable_encoder",
    "status",
]
