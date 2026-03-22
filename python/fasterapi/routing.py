from __future__ import annotations

import sys

from ._vendor import import_module_fallback

sys.modules[__name__] = import_module_fallback("fasterapi._core.app.route", "fastapi.routing")
