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

# Vendored FastAPI exceptions as primary until routing is fully switched to _core.
# Our _core defines identical classes but the vendored routing code catches
# fastapi.exceptions types specifically.
globals().update(export_symbols("fastapi.exceptions", "fasterapi._core", __all__))
