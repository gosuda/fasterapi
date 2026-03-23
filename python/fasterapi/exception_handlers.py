from __future__ import annotations

from typing import Any

from .responses import JSONResponse


async def http_exception_handler(request: Any, exc: Any) -> JSONResponse:
    headers = getattr(exc, "headers", None)
    if headers:
        return JSONResponse(
            {"detail": getattr(exc, "detail", None)},
            status_code=getattr(exc, "status_code", 500),
            headers=headers,
        )
    return JSONResponse(
        {"detail": getattr(exc, "detail", None)},
        status_code=getattr(exc, "status_code", 500),
    )


async def request_validation_exception_handler(request: Any, exc: Any) -> JSONResponse:
    return JSONResponse({"detail": getattr(exc, "errors", lambda: [])()}, status_code=422)


async def websocket_request_validation_exception_handler(websocket: Any, exc: Any) -> None:
    return None
