from __future__ import annotations

from fastapi.security.oauth2 import OAuth2 as OAuth2
from fastapi.security.oauth2 import OAuth2AuthorizationCodeBearer as OAuth2AuthorizationCodeBearer
from fastapi.security.oauth2 import OAuth2PasswordBearer as OAuth2PasswordBearer
from fastapi.security.oauth2 import OAuth2PasswordRequestForm as OAuth2PasswordRequestForm
from fastapi.security.oauth2 import OAuth2PasswordRequestFormStrict as OAuth2PasswordRequestFormStrict
from fastapi.security.oauth2 import SecurityScopes as SecurityScopes

__all__ = [
    "OAuth2",
    "OAuth2AuthorizationCodeBearer",
    "OAuth2PasswordBearer",
    "OAuth2PasswordRequestForm",
    "OAuth2PasswordRequestFormStrict",
    "SecurityScopes",
]
