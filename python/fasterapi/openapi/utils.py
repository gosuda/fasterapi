from __future__ import annotations

from .._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.openapi.utils import get_openapi as get_openapi

__all__ = ["get_openapi"]
