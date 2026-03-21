from __future__ import annotations

from ._vendor import import_module_fallback

TestClient = import_module_fallback(None, "starlette.testclient").TestClient

__all__ = ["TestClient"]
