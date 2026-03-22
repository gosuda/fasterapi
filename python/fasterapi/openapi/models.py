from __future__ import annotations

from .._vendor import import_module_fallback

# Load vendored FastAPI OpenAPI models as primary — they're full Pydantic
# models that support all kwargs (OAuthFlows, SecurityScheme, etc.).
_fallback = import_module_fallback(None, "fastapi.openapi.models")
for _name, _value in vars(_fallback).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

# Add Rust-backed types only if they DON'T already exist from vendored source.
# This prevents our Rust OAuthFlows (snake_case only) from shadowing the
# vendored Pydantic version (which accepts camelCase kwargs).
try:
    import fasterapi._core as _core

    _rust_models = _core.openapi
    for _name in dir(_rust_models):
        if not _name.startswith("_") and _name not in globals():
            globals()[_name] = getattr(_rust_models, _name)
except Exception:
    pass

__all__ = [name for name in globals() if not name.startswith("_")]
