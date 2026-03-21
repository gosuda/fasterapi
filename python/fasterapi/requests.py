from __future__ import annotations

from typing import Any


class HTTPConnection:
    def __init__(self, scope: dict[str, Any] | None = None, receive: Any = None, send: Any = None) -> None:
        self.scope = scope or {}
        self.receive = receive
        self.send = send
        self.headers = self.scope.get("headers", {})
        self.query_params = self.scope.get("query_params", {})
        self.path_params = self.scope.get("path_params", {})
        self.state = self.scope.get("state")


class Request(HTTPConnection):
    pass
