from __future__ import annotations

from typing import Any

try:
    from fasterapi._core.compat import (  # type: ignore[import]
        lenient_issubclass as lenient_issubclass,
        field_annotation_is_scalar as field_annotation_is_scalar,
        field_annotation_is_sequence as field_annotation_is_sequence,
        field_annotation_is_scalar_sequence as field_annotation_is_scalar_sequence,
        value_is_sequence as value_is_sequence,
        is_bytes_or_nonable_bytes_annotation as is_bytes_or_nonable_bytes_annotation,
        is_uploadfile_or_nonable_uploadfile_annotation as is_uploadfile_or_nonable_uploadfile_annotation,
        is_bytes_sequence_annotation as is_bytes_sequence_annotation,
        is_uploadfile_sequence_annotation as is_uploadfile_sequence_annotation,
        is_pydantic_v1_model_instance as is_pydantic_v1_model_instance,
        annotation_is_pydantic_v1 as annotation_is_pydantic_v1,
        PYDANTIC_VERSION_MINOR_TUPLE as PYDANTIC_VERSION_MINOR_TUPLE,
        sequence_types as sequence_types,
    )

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
