from __future__ import annotations

from collections.abc import Callable
from types import SimpleNamespace
from typing import Any

from .routing import APIRoute, APIRouter, APIWebSocketRoute

DecoratedCallable = Callable[..., Any]


class FasterAPI:
    def __init__(
        self,
        *args: Any,
        title: str = "FasterAPI",
        routes: list[Any] | None = None,
        **kwargs: Any,
    ) -> None:
        self.args = args
        self.kwargs = {"routes": routes, **kwargs}
        self.title = title
        for name, value in kwargs.items():
            setattr(self, name, value)

        self.router = APIRouter(routes=routes, dependency_overrides_provider=self)
        self.routes = self.router.routes
        self.webhooks = APIRouter()
        self.state = SimpleNamespace()
        self.dependency_overrides: dict[Any, Any] = {}
        self.openapi_schema: dict[str, Any] | None = None
        self.user_middleware: list[tuple[Any, dict[str, Any]]] = []
        self.middleware_stack: Any = None
        self.exception_handlers: dict[Any, DecoratedCallable] = {}

    def _build_openapi_paths(self, routes: list[Any]) -> dict[str, Any]:
        schema: dict[str, Any] = {}
        for route in routes:
            path = getattr(route, "path", None)
            methods = getattr(route, "methods", None)
            if not path or not methods:
                continue
            path_item = schema.setdefault(path, {})
            for method in methods:
                path_item[str(method).lower()] = {"operationId": getattr(route, "name", "endpoint")}
        return schema

    def _render_path(self, path: str, path_params: dict[str, Any]) -> str:
        rendered = path
        for key, value in path_params.items():
            rendered = rendered.replace(f"{{{key}}}", str(value))
        return rendered

    def add_middleware(self, middleware_class: Any, **options: Any) -> None:
        self.user_middleware.append((middleware_class, options))
        return None

    def add_api_route(self, path: str, endpoint: DecoratedCallable, *args: Any, **kwargs: Any) -> APIRoute:
        return self.router.add_api_route(path, endpoint, *args, **kwargs)

    def add_route(
        self,
        path: str,
        route: DecoratedCallable,
        methods: list[str] | set[str] | tuple[str, ...] | None = None,
        name: str | None = None,
    ) -> APIRoute:
        return self.router.add_route(path, route, methods=methods, name=name)

    def add_api_websocket_route(
        self,
        path: str,
        endpoint: DecoratedCallable,
        *args: Any,
        **kwargs: Any,
    ) -> APIWebSocketRoute:
        return self.router.add_api_websocket_route(path, endpoint, *args, **kwargs)

    def add_websocket_route(
        self,
        path: str,
        route: DecoratedCallable,
        name: str | None = None,
    ) -> APIWebSocketRoute:
        return self.router.add_websocket_route(path, route, name=name)

    def include_router(self, router: APIRouter, *args: Any, **kwargs: Any) -> None:
        self.router.include_router(router, *args, **kwargs)
        return None

    def mount(self, path: str, app: Any = None, name: str | None = None) -> None:
        self.routes.append(SimpleNamespace(path=path, app=app, name=name))
        return None

    def host(self, host: str, app: Any = None, name: str | None = None) -> None:
        self.routes.append(SimpleNamespace(host=host, app=app, name=name))
        return None

    def build_middleware_stack(self) -> Any:
        return self

    def setup(self) -> None:
        self.middleware_stack = self.build_middleware_stack()
        return None

    def openapi(self) -> dict[str, Any]:
        if self.openapi_schema is None:
            self.openapi_schema = {
                "openapi": "3.1.0",
                "info": {"title": self.title, "version": getattr(self, "version", "0.0.0")},
                "paths": self._build_openapi_paths(self.routes),
                "webhooks": self._build_openapi_paths(self.webhooks.routes),
            }
        return self.openapi_schema

    def route(
        self,
        path: str,
        methods: list[str] | set[str] | tuple[str, ...] | None = None,
        name: str | None = None,
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.route(path, methods=methods, name=name)

    def api_route(
        self,
        path: str,
        *args: Any,
        methods: list[str] | None = None,
        **kwargs: Any,
    ) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.api_route(path, *args, methods=methods, **kwargs)

    def get(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.get(path, *args, **kwargs)

    def post(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.post(path, *args, **kwargs)

    def put(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.put(path, *args, **kwargs)

    def delete(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.delete(path, *args, **kwargs)

    def patch(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.patch(path, *args, **kwargs)

    def head(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.head(path, *args, **kwargs)

    def options(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.options(path, *args, **kwargs)

    def trace(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.trace(path, *args, **kwargs)

    def websocket(self, path: str, *args: Any, **kwargs: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.websocket(path, *args, **kwargs)

    def websocket_route(self, path: str, name: str | None = None) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.websocket_route(path, name=name)

    def middleware(self, middleware_type: str) -> Callable[[DecoratedCallable], DecoratedCallable]:
        del middleware_type

        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            return func

        return decorator

    def on_event(self, event_type: str) -> Callable[[DecoratedCallable], DecoratedCallable]:
        return self.router.on_event(event_type)

    def exception_handler(self, exc_class_or_status_code: Any) -> Callable[[DecoratedCallable], DecoratedCallable]:
        def decorator(func: DecoratedCallable) -> DecoratedCallable:
            self.exception_handlers[exc_class_or_status_code] = func
            return func

        return decorator

    def url_path_for(self, name: str, **path_params: Any) -> str:
        for route in [*self.routes, *self.webhooks.routes]:
            if getattr(route, "name", None) == name:
                return self._render_path(getattr(route, "path", "/"), path_params)
        return "/"


FastAPI = FasterAPI
