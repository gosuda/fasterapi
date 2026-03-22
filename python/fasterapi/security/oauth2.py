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

# Use vendored FastAPI security types as primary (DI system recognizes them).
globals().update(export_symbols("fastapi.security.oauth2", "fasterapi._core.security", __all__))
