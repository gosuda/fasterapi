from __future__ import annotations

import sys

from ._vendor import import_module_fallback

# Use vendored FastAPI routing as primary (APIRoute/APIWebSocketRoute have
# full FastAPI-compatible init signatures). Our Rust route module serves
# as the internal pipeline; the routing module provides the public API.
sys.modules[__name__] = import_module_fallback("fastapi.routing", "fasterapi._core.app.route")
