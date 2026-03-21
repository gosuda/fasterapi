from __future__ import annotations

from dataclasses import dataclass
from typing import Any

from fasterapi.exceptions import HTTPException


@dataclass
class APIKey:
    name: str
    in_: str
    description: str | None = None


class APIKeyBase:
    def __init__(
        self,
        location: str,
        name: str,
        description: str | None = None,
        scheme_name: str | None = None,
        auto_error: bool = True,
    ) -> None:
        self.model = APIKey(name=name, in_=location, description=description)
        self.scheme_name = scheme_name or self.__class__.__name__
        self.auto_error = auto_error

    def make_not_authenticated_error(self) -> HTTPException:
        return HTTPException(
            status_code=401,
            detail="Not authenticated",
            headers={"WWW-Authenticate": "APIKey"},
        )

    def check_api_key(self, api_key: str | None) -> str | None:
        if api_key:
            return api_key
        if self.auto_error:
            raise self.make_not_authenticated_error()
        return None


class APIKeyQuery(APIKeyBase):
    def __init__(
        self,
        *,
        name: str,
        scheme_name: str | None = None,
        description: str | None = None,
        auto_error: bool = True,
    ) -> None:
        super().__init__("query", name, description, scheme_name, auto_error)

    async def __call__(self, request: Any) -> str | None:
        query_params = getattr(request, "query_params", {})
        return self.check_api_key(query_params.get(self.model.name))


class APIKeyHeader(APIKeyBase):
    def __init__(
        self,
        *,
        name: str,
        scheme_name: str | None = None,
        description: str | None = None,
        auto_error: bool = True,
    ) -> None:
        super().__init__("header", name, description, scheme_name, auto_error)

    async def __call__(self, request: Any) -> str | None:
        headers = getattr(request, "headers", {})
        return self.check_api_key(headers.get(self.model.name))


class APIKeyCookie(APIKeyBase):
    def __init__(
        self,
        *,
        name: str,
        scheme_name: str | None = None,
        description: str | None = None,
        auto_error: bool = True,
    ) -> None:
        super().__init__("cookie", name, description, scheme_name, auto_error)

    async def __call__(self, request: Any) -> str | None:
        cookies = getattr(request, "cookies", {})
        return self.check_api_key(cookies.get(self.model.name))
