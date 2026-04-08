from __future__ import annotations

from contextlib import AsyncExitStack
from typing import Any


class AsyncExitStackMiddleware:
    """Middleware that provides an ``AsyncExitStack`` in the ASGI scope.

    Useful for dependencies that need a shared exit stack across the
    request lifecycle (e.g. database sessions, file handles).
    """

    def __init__(
        self,
        app: Any,
        context_name: str = "fastapi_middleware_astack",
    ) -> None:
        self.app = app
        self.context_name = context_name

    async def __call__(
        self,
        scope: dict[str, Any],
        receive: Any,
        send: Any,
    ) -> None:
        if scope["type"] not in ("http", "websocket"):
            await self.app(scope, receive, send)
            return
        async with AsyncExitStack() as stack:
            scope[self.context_name] = stack
            await self.app(scope, receive, send)
