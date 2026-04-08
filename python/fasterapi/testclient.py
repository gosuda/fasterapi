from __future__ import annotations

import contextlib
import time

from ._vendor import import_module_fallback

_starlette_testclient = import_module_fallback(None, "starlette.testclient")
_BaseTestClient = _starlette_testclient.TestClient
_WebSocketTestSession = _starlette_testclient.WebSocketTestSession

# --- Patch WebSocketTestSession to fix disconnect/cancel race ---
#
# Starlette's ExitStack runs (LIFO):
#   1. self.close(1000)           -- queues disconnect in receive stream
#   2. portal.call(cs.cancel)     -- cancels the CancelScope wrapping _run
#   3. fut.result()               -- re-raises app exceptions
#
# With FasterAPI's async bridge the portal thread sometimes needs one
# extra event-loop tick to deliver the disconnect message to the ASGI
# handler before cs.cancel() fires.  Without the yield, the CancelScope
# swallows the exception and fut.result() returns None.
#
# Fix: insert time.sleep(0.01) between close() and cancel() callbacks.

_original_enter = _WebSocketTestSession.__enter__


def _patched_enter(self):  # type: ignore[no-untyped-def]
    with contextlib.ExitStack() as stack:
        self.portal = portal = stack.enter_context(self.portal_factory())
        fut, cs = portal.start_task(self._run)
        stack.callback(fut.result)
        stack.callback(portal.call, cs.cancel)
        stack.callback(time.sleep, 0.01)  # <-- yield to portal thread
        self.send({"type": "websocket.connect"})
        message = self.receive()
        self._raise_on_close(message)
        self.accepted_subprotocol = message.get("subprotocol", None)
        self.extra_headers = message.get("headers", None)
        stack.callback(self.close, 1000)
        self.exit_stack = stack.pop_all()
        return self


_WebSocketTestSession.__enter__ = _patched_enter

TestClient = _BaseTestClient

__all__ = ["TestClient"]
