from __future__ import annotations

from typing import Any

from fasterapi.responses import HTMLResponse

swagger_ui_default_parameters: dict[str, Any] = {
    "dom_id": "#swagger-ui",
    "layout": "BaseLayout",
    "deepLinking": True,
    "showExtensions": True,
    "showCommonExtensions": True,
}


def get_swagger_ui_html(
    *,
    openapi_url: str,
    title: str,
    swagger_js_url: str = "",
    swagger_css_url: str = "",
    swagger_favicon_url: str = "",
    oauth2_redirect_url: str | None = None,
    init_oauth: dict[str, Any] | None = None,
    swagger_ui_parameters: dict[str, Any] | None = None,
) -> HTMLResponse:
    return HTMLResponse(f"<html><head><title>{title}</title></head><body>Swagger UI: {openapi_url}</body></html>")


def get_redoc_html(
    *,
    openapi_url: str,
    title: str,
    redoc_js_url: str = "",
    redoc_favicon_url: str = "",
    with_google_fonts: bool = True,
) -> HTMLResponse:
    return HTMLResponse(f"<html><head><title>{title}</title></head><body>ReDoc: {openapi_url}</body></html>")


def get_swagger_ui_oauth2_redirect_html() -> HTMLResponse:
    return HTMLResponse("<html><body>OAuth2 redirect</body></html>")
