from __future__ import annotations

from collections.abc import Callable
from typing import Any

DecoratedCallable = Callable[..., Any]


class APIRoute:
    def __init__(
        self,
        path: str = "/",
        endpoint: DecoratedCallable | None = None,
        *args: Any,
        name: str | None = None,
        methods: set[str] | None = None,
        method: str | None = None,
        **kwargs: Any,
    ) -> None:
        self.path = path
        self.path_format = path
        self.endpoint = endpoint
        self.args = args
        self.kwargs = kwargs
        self.name = name or getattr(endpoint, "__name__", "endpoint")
        selected_methods = methods or ({method} if method else {"GET"})
        self.methods = {item.upper() for item in selected_methods}


class APIWebSocketRoute(APIRoute):
    pass


class APIRouter:
    def __init__(self, *args: Any, **kwargs: Any) -> None:
        self.args = args
        self.kwargs = kwargs
        self.routes: list[Any] = []

    def add_api_route(self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any) -> APIRoute:
        route = APIRoute(path=path, endpoint=endpoint, *args, **kwargs)
        self.routes.append(route)
        return route

    def add_api_websocket_route(
        self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any
    ) -> APIWebSocketRoute:
        route = APIWebSocketRoute(path=path, endpoint=endpoint, *args, **kwargs)
        self.routes.append(route)
        return route

    def include_router(self, router: APIRouter, *args: Any, **kwargs: Any) -> None:
        self.routes.extend(getattr(router, "routes", []))

    def api_route(
        self, path: str, *args: Any, methods: list[str] | None = None, **kwargs: Any
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        selected_methods = set(methods or ["GET"])

        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_api_route(path, func, *args, methods=selected_methods, **kwargs)
            return func

        return decorator

    def get(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["GET"], **kwargs)

    def post(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["POST"], **kwargs)

    def put(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["PUT"], **kwargs)

    def delete(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["DELETE"], **kwargs)

    def patch(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["PATCH"], **kwargs)

    def head(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["HEAD"], **kwargs)

    def options(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["OPTIONS"], **kwargs)

    def websocket(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_api_websocket_route(path, func, *args, **kwargs)
            return func

        return decorator
