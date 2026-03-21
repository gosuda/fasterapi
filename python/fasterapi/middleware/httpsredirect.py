from __future__ import annotations

from .._vendor import import_module_fallback

HTTPSRedirectMiddleware = import_module_fallback(None, "starlette.middleware.httpsredirect").HTTPSRedirectMiddleware

__all__ = ["HTTPSRedirectMiddleware"]
