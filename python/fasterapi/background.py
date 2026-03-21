from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.background import BackgroundTasks as BackgroundTasks

__all__ = ["BackgroundTasks"]
