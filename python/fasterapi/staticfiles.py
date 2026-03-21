from __future__ import annotations

from ._vendor import import_module_fallback

StaticFiles = import_module_fallback(None, "starlette.staticfiles").StaticFiles

__all__ = ["StaticFiles"]
