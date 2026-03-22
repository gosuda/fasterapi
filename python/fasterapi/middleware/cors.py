from __future__ import annotations

from .._vendor import import_module_fallback

CORSMiddleware = import_module_fallback("fasterapi._core.middleware", "starlette.middleware.cors").CORSMiddleware

__all__ = ["CORSMiddleware"]
