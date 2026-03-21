from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.exceptions import DependencyScopeError as DependencyScopeError
from fastapi.exceptions import FastAPIDeprecationWarning as FastAPIDeprecationWarning
from fastapi.exceptions import FastAPIError as FastAPIError
from fastapi.exceptions import HTTPException as HTTPException
from fastapi.exceptions import PydanticV1NotSupportedError as PydanticV1NotSupportedError
from fastapi.exceptions import RequestValidationError as RequestValidationError
from fastapi.exceptions import ResponseValidationError as ResponseValidationError
from fastapi.exceptions import ValidationException as ValidationException
from fastapi.exceptions import WebSocketException as WebSocketException
from fastapi.exceptions import WebSocketRequestValidationError as WebSocketRequestValidationError

__all__ = [
    "DependencyScopeError",
    "FastAPIDeprecationWarning",
    "FastAPIError",
    "HTTPException",
    "PydanticV1NotSupportedError",
    "RequestValidationError",
    "ResponseValidationError",
    "ValidationException",
    "WebSocketException",
    "WebSocketRequestValidationError",
]
