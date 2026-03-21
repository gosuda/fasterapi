from __future__ import annotations

from ._vendor import ensure_vendored_packages

ensure_vendored_packages()

from fastapi.encoders import ENCODERS_BY_TYPE as ENCODERS_BY_TYPE
from fastapi.encoders import generate_encoders_by_class_tuples as generate_encoders_by_class_tuples
from fastapi.encoders import jsonable_encoder as jsonable_encoder

__all__ = [
    "ENCODERS_BY_TYPE",
    "generate_encoders_by_class_tuples",
    "jsonable_encoder",
]
