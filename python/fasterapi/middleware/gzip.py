from __future__ import annotations

from .._vendor import import_module_fallback

GZipMiddleware = import_module_fallback("fasterapi._core.middleware", "starlette.middleware.gzip").GZipMiddleware

__all__ = ["GZipMiddleware"]
