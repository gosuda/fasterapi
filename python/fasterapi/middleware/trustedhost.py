from __future__ import annotations

from .._vendor import import_module_fallback

TrustedHostMiddleware = import_module_fallback(
    "fasterapi._core.middleware", "starlette.middleware.trustedhost"
).TrustedHostMiddleware

__all__ = ["TrustedHostMiddleware"]
