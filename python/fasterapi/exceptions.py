from __future__ import annotations

from ._vendor import export_symbols

__all__ = [
    "DependencyScopeError",
    "FastAPIDeprecationWarning",
    "FastAPIError",
    "HTTPException",
    "PydanticV1NotSupportedError",
    "RequestValidationError",
    "ResponseValidationError",
    "ValidationException",
    "WebSocketException",
    "WebSocketRequestValidationError",
]

globals().update(export_symbols("fasterapi._core", "fastapi.exceptions", __all__))
