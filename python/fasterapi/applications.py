from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.applications import FastAPI as FastAPI

FasterAPI = FastAPI

__all__ = ["FastAPI", "FasterAPI"]
