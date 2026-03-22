from __future__ import annotations

from ._vendor import export_symbols

__all__ = [
    "ENCODERS_BY_TYPE",
    "generate_encoders_by_class_tuples",
    "jsonable_encoder",
]

# Use vendored FastAPI encoder (handles Pydantic v1, deque, PydanticUndefined).
globals().update(export_symbols("fastapi.encoders", "fasterapi._core", __all__))
