from __future__ import annotations

from ._vendor import export_symbols

__all__ = ["Default", "DefaultPlaceholder", "UploadFile", "_Unset"]

globals().update(export_symbols(None, "fastapi.datastructures", __all__))
