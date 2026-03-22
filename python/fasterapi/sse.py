from __future__ import annotations

import sys

from ._vendor import import_module_fallback

# Vendored FastAPI SSE as primary (ServerSentEvent, EventSourceResponse).
sys.modules[__name__] = import_module_fallback("fastapi.sse", "fasterapi._core.asgi")
