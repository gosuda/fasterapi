from __future__ import annotations

import functools as _functools
from typing import Any

try:
    import sys as _sys

    _core = _sys.modules.get("fasterapi._core")
    if _core is None:
        raise ImportError("_core not loaded yet")
    _compat_mod = getattr(_core, "compat", None)
    if _compat_mod is None:
        raise ImportError("_core.compat not available yet")
    ModelField = _compat_mod.ModelField
    Undefined = _compat_mod.Undefined
    get_definitions = _compat_mod.get_definitions
    get_missing_field_error = _compat_mod.get_missing_field_error
    get_model_fields = _compat_mod.get_model_fields
    get_model_name_map = _compat_mod.get_model_name_map
    get_schema_from_model_field = _compat_mod.get_schema_from_model_field
    is_scalar_field = _compat_mod.is_scalar_field
    copy_field_info = _compat_mod.copy_field_info
    create_body_model = _compat_mod.create_body_model
    normalize_name = _compat_mod.normalize_name
    serialize_sequence_value = _compat_mod.serialize_sequence_value

    RequiredParam = Undefined

    from pydantic import (
        PydanticSchemaGenerationError as PydanticSchemaGenerationError,
    )
    from pydantic import PydanticUndefinedAnnotation as PydanticUndefinedAnnotation
    from pydantic import ValidationError as ValidationError
    from pydantic._internal._schema_generation_shared import (
        GetJsonSchemaHandler as GetJsonSchemaHandler,
    )
    from pydantic._internal._typing_extra import (
        eval_type_lenient as evaluate_forwardref,
    )
    from pydantic.fields import FieldInfo as FieldInfo
    from pydantic.json_schema import JsonSchemaValue as JsonSchemaValue
    from pydantic_core import CoreSchema as CoreSchema
    from pydantic_core import Url as Url
    from pydantic_core.core_schema import (
        with_info_plain_validator_function as with_info_plain_validator_function,
    )

    @_functools.lru_cache
    def get_cached_model_fields(model: Any) -> tuple[Any, ...]:  # type: ignore[misc]
        return tuple(get_model_fields(model))

    def get_flat_models_from_fields(*args: Any, **kwargs: Any) -> set[Any]:
        return set()

except ImportError:
    # Fallback stubs if _core.compat not available
    from dataclasses import dataclass

    class _UndefinedType:
        def __repr__(self) -> str:
            return "Undefined"

    Undefined = _UndefinedType()  # type: ignore[assignment]
    RequiredParam = Undefined  # type: ignore[assignment]
    Url = str  # type: ignore[assignment,misc]

    class PydanticSchemaGenerationError(Exception):  # type: ignore[no-redef]
        pass

    @dataclass
    class ModelField:  # type: ignore[no-redef]
        name: str
        field_info: Any = None
        mode: str = "validation"

        @property
        def default(self) -> Any:
            return getattr(self.field_info, "default", Undefined)

    def copy_field_info(field_info: Any) -> Any:  # type: ignore[misc]
        return field_info

    def create_body_model(*args: Any, **kwargs: Any) -> dict[str, Any]:  # type: ignore[misc]
        return {"args": args, "kwargs": kwargs}

    def evaluate_forwardref(value: Any, *args: Any, **kwargs: Any) -> Any:  # type: ignore[misc]
        return value

    def get_cached_model_fields(*args: Any, **kwargs: Any) -> list[Any]:  # type: ignore[misc]
        return []

    def get_definitions(*args: Any, **kwargs: Any) -> tuple[dict[str, Any], dict[str, Any]]:  # type: ignore[misc]
        return {}, {}

    def get_flat_models_from_fields(*args: Any, **kwargs: Any) -> set[Any]:  # type: ignore[misc]
        return set()

    def get_missing_field_error(*args: Any, **kwargs: Any) -> dict[str, Any]:  # type: ignore[misc]
        return {"type": "missing"}

    def get_model_name_map(*args: Any, **kwargs: Any) -> dict[Any, str]:  # type: ignore[misc]
        return {}

    def get_schema_from_model_field(*args: Any, **kwargs: Any) -> dict[str, Any]:  # type: ignore[misc]
        return {}

    def is_scalar_field(*args: Any, **kwargs: Any) -> bool:  # type: ignore[misc]
        return True

    def serialize_sequence_value(*args: Any, value: Any = None, **kwargs: Any) -> Any:  # type: ignore[misc]
        return value

    def with_info_plain_validator_function(function: Any) -> Any:  # type: ignore[misc]
        return function

    def normalize_name(name: str) -> str:  # type: ignore[misc]
        import re

        return re.sub(r"[^a-zA-Z0-9.\-_]", "_", name)

    def get_model_fields(model: Any) -> list[Any]:  # type: ignore[misc]
        return []
