from __future__ import annotations

from .._vendor import export_symbols

__all__ = ["OpenIdConnect"]

globals().update(export_symbols("fasterapi._core.security", "fastapi.security.open_id_connect_url", __all__))
