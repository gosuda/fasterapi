from __future__ import annotations

from collections.abc import Callable
from typing import Any

from .params import Body as BodyInfo
from .params import Cookie as CookieInfo
from .params import Depends as DependsInfo
from .params import File as FileInfo
from .params import Form as FormInfo
from .params import Header as HeaderInfo
from .params import Path as PathInfo
from .params import Query as QueryInfo
from .params import Security as SecurityInfo


def Path(default: Any = ..., **kwargs: Any) -> PathInfo:  # noqa: N802
    return PathInfo(default=default, **kwargs)


def Query(default: Any = None, **kwargs: Any) -> QueryInfo:  # noqa: N802
    return QueryInfo(default=default, **kwargs)


def Header(default: Any = None, **kwargs: Any) -> HeaderInfo:  # noqa: N802
    return HeaderInfo(default=default, **kwargs)


def Cookie(default: Any = None, **kwargs: Any) -> CookieInfo:  # noqa: N802
    return CookieInfo(default=default, **kwargs)


def Body(default: Any = None, **kwargs: Any) -> BodyInfo:  # noqa: N802
    return BodyInfo(default=default, **kwargs)


def Form(default: Any = None, **kwargs: Any) -> FormInfo:  # noqa: N802
    return FormInfo(default=default, **kwargs)


def File(default: Any = None, **kwargs: Any) -> FileInfo:  # noqa: N802
    return FileInfo(default=default, **kwargs)


def Depends(dependency: Callable[..., Any] | None = None, **kwargs: Any) -> DependsInfo:  # noqa: N802
    return DependsInfo(dependency=dependency, **kwargs)


def Security(dependency: Callable[..., Any] | None = None, **kwargs: Any) -> SecurityInfo:
    return SecurityInfo(dependency=dependency, **kwargs)
