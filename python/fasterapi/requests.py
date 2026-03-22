from __future__ import annotations

from ._vendor import export_symbols

__all__ = ["HTTPConnection", "Request"]

# Use starlette types for user-facing annotations (DI system recognizes them).
# Rust types are used internally for ASGI processing.
globals().update(export_symbols("starlette.requests", "fastapi.requests", __all__))
