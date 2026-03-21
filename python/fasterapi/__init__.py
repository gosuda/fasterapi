"""FasterAPI facade.

Rust-backed exports currently live in ``fasterapi._core`` for the package
version and HTTP/WebSocket status constants. App-facing request, response,
parameter, security, and exception types remain Python compatibility wrappers so
existing FastAPI/Starlette behavior stays intact while the Rust core continues
to close parity gaps.
"""

from __future__ import annotations

from . import status as status
from ._vendor import import_module_fallback

# Compatibility-backed top-level API surface.
from .applications import APIRouter as APIRouter
from .applications import FastAPI as FastAPI
from .applications import FasterAPI as FasterAPI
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

# Rust-backed today.
__version__ = import_module_fallback("fasterapi._core", "fastapi").__version__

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
