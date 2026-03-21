from __future__ import annotations

import re
from typing import Any


def is_body_allowed_for_status_code(status_code: int | str | None) -> bool:
    if status_code is None:
        return True
    if status_code in {"default", "1XX", "2XX", "3XX", "4XX", "5XX"}:
        return True
    code = int(status_code)
    return not (code < 200 or code in {204, 205, 304})


def get_path_param_names(path: str) -> set[str]:
    return set(re.findall(r"{(.*?)}", path))


def create_model_field(
    name: str,
    type_: Any,
    default: Any = None,
    field_info: Any = None,
    alias: str | None = None,
    mode: str = "validation",
) -> dict[str, Any]:
    return {
        "name": name,
        "type": type_,
        "default": default,
        "field_info": field_info,
        "alias": alias,
        "mode": mode,
    }


def generate_operation_id_for_path(*, name: str, path: str, method: str) -> str:
    return re.sub(r"\W", "_", f"{name}{path}_{method.lower()}")


def generate_unique_id(route: Any) -> str:
    name = getattr(route, "name", "route")
    path = getattr(route, "path_format", "/")
    methods = list(getattr(route, "methods", ["GET"]))
    return re.sub(r"\W", "_", f"{name}{path}_{methods[0].lower()}")


def deep_dict_update(main_dict: dict[Any, Any], update_dict: dict[Any, Any]) -> None:
    for key, value in update_dict.items():
        if isinstance(main_dict.get(key), dict) and isinstance(value, dict):
            deep_dict_update(main_dict[key], value)
        elif isinstance(main_dict.get(key), list) and isinstance(value, list):
            main_dict[key] = main_dict[key] + value
        else:
            main_dict[key] = value


def get_value_or_default(first_item: Any, *extra_items: Any) -> Any:
    for item in (first_item,) + extra_items:
        if not hasattr(item, "value"):
            return item
    return first_item
