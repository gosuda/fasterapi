from __future__ import annotations

from ._vendor import import_module_fallback

StaticFiles = import_module_fallback("fasterapi._core.asgi", "starlette.staticfiles").StaticFiles

__all__ = ["StaticFiles"]
