from __future__ import annotations

from collections.abc import Callable, Iterable
from typing import Any

DecoratedCallable = Callable[..., Any]


class APIRoute:
    def __init__(
        self,
        path: str = "/",
        endpoint: DecoratedCallable | None = None,
        *args: Any,
        name: str | None = None,
        methods: Iterable[str] | None = None,
        method: str | None = None,
        **kwargs: Any,
    ) -> None:
        self.path = path
        self.path_format = path
        self.endpoint = endpoint
        self.args = args
        self.kwargs = kwargs
        self.name = name or getattr(endpoint, "__name__", "endpoint")
        selected_methods = set(methods or ({method} if method else {"GET"}))
        self.methods = {item.upper() for item in selected_methods}


class APIWebSocketRoute(APIRoute):
    def __init__(self, *args: Any, **kwargs: Any) -> None:
        super().__init__(*args, **kwargs)
        self.methods = set()


class APIRouter:
    def __init__(
        self,
        *args: Any,
        routes: list[Any] | None = None,
        dependency_overrides_provider: Any = None,
        prefix: str = "",
        **kwargs: Any,
    ) -> None:
        self.args = args
        self.kwargs = kwargs
        self.prefix = prefix
        self.routes: list[Any] = list(routes or [])
        self.dependency_overrides_provider = dependency_overrides_provider
        self.on_startup: list[DecoratedCallable] = []
        self.on_shutdown: list[DecoratedCallable] = []

    def _full_path(self, path: str) -> str:
        if not self.prefix:
            return path
        if not path or path == "/":
            return self.prefix or "/"
        return f"{self.prefix.rstrip('/')}/{path.lstrip('/')}"

    def _copy_route_with_prefix(self, route: Any, prefix: str) -> Any:
        if not prefix or not hasattr(route, "path"):
            return route
        route_cls = APIWebSocketRoute if isinstance(route, APIWebSocketRoute) else APIRoute
        return route_cls(
            path=f"{prefix.rstrip('/')}/{str(route.path).lstrip('/')}",
            endpoint=getattr(route, "endpoint", None),
            name=getattr(route, "name", None),
            methods=getattr(route, "methods", None),
            **getattr(route, "kwargs", {}),
        )

    def add_api_route(self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any) -> APIRoute:
        route = APIRoute(path=self._full_path(path), endpoint=endpoint, *args, **kwargs)
        self.routes.append(route)
        return route

    def add_route(
        self,
        path: str,
        route: DecoratedCallable,
        methods: list[str] | set[str] | tuple[str, ...] | None = None,
        name: str | None = None,
    ) -> APIRoute:
        return self.add_api_route(path, route, methods=methods, name=name)

    def add_api_websocket_route(
        self,
        path: str,
        endpoint: DecoratedCallable,
        *args: Any,
        **kwargs: Any,
    ) -> APIWebSocketRoute:
        route = APIWebSocketRoute(path=self._full_path(path), endpoint=endpoint, *args, **kwargs)
        self.routes.append(route)
        return route

    def add_websocket_route(
        self,
        path: str,
        route: DecoratedCallable,
        name: str | None = None,
    ) -> APIWebSocketRoute:
        return self.add_api_websocket_route(path, route, name=name)

    def include_router(self, router: APIRouter, *args: Any, prefix: str = "", **kwargs: Any) -> None:
        del args, kwargs
        self.routes.extend(self._copy_route_with_prefix(route, prefix) for route in getattr(router, "routes", []))

    def route(
        self,
        path: str,
        methods: list[str] | set[str] | tuple[str, ...] | None = None,
        name: str | None = None,
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, methods=list(methods) if methods is not None else None, name=name)

    def api_route(
        self,
        path: str,
        *args: Any,
        methods: list[str] | None = None,
        **kwargs: Any,
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        selected_methods = methods or ["GET"]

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

    def trace(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.api_route(path, *args, methods=["TRACE"], **kwargs)

    def websocket(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_api_websocket_route(path, func, *args, **kwargs)
            return func

        return decorator

    def websocket_route(self, path: str, name: str | None = None) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.add_websocket_route(path, func, name=name)
            return func

        return decorator

    def on_event(self, event_type: str) -> Callable[[DecoratedCallable], DecoratedCallable]:
        handlers = self.on_startup if event_type == "startup" else self.on_shutdown

        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            handlers.append(func)
            return func

        return decorator

    async def _startup(self) -> None:
        for handler in self.on_startup:
            result = handler()
            if hasattr(result, "__await__"):
                await result

    async def _shutdown(self) -> None:
        for handler in self.on_shutdown:
            result = handler()
            if hasattr(result, "__await__"):
                await result
