from __future__ import annotations

from ._vendor import export_symbols

__all__ = [
    "Body",
    "Cookie",
    "Depends",
    "File",
    "Form",
    "Header",
    "Param",
    "ParamTypes",
    "Path",
    "Query",
    "Security",
]

# Use vendored FastAPI params as primary (they inherit from FieldInfo and
# support all Pydantic kwargs). Our Rust param classes serve as fallback.
globals().update(export_symbols("fastapi.params", "fasterapi._core.params", __all__))
