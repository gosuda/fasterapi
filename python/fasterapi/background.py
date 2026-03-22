from __future__ import annotations

from ._vendor import import_module_fallback

BackgroundTasks = import_module_fallback("fasterapi._core", "fastapi.background").BackgroundTasks

__all__ = ["BackgroundTasks"]
