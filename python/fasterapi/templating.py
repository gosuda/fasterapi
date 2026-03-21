from __future__ import annotations

from ._vendor import import_module_fallback

Jinja2Templates = import_module_fallback(None, "starlette.templating").Jinja2Templates

__all__ = ["Jinja2Templates"]
