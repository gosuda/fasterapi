from __future__ import annotations

from fasterapi._vendor import import_module_fallback

WSGIMiddleware = import_module_fallback(None, "starlette.middleware.wsgi").WSGIMiddleware

__all__ = ["WSGIMiddleware"]
