from __future__ import annotations

from typing import Any


def get_openapi(
    *args: Any,
    title: str = "FasterAPI",
    version: str = "0.0.0",
    routes: list[Any] | None = None,
    **kwargs: Any,
) -> dict[str, Any]:
    return {
        "openapi": "3.1.0",
        "info": {"title": title, "version": version},
        "paths": {},
        "components": {},
    }
