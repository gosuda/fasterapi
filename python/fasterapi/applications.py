from __future__ import annotations

from ._vendor import import_module_fallback

_app = import_module_fallback("fasterapi._core.app", "fastapi.applications")
_routing = import_module_fallback("fasterapi._core.app", "fastapi.routing")

APIRouter = _routing.APIRouter
FastAPI = getattr(_app, "FasterAPI", getattr(_app, "FastAPI", None))
FasterAPI = FastAPI

__all__ = ["APIRouter", "FastAPI", "FasterAPI"]
