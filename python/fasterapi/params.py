from __future__ import annotations

from collections.abc import Callable
from enum import Enum
from typing import Any

from ._compat import Undefined
from .datastructures import _Unset


class ParamTypes(Enum):
    query = "query"
    header = "header"
    path = "path"
    cookie = "cookie"


class Param:
    in_: ParamTypes | None = None

    def __init__(self, default: Any = Undefined, **kwargs: Any) -> None:
        self.default = default
        self.extra = dict(kwargs)
        self.example = kwargs.get("example", _Unset)
        self.include_in_schema = kwargs.get("include_in_schema", True)
        self.openapi_examples = kwargs.get("openapi_examples")

    def __repr__(self) -> str:
        return f"{self.__class__.__name__}({self.default!r})"


class Path(Param):
    in_ = ParamTypes.path


class Query(Param):
    in_ = ParamTypes.query


class Header(Param):
    in_ = ParamTypes.header


class Cookie(Param):
    in_ = ParamTypes.cookie


class Body(Param):
    pass


class Form(Body):
    pass


class File(Form):
    pass


class Depends:
    def __init__(
        self,
        dependency: Callable[..., Any] | None = None,
        *,
        use_cache: bool = True,
        scope: str | None = None,
    ) -> None:
        self.dependency = dependency
        self.use_cache = use_cache
        self.scope = scope


class Security(Depends):
    def __init__(
        self,
        dependency: Callable[..., Any] | None = None,
        *,
        scopes: list[str] | None = None,
        use_cache: bool = True,
        scope: str | None = None,
    ) -> None:
        super().__init__(dependency=dependency, use_cache=use_cache, scope=scope)
        self.scopes = scopes or []
