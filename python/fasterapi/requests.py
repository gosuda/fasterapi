from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from starlette.requests import HTTPConnection as HTTPConnection
from starlette.requests import Request as Request

__all__ = ["HTTPConnection", "Request"]
