from __future__ import annotations

from .._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.openapi.docs import get_redoc_html as get_redoc_html
from fastapi.openapi.docs import get_swagger_ui_html as get_swagger_ui_html
from fastapi.openapi.docs import get_swagger_ui_oauth2_redirect_html as get_swagger_ui_oauth2_redirect_html
from fastapi.openapi.docs import swagger_ui_default_parameters as swagger_ui_default_parameters

__all__ = [
    "get_redoc_html",
    "get_swagger_ui_html",
    "get_swagger_ui_oauth2_redirect_html",
    "swagger_ui_default_parameters",
]
