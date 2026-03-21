from __future__ import annotations

import sys

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

import fastapi.routing as _fastapi_routing

sys.modules[__name__] = _fastapi_routing
