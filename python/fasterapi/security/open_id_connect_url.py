from __future__ import annotations

from typing import Any

from fasterapi.exceptions import HTTPException


class OpenIdConnect:
    def __init__(
        self,
        *,
        openIdConnectUrl: str,
        scheme_name: str | None = None,
        description: str | None = None,
        auto_error: bool = True,
    ) -> None:
        self.model = {
            "type": "openIdConnect",
            "openIdConnectUrl": openIdConnectUrl,
            "description": description,
        }
        self.scheme_name = scheme_name or self.__class__.__name__
        self.auto_error = auto_error

    def make_not_authenticated_error(self) -> HTTPException:
        return HTTPException(
            status_code=401,
            detail="Not authenticated",
            headers={"WWW-Authenticate": "Bearer"},
        )

    async def __call__(self, request: Any) -> str | None:
        authorization = getattr(request, "headers", {}).get("Authorization")
        if not authorization:
            if self.auto_error:
                raise self.make_not_authenticated_error()
            return None
        return authorization
