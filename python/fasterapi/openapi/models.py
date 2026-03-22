from __future__ import annotations

from .._vendor import import_module_fallback

# Load BOTH the Rust-backed OpenAPI models AND the vendored FastAPI models.
# Vendored models go first (they have all the Pydantic-based security scheme types),
# then Rust models overlay (they provide the core schema types).
_fallback = import_module_fallback(None, "fastapi.openapi.models")
for _name, _value in vars(_fallback).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

try:
    import fasterapi._core as _core

    _rust_models = _core.openapi
    for _name in dir(_rust_models):
        if not _name.startswith("_"):
            globals()[_name] = getattr(_rust_models, _name)
except Exception:
    pass

__all__ = [name for name in globals() if not name.startswith("_")]
