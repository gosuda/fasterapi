from __future__ import annotations

from ._vendor import import_module_fallback

_app = import_module_fallback(None, "fastapi.applications")
_routing = import_module_fallback(None, "fastapi.routing")

APIRouter = _routing.APIRouter
FastAPI = _app.FastAPI
FasterAPI = FastAPI

__all__ = ["APIRouter", "FastAPI", "FasterAPI"]
