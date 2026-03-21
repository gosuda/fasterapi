from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.routing import APIRoute as APIRoute
from fastapi.routing import APIRouter as APIRouter
from fastapi.routing import APIWebSocketRoute as APIWebSocketRoute

__all__ = ["APIRoute", "APIRouter", "APIWebSocketRoute"]
