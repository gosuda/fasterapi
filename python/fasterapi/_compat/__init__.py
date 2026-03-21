"""Pydantic compatibility layer -- delegates to vendored fastapi._compat."""

from fasterapi._vendor import ensure_vendored_packages as _ensure

_ensure()

# Re-export everything from vendored fastapi._compat
from fastapi._compat import *  # noqa: E402, F401, F403
from fastapi._compat import (  # noqa: E402, F401 -- explicit re-exports for type checkers
    ModelField,
    PydanticSchemaGenerationError,
    RequiredParam,
    Undefined,
    Url,
    copy_field_info,
    create_body_model,
    evaluate_forwardref,
    get_cached_model_fields,
    get_definitions,
    get_flat_models_from_fields,
    get_missing_field_error,
    get_model_name_map,
    get_schema_from_model_field,
    is_scalar_field,
    serialize_sequence_value,
    with_info_plain_validator_function,
)
