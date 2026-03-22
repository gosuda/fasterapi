from __future__ import annotations

from .._vendor import import_module_fallback

HTTPSRedirectMiddleware = import_module_fallback(
    "fasterapi._core.middleware", "starlette.middleware.httpsredirect"
).HTTPSRedirectMiddleware

__all__ = ["HTTPSRedirectMiddleware"]
