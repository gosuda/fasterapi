from __future__ import annotations

from fastapi.security.api_key import APIKeyCookie as APIKeyCookie
from fastapi.security.api_key import APIKeyHeader as APIKeyHeader
from fastapi.security.api_key import APIKeyQuery as APIKeyQuery

__all__ = ["APIKeyCookie", "APIKeyHeader", "APIKeyQuery"]
