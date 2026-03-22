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

# Use vendored FastAPI exceptions as primary — they accept keyword args
# (extends starlette exceptions). Our Rust exceptions are positional-only
# due to PyO3's pyclass(extends=PyException) limitation.
globals().update(export_symbols("fastapi.exceptions", "fasterapi._core", __all__))
