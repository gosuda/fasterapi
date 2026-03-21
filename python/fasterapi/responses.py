from __future__ import annotations

import json
from collections.abc import Iterable
from typing import Any


class Response:
    media_type = None

    def __init__(
        self,
        content: Any = None,
        status_code: int = 200,
        headers: dict[str, str] | None = None,
        media_type: str | None = None,
    ) -> None:
        self.content = content
        self.status_code = status_code
        self.headers = headers or {}
        if media_type is not None:
            self.media_type = media_type

    def render(self, content: Any) -> bytes:
        if content is None:
            return b""
        if isinstance(content, bytes):
            return content
        return str(content).encode()


class JSONResponse(Response):
    media_type = "application/json"

    def render(self, content: Any) -> bytes:
        return json.dumps(content).encode()


class HTMLResponse(Response):
    media_type = "text/html"


class PlainTextResponse(Response):
    media_type = "text/plain"


class RedirectResponse(Response):
    media_type = "text/plain"


class StreamingResponse(Response):
    def __init__(self, content: Iterable[Any] | Any = None, *args: Any, **kwargs: Any) -> None:
        super().__init__(content=content, *args, **kwargs)
        self.body_iterator = content


class FileResponse(Response):
    pass


class EventSourceResponse(StreamingResponse):
    media_type = "text/event-stream"


class UJSONResponse(JSONResponse):
    pass


class ORJSONResponse(JSONResponse):
    pass
