from __future__ import annotations

from .._vendor import export_symbols

__all__ = [
    "get_redoc_html",
    "get_swagger_ui_html",
    "get_swagger_ui_oauth2_redirect_html",
    "swagger_ui_default_parameters",
]

# Use vendored FastAPI docs (returns HTMLResponse, not str).
globals().update(export_symbols("fastapi.openapi.docs", "fasterapi._core.openapi", __all__))
