"""Dependency utilities delegated to vendored FastAPI with Rust helpers where available."""

from __future__ import annotations

from fasterapi._vendor import export_symbols, import_module_fallback

_utils = import_module_fallback("fasterapi._core.di", "fastapi.dependencies.utils")

for _name, _value in vars(_utils).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

globals().update(export_symbols("fasterapi._core.di", "fastapi.dependencies.utils", ("get_typed_annotation",)))

__all__ = getattr(_utils, "__all__", [name for name in globals() if not name.startswith("_")])
