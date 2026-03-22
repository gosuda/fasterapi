"""FasterAPI application module.

Provides the FastAPI/FasterAPI application class backed by the Rust engine.
The imports are lazy to break the circular dependency during _core initialization:
fasterapi.__init__ -> applications.py -> _load_core() -> route helper -> fasterapi.params
"""

from __future__ import annotations

import sys
from typing import Any


def __getattr__(name: str) -> Any:
    if name in ("FastAPI", "FasterAPI", "APIRouter"):
        _core = sys.modules.get("fasterapi._core")
        if _core is None:
            from fasterapi._vendor import _load_core

            _core = _load_core()
        _app = _core.app
        # Cache to avoid repeated lookups
        _mod = sys.modules[__name__]
        _mod.FastAPI = _app.FastAPI
        _mod.FasterAPI = _app.FastAPI
        _mod.APIRouter = _app.APIRouter
        return getattr(_mod, name)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")


__all__ = ["APIRouter", "FastAPI", "FasterAPI"]
