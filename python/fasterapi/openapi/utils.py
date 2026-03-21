from __future__ import annotations

from .._vendor import export_symbols

__all__ = ["get_openapi"]

globals().update(export_symbols(None, "fastapi.openapi.utils", __all__))
