from __future__ import annotations

import importlib
import sys
from collections.abc import Iterable
from pathlib import Path
from types import ModuleType
from typing import Any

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


def _load_path(path: str) -> Any:
    try:
        return importlib.import_module(path)
    except ImportError:
        parts = path.split(".")
        for index in range(len(parts) - 1, 0, -1):
            module_name = ".".join(parts[:index])
            try:
                target: Any = importlib.import_module(module_name)
            except ImportError:
                continue
            for attr in parts[index:]:
                target = getattr(target, attr)
            return target
        raise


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


def load_vendor_module(module_name: str) -> ModuleType:
    ensure_vendored_packages()
    return importlib.import_module(module_name)


def import_module_fallback(primary_module: str | None, fallback_module: str) -> Any:
    if primary_module is not None:
        try:
            return _load_path(primary_module)
        except ImportError:
            pass
    return load_vendor_module(fallback_module)


def export_symbols(
    primary_module: str | None,
    fallback_module: str,
    names: Iterable[str],
) -> dict[str, Any]:
    primary: Any = None
    if primary_module is not None:
        try:
            primary = _load_path(primary_module)
        except ImportError:
            primary = None

    fallback: ModuleType | None = None
    exported: dict[str, Any] = {}
    for name in names:
        if primary is not None and hasattr(primary, name):
            exported[name] = getattr(primary, name)
            continue
        if fallback is None:
            fallback = load_vendor_module(fallback_module)
        exported[name] = getattr(fallback, name)
    return exported
