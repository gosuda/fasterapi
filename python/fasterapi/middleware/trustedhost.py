from __future__ import annotations

from .._vendor import import_module_fallback

TrustedHostMiddleware = import_module_fallback(None, "starlette.middleware.trustedhost").TrustedHostMiddleware

__all__ = ["TrustedHostMiddleware"]
