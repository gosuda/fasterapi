from __future__ import annotations

from ._vendor import export_symbols

__all__ = ["Default", "DefaultPlaceholder", "UploadFile", "_Unset"]

# Use vendored FastAPI datastructures as primary (UploadFile must be the
# starlette-compatible version for DI/Pydantic type recognition).
globals().update(export_symbols("fastapi.datastructures", "fasterapi._core", __all__))
