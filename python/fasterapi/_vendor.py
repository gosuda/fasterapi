from __future__ import annotations

import sys
from pathlib import Path

_REPO_ROOT = Path(__file__).resolve().parents[2]
_VENDOR_ROOTS = {
    "starlette": _REPO_ROOT / "starlette",
    "fastapi": _REPO_ROOT / "fastapi",
    "uvicorn": _REPO_ROOT / "uvicorn",
}


def _needs_reset(name: str, expected_root: Path) -> bool:
    module = sys.modules.get(name)
    if module is None:
        return False

    module_file = getattr(module, "__file__", None)
    if module_file is not None:
        return not Path(module_file).resolve().is_relative_to(expected_root.resolve())

    module_paths = [Path(path).resolve() for path in getattr(module, "__path__", [])]
    return expected_root.resolve() not in module_paths


# Vendored dependencies live under nested repo directories. Put those package
# roots ahead of the workspace root so imports resolve to the actual packages
# instead of the top-level namespace directories.
def ensure_vendored_packages() -> None:
    for name, root in _VENDOR_ROOTS.items():
        if _needs_reset(name, root):
            sys.modules.pop(name, None)

    for root in reversed(tuple(_VENDOR_ROOTS.values())):
        root_str = str(root)
        if root_str not in sys.path:
            sys.path.insert(0, root_str)
