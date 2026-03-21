from __future__ import annotations

import types
from collections.abc import Callable
from enum import Enum
from typing import Any, TypeVar, Union

DecoratedCallable = TypeVar("DecoratedCallable", bound=Callable[..., Any])
UnionType = getattr(types, "UnionType", Union)
ModelNameMap = dict[type[Any] | type[Enum], str]
IncEx = Any
DependencyCacheKey = tuple[Callable[..., Any] | None, tuple[str, ...], str]
