"""FasterAPI test client.

Re-exports Starlette's ``TestClient`` with a targeted fix for a WebSocket
disconnect/cancel race condition.

Problem
-------
Starlette's ``WebSocketTestSession.__enter__`` builds an ``ExitStack`` that
runs (LIFO):

    1. ``self.close(1000)``         -- queues disconnect
    2. ``portal.call(cs.cancel)``   -- cancels the task scope
    3. ``fut.result()``             -- re-raises app exceptions

FasterAPI's Rust async bridge (PyO3 + tokio) needs at least one event-loop
tick to deliver the disconnect message to the ASGI handler before the
CancelScope fires.  Without the yield, the scope is cancelled before the
handler sees the disconnect, so exceptions raised during teardown are
swallowed and ``fut.result()`` returns None.

Fix
---
Insert ``time.sleep(0.01)`` as an ExitStack callback between ``close()``
and ``cs.cancel()``, giving the portal thread time to process the message.

Written against starlette 0.46.x ``WebSocketTestSession``.
"""

from __future__ import annotations

import contextlib
import logging
import time
from typing import Any

from ._vendor import import_module_fallback

logger = logging.getLogger("fasterapi.testclient")

_starlette_testclient = import_module_fallback(None, "starlette.testclient")
_BaseTestClient: type = _starlette_testclient.TestClient
_WebSocketTestSession: type = _starlette_testclient.WebSocketTestSession

# --- Patch ---
# Only check methods defined on the class; portal_factory is an instance
# attribute set in __init__, so we cannot hasattr-check it at import time.
_REQUIRED_METHODS = ("_run", "send", "receive", "_raise_on_close")

if all(hasattr(_WebSocketTestSession, a) for a in _REQUIRED_METHODS):

    def _patched_enter(self: Any) -> Any:
        with contextlib.ExitStack() as stack:
            self.portal = portal = stack.enter_context(self.portal_factory())
            fut, cs = portal.start_task(self._run)
            stack.callback(fut.result)
            stack.callback(portal.call, cs.cancel)
            stack.callback(time.sleep, 0.01)
            self.send({"type": "websocket.connect"})
            message = self.receive()
            self._raise_on_close(message)
            self.accepted_subprotocol = message.get("subprotocol", None)
            self.extra_headers = message.get("headers", None)
            stack.callback(self.close, 1000)
            self.exit_stack = stack.pop_all()
            return self

    _WebSocketTestSession.__enter__ = _patched_enter  # type: ignore[attr-defined,assignment]
else:
    logger.warning(
        "WebSocketTestSession API has changed; skipping disconnect-race patch. "
        "WebSocket tests that rely on exception propagation may be flaky."
    )

TestClient = _BaseTestClient

__all__ = ["TestClient"]
