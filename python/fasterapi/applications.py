from __future__ import annotations

from ._vendor import import_module_fallback

# Use vendored FastAPI routing/applications as primary for full API compatibility.
# Our Rust-backed app types (FasterAPI, APIRouter) provide the engine;
# the vendored classes provide the full constructor/method surface.
_app = import_module_fallback("fastapi.applications", "fasterapi._core.app")
_routing = import_module_fallback("fastapi.routing", "fasterapi._core.app")

APIRouter = _routing.APIRouter
FastAPI = _app.FastAPI
FasterAPI = FastAPI

__all__ = ["APIRouter", "FastAPI", "FasterAPI"]
