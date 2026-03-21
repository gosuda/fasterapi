"""Dependency utilities -- delegates to vendored fastapi.dependencies.utils."""

from fasterapi._vendor import ensure_vendored_packages as _ensure

_ensure()

from fastapi.dependencies.utils import *  # noqa: E402, F401, F403
from fastapi.dependencies.utils import get_typed_annotation  # noqa: E402, F401
