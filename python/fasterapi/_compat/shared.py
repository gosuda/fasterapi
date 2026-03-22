from __future__ import annotations

from typing import Any

try:
    import sys as _sys

    _core = _sys.modules.get("fasterapi._core")
    if _core is None:
        raise ImportError("_core not loaded yet")
    _compat_mod = getattr(_core, "compat", None)
    if _compat_mod is None:
        raise ImportError("_core.compat not available yet")
    lenient_issubclass = _compat_mod.lenient_issubclass
    field_annotation_is_scalar = _compat_mod.field_annotation_is_scalar
    field_annotation_is_sequence = _compat_mod.field_annotation_is_sequence
    field_annotation_is_scalar_sequence = _compat_mod.field_annotation_is_scalar_sequence
    value_is_sequence = _compat_mod.value_is_sequence
    is_bytes_or_nonable_bytes_annotation = _compat_mod.is_bytes_or_nonable_bytes_annotation
    is_uploadfile_or_nonable_uploadfile_annotation = _compat_mod.is_uploadfile_or_nonable_uploadfile_annotation
    is_bytes_sequence_annotation = _compat_mod.is_bytes_sequence_annotation
    is_uploadfile_sequence_annotation = _compat_mod.is_uploadfile_sequence_annotation
    is_pydantic_v1_model_instance = _compat_mod.is_pydantic_v1_model_instance
    annotation_is_pydantic_v1 = _compat_mod.annotation_is_pydantic_v1
    PYDANTIC_VERSION_MINOR_TUPLE = _compat_mod.PYDANTIC_VERSION_MINOR_TUPLE
    sequence_types = _compat_mod.sequence_types

    def field_annotation_is_complex(annotation: Any) -> bool:
        return not field_annotation_is_scalar(annotation)

    def is_pydantic_v1_model_class(cls: Any) -> bool:
        return annotation_is_pydantic_v1(cls)

except ImportError:
    # Fallback: stub implementations
    from collections.abc import Sequence
    from typing import get_args, get_origin

    PYDANTIC_VERSION_MINOR_TUPLE = (2, 0)  # type: ignore[assignment]
    sequence_types = (list, tuple, set, frozenset)  # type: ignore[assignment]

    def annotation_is_pydantic_v1(annotation: Any) -> bool:  # type: ignore[misc]
        return False

    def field_annotation_is_scalar(annotation: Any) -> bool:  # type: ignore[misc]
        return get_origin(annotation) is None and annotation not in sequence_types

    def field_annotation_is_scalar_sequence(annotation: Any) -> bool:  # type: ignore[misc]
        return field_annotation_is_sequence(annotation)

    def field_annotation_is_sequence(annotation: Any) -> bool:  # type: ignore[misc]
        origin = get_origin(annotation)
        return origin in sequence_types or annotation in sequence_types

    def field_annotation_is_complex(annotation: Any) -> bool:  # type: ignore[misc]
        return not field_annotation_is_scalar(annotation)

    def is_bytes_or_nonable_bytes_annotation(annotation: Any) -> bool:  # type: ignore[misc]
        args = get_args(annotation)
        return annotation is bytes or bytes in args

    def is_bytes_sequence_annotation(annotation: Any) -> bool:  # type: ignore[misc]
        args = get_args(annotation)
        origin = get_origin(annotation)
        if origin in sequence_types:
            return any(arg is bytes for arg in args)
        return any(is_bytes_sequence_annotation(arg) for arg in args)

    def is_pydantic_v1_model_instance(value: Any) -> bool:  # type: ignore[misc]
        return False

    def is_pydantic_v1_model_class(cls: Any) -> bool:
        return False

    def is_uploadfile_or_nonable_uploadfile_annotation(annotation: Any) -> bool:  # type: ignore[misc]
        args = get_args(annotation)
        return getattr(annotation, "__name__", "") == "UploadFile" or any(
            getattr(arg, "__name__", "") == "UploadFile" for arg in args
        )

    def is_uploadfile_sequence_annotation(annotation: Any) -> bool:  # type: ignore[misc]
        args = get_args(annotation)
        origin = get_origin(annotation)
        if origin in sequence_types:
            return any(getattr(arg, "__name__", "") == "UploadFile" for arg in args)
        return any(is_uploadfile_sequence_annotation(arg) for arg in args)

    def lenient_issubclass(value: Any, class_or_tuple: Any) -> bool:  # type: ignore[misc]
        try:
            return issubclass(value, class_or_tuple)
        except TypeError:
            return False

    def value_is_sequence(value: Any) -> bool:  # type: ignore[misc]
        return isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray))
