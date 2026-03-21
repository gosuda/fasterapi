from __future__ import annotations

from enum import Enum
from typing import Any


class WebSocketState(Enum):
    CONNECTING = "connecting"
    CONNECTED = "connected"
    DISCONNECTED = "disconnected"


class WebSocketDisconnect(Exception):
    def __init__(self, code: int = 1000, reason: str | None = None) -> None:
        super().__init__(reason)
        self.code = code
        self.reason = reason


class WebSocket:
    def __init__(self, scope: dict[str, Any] | None = None, receive: Any = None, send: Any = None) -> None:
        self.scope = scope or {}
        self.receive = receive
        self.send = send
        self.application_state = WebSocketState.CONNECTING
        self.client_state = WebSocketState.CONNECTING
        self.headers = self.scope.get("headers", {})

    async def accept(self, *args: Any, **kwargs: Any) -> None:
        self.application_state = WebSocketState.CONNECTED

    async def close(self, code: int = 1000, reason: str | None = None) -> None:
        self.application_state = WebSocketState.DISCONNECTED
        raise WebSocketDisconnect(code=code, reason=reason)

    async def receive_text(self) -> str:
        return ""

    async def send_text(self, data: str) -> None:
        return None
