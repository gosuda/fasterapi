from __future__ import annotations

from .._vendor import export_symbols

__all__ = ["OpenIdConnect"]

globals().update(export_symbols("fastapi.security.open_id_connect_url", "fasterapi._core.security", __all__))
