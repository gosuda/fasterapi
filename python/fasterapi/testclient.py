from __future__ import annotations

from typing import Any

try:
    import httpx
except ImportError:  # pragma: no cover
    httpx = None


class TestClient:
    def __init__(self, app: Any, *args: Any, **kwargs: Any) -> None:
        self.app = app
        self.args = args
        self.kwargs = kwargs
        self._client = httpx.Client() if httpx is not None else None

    def request(self, method: str, url: str, *args: Any, **kwargs: Any) -> Any:
        if self._client is None:
            raise RuntimeError("httpx is not installed")
        return self._client.request(method, url, *args, **kwargs)

    def get(self, url: str, *args: Any, **kwargs: Any) -> Any:
        return self.request("GET", url, *args, **kwargs)

    def post(self, url: str, *args: Any, **kwargs: Any) -> Any:
        return self.request("POST", url, *args, **kwargs)

    def put(self, url: str, *args: Any, **kwargs: Any) -> Any:
        return self.request("PUT", url, *args, **kwargs)

    def delete(self, url: str, *args: Any, **kwargs: Any) -> Any:
        return self.request("DELETE", url, *args, **kwargs)
