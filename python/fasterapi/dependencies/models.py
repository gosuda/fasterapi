from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any


@dataclass
class Dependant:
    path_params: list[Any] = field(default_factory=list)
    query_params: list[Any] = field(default_factory=list)
    header_params: list[Any] = field(default_factory=list)
    cookie_params: list[Any] = field(default_factory=list)
    body_params: list[Any] = field(default_factory=list)
    dependencies: list[Any] = field(default_factory=list)
    name: str | None = None
    call: Any = None
    request_param_name: str | None = None
    websocket_param_name: str | None = None
    http_connection_param_name: str | None = None
    response_param_name: str | None = None
    background_tasks_param_name: str | None = None
    security_scopes_param_name: str | None = None
    own_oauth_scopes: list[str] = field(default_factory=list)
    parent_oauth_scopes: list[str] = field(default_factory=list)
    use_cache: bool = True
    path: str | None = None
    scope: str | None = None
    cache_key: tuple[Any, tuple[str, ...], str] = (None, (), "")

    @property
    def oauth_scopes(self) -> list[str]:
        return [*self.parent_oauth_scopes, *self.own_oauth_scopes]
