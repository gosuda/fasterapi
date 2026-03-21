from __future__ import annotations

import sys

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

import fastapi.sse as _fastapi_sse

sys.modules[__name__] = _fastapi_sse
