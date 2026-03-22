from __future__ import annotations

from ._vendor import export_symbols

__all__ = [
    "Body",
    "Cookie",
    "Depends",
    "File",
    "Form",
    "Header",
    "Path",
    "Query",
    "Security",
]

# Use vendored FastAPI param functions as primary (they handle all kwargs
# including validation_alias, serialization_alias, etc. that our Rust
# factories don't yet support). Our Rust factories serve as fallback.
globals().update(export_symbols("fastapi.param_functions", "fasterapi._core.param_functions", __all__))
