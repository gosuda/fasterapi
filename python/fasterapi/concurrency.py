from __future__ import annotations

from collections.abc import AsyncGenerator, AsyncIterator, Callable
from contextlib import asynccontextmanager
from typing import Any, TypeVar

_T = TypeVar("_T")


async def run_in_threadpool(func: Callable[..., _T], *args: Any, **kwargs: Any) -> _T:
    return func(*args, **kwargs)


async def iterate_in_threadpool(iterator: Any) -> AsyncIterator[Any]:
    for item in iterator:
        yield item


async def run_until_first_complete(*args: Any, **kwargs: Any) -> None:
    return None


@asynccontextmanager
async def contextmanager_in_threadpool(cm: Any) -> AsyncGenerator[Any]:
    yield cm.__enter__() if hasattr(cm, "__enter__") else cm
