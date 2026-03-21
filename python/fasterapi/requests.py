from __future__ import annotations

from ._vendor import export_symbols

__all__ = ["HTTPConnection", "Request"]

globals().update(export_symbols(None, "starlette.requests", __all__))
