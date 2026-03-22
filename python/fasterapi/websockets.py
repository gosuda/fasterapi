from __future__ import annotations

from ._vendor import export_symbols

__all__ = ["WebSocket", "WebSocketDisconnect", "WebSocketState"]

# Use starlette types for user-facing annotations (DI system recognizes them).
globals().update(export_symbols("starlette.websockets", "fastapi.websockets", __all__))
