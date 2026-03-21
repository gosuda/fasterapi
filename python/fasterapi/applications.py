from __future__ import annotations

from collections.abc import Callable
from types import SimpleNamespace
from typing import Any

from .routing import APIRoute, APIRouter, APIWebSocketRoute

DecoratedCallable = Callable[..., Any]


class FasterAPI:
    def __init__(self, *args: Any, title: str = "FasterAPI", **kwargs: Any) -> None:
        self.args = args
        self.kwargs = kwargs
        self.title = title
        self.routes: list[Any] = []
        self.router = APIRouter()
        self.state = SimpleNamespace()
        self.dependency_overrides: dict[Any, Any] = {}
        self.openapi_schema: dict[str, Any] | None = None

    def add_api_route(self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any) -> APIRoute:
        route = APIRoute(path=path, endpoint=endpoint, args=args, kwargs=kwargs)
        self.routes.append(route)
        self.router.routes.append(route)
        return route

    def add_api_websocket_route(
        self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any
    ) -> APIWebSocketRoute:
        route = APIWebSocketRoute(path=path, endpoint=endpoint, args=args, kwargs=kwargs)
        self.routes.append(route)
        self.router.routes.append(route)
        return route

    def include_router(self, router: APIRouter, *args: Any, **kwargs: Any) -> None:
        self.routes.extend(getattr(router, "routes", []))

    def mount(self, *args: Any, **kwargs: Any) -> None:
        return None

    def openapi(self) -> dict[str, Any]:
        if self.openapi_schema is None:
            self.openapi_schema = {
                "openapi": "3.1.0",
                "info": {"title": self.title, "version": "0.0.0"},
                "paths": {},
            }
        return self.openapi_schema

    def _route_decorator(
        self, method: str, path: str, *args: Any, **kwargs: Any
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_api_route(path, func, *args, method=method, **kwargs)
            return func

        return decorator

    def api_route(
        self, path: str, *args: Any, methods: list[str] | None = None, **kwargs: Any
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        method = (methods or ["GET"])[0]
        return self._route_decorator(method, path, *args, **kwargs)

    def get(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("GET", path, *args, **kwargs)

    def post(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("POST", path, *args, **kwargs)

    def put(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("PUT", path, *args, **kwargs)

    def delete(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("DELETE", path, *args, **kwargs)

    def patch(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("PATCH", path, *args, **kwargs)

    def head(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("HEAD", path, *args, **kwargs)

    def options(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self._route_decorator("OPTIONS", path, *args, **kwargs)

    def websocket(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_api_websocket_route(path, func, *args, **kwargs)
            return func

        return decorator

    def middleware(self, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            return func

        return decorator

    def on_event(self, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            return func

        return decorator

    def exception_handler(self, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            return func

        return decorator


FastAPI = FasterAPI
