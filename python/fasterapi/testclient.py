from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from starlette.testclient import TestClient as TestClient

__all__ = ["TestClient"]
