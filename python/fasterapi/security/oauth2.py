from __future__ import annotations

from .._vendor import export_symbols

__all__ = [
    "OAuth2",
    "OAuth2AuthorizationCodeBearer",
    "OAuth2PasswordBearer",
    "OAuth2PasswordRequestForm",
    "OAuth2PasswordRequestFormStrict",
    "SecurityScopes",
]

globals().update(export_symbols(None, "fastapi.security.oauth2", __all__))
