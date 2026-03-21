from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.datastructures import Default as Default
from fastapi.datastructures import DefaultPlaceholder as DefaultPlaceholder
from fastapi.datastructures import UploadFile as UploadFile
from fastapi.datastructures import _Unset as _Unset

__all__ = ["Default", "DefaultPlaceholder", "UploadFile", "_Unset"]
