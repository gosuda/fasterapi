from __future__ import annotations

from .._vendor import import_module_fallback

_models = import_module_fallback("fasterapi._core.openapi", "fastapi.openapi.models")

for _name, _value in vars(_models).items():
    if not _name.startswith("_"):
        globals()[_name] = _value

__all__ = getattr(_models, "__all__", [name for name in globals() if not name.startswith("_")])
