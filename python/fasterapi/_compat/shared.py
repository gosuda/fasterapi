from __future__ import annotations

from collections.abc import Sequence
from typing import Any, get_args, get_origin

PYDANTIC_VERSION_MINOR_TUPLE = (2, 0)
sequence_types = (list, tuple, set, frozenset)


def annotation_is_pydantic_v1(annotation: Any) -> bool:
    return False


def field_annotation_is_scalar(annotation: Any) -> bool:
    return get_origin(annotation) is None and annotation not in sequence_types


def field_annotation_is_scalar_sequence(annotation: Any) -> bool:
    return field_annotation_is_sequence(annotation)


def field_annotation_is_sequence(annotation: Any) -> bool:
    origin = get_origin(annotation)
    return origin in sequence_types or annotation in sequence_types


def is_bytes_or_nonable_bytes_annotation(annotation: Any) -> bool:
    args = get_args(annotation)
    return annotation is bytes or bytes in args


def is_bytes_sequence_annotation(annotation: Any) -> bool:
    args = get_args(annotation)
    origin = get_origin(annotation)
    if origin in sequence_types:
        return any(arg is bytes for arg in args)
    return any(is_bytes_sequence_annotation(arg) for arg in args)


def is_pydantic_v1_model_instance(value: Any) -> bool:
    return False


def is_uploadfile_or_nonable_uploadfile_annotation(annotation: Any) -> bool:
    args = get_args(annotation)
    return getattr(annotation, "__name__", "") == "UploadFile" or any(
        getattr(arg, "__name__", "") == "UploadFile" for arg in args
    )


def is_uploadfile_sequence_annotation(annotation: Any) -> bool:
    args = get_args(annotation)
    origin = get_origin(annotation)
    if origin in sequence_types:
        return any(getattr(arg, "__name__", "") == "UploadFile" for arg in args)
    return any(is_uploadfile_sequence_annotation(arg) for arg in args)


def lenient_issubclass(value: Any, class_or_tuple: Any) -> bool:
    try:
        return issubclass(value, class_or_tuple)
    except TypeError:
        return False


def value_is_sequence(value: Any) -> bool:
    return isinstance(value, Sequence) and not isinstance(value, (str, bytes, bytearray))
