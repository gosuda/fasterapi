from __future__ import annotations

from .._vendor import import_module_fallback

Middleware = import_module_fallback("fasterapi._core.middleware", "starlette.middleware").Middleware

__all__ = ["Middleware"]
