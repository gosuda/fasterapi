from __future__ import annotations

from dataclasses import dataclass
from typing import Any


class _UndefinedType:
    def __repr__(self) -> str:
        return "Undefined"


Undefined = _UndefinedType()
RequiredParam = Undefined
Url = str


class PydanticSchemaGenerationError(Exception):
    pass


@dataclass
class ModelField:
    name: str
    field_info: Any = None
    mode: str = "validation"

    @property
    def default(self) -> Any:
        return getattr(self.field_info, "default", Undefined)


def copy_field_info(field_info: Any) -> Any:
    return field_info


def create_body_model(*args: Any, **kwargs: Any) -> dict[str, Any]:
    return {"args": args, "kwargs": kwargs}


def evaluate_forwardref(value: Any, *args: Any, **kwargs: Any) -> Any:
    return value


def get_cached_model_fields(*args: Any, **kwargs: Any) -> list[Any]:
    return []


def get_definitions(*args: Any, **kwargs: Any) -> tuple[dict[str, Any], dict[str, Any]]:
    return {}, {}


def get_flat_models_from_fields(*args: Any, **kwargs: Any) -> set[Any]:
    return set()


def get_missing_field_error(*args: Any, **kwargs: Any) -> dict[str, Any]:
    return {"type": "missing"}


def get_model_name_map(*args: Any, **kwargs: Any) -> dict[Any, str]:
    return {}


def get_schema_from_model_field(*args: Any, **kwargs: Any) -> dict[str, Any]:
    return {}


def is_scalar_field(*args: Any, **kwargs: Any) -> bool:
    return True


def serialize_sequence_value(*args: Any, value: Any = None, **kwargs: Any) -> Any:
    return value


def with_info_plain_validator_function(function: Any) -> Any:
    return function
