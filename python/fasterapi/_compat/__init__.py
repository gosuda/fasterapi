"""Pydantic compatibility layer delegated to vendored FastAPI."""

from __future__ import annotations

from fasterapi._vendor import import_module_fallback

_compat = import_module_fallback("fasterapi._core.compat", "fastapi._compat")

for _name, _value in vars(_compat).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

__all__ = getattr(_compat, "__all__", [name for name in globals() if not name.startswith("_")])
