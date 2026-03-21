from __future__ import annotations

from ._vendor import import_module_fallback

BackgroundTasks = import_module_fallback(None, "fastapi.background").BackgroundTasks

__all__ = ["BackgroundTasks"]
