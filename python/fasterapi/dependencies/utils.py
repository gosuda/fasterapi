"""Dependency utilities: Rust DI solver + vendored FastAPI helpers."""

from __future__ import annotations

from fasterapi._vendor import export_symbols, import_module_fallback

# Load vendored FastAPI deps/utils first (has multipart_incorrect_install_error, etc.).
_vend = import_module_fallback("fastapi.dependencies.utils", "fasterapi._core.di")

for _name, _value in vars(_vend).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

# Override with Rust DI solver where available.
globals().update(
    export_symbols(
        "fasterapi._core.di",
        "fastapi.dependencies.utils",
        ("get_typed_annotation",),
    )
)

__all__ = getattr(_vend, "__all__", [name for name in globals() if not name.startswith("_")])
