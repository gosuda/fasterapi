# This file was extracted from embedded Python in src/app/application.rs. Do not edit inline.
from __future__ import annotations

import asyncio
import inspect
from contextlib import contextmanager, asynccontextmanager
from starlette.requests import Request
from starlette.routing import Route


class _LifespanWrapper:
    def __init__(self, app, on_startup, on_shutdown, lifespan, child_lifespans=None):
        self.app = app
        self.on_startup = list(on_startup or [])
        self.on_shutdown = list(on_shutdown or [])
        self.lifespan_handler = lifespan
        self.child_lifespans = list(child_lifespans or [])

    async def __call__(self, scope, receive, send):
        if scope['type'] != 'lifespan':
            await self.app(scope, receive, send)
            return
        started = False
        app = scope.get('app')
        try:
            event = await receive()
            # Run main app lifespan
            ctxs = []
            all_lifespans = list(self.child_lifespans)
            if self.lifespan_handler is not None:
                all_lifespans.append(self.lifespan_handler)
            for ls_fn in all_lifespans:
                if inspect.isasyncgenfunction(ls_fn):
                    ls_fn = asynccontextmanager(ls_fn)
                elif inspect.isgeneratorfunction(ls_fn):
                    ls_fn = contextmanager(ls_fn)
                ctx = ls_fn(app)
                if hasattr(ctx, '__aenter__'):
                    state = await ctx.__aenter__()
                else:
                    state = ctx.__enter__()
                ctxs.append(ctx)
                if state is not None:
                    if 'state' not in scope:
                        scope['state'] = {}
                    scope['state'].update(state)
            for handler in self.on_startup:
                if asyncio.iscoroutinefunction(handler):
                    await handler()
                else:
                    handler()
            await send({'type': 'lifespan.startup.complete'})
            started = True
            event = await receive()
        except Exception as exc:
            if not started:
                await send({'type': 'lifespan.startup.failed', 'message': str(exc)})
            raise
        finally:
            for handler in self.on_shutdown:
                if asyncio.iscoroutinefunction(handler):
                    await handler()
                else:
                    handler()
            for ctx in reversed(ctxs):
                try:
                    if hasattr(ctx, '__aexit__'):
                        await ctx.__aexit__(None, None, None)
                    else:
                        ctx.__exit__(None, None, None)
                except Exception:
                    pass
            if started:
                await send({'type': 'lifespan.shutdown.complete'})


def get_setup_routes(app):
    routes = []
    openapi_url = app.openapi_url
    docs_url = app.docs_url
    redoc_url = app.redoc_url
    oauth2_redirect_url = app.swagger_ui_oauth2_redirect_url
    title = app.title
    root_path_in_servers = app.root_path_in_servers
    swagger_ui_init_oauth = getattr(app, 'swagger_ui_init_oauth', None)
    swagger_ui_parameters = getattr(app, 'swagger_ui_parameters', None)

    if openapi_url:
        from fasterapi.responses import JSONResponse
        async def openapi_endpoint(request):
            root_path = request.scope.get('root_path', '').rstrip('/')
            schema = app.openapi()
            if root_path and root_path_in_servers:
                server_urls = {s.get('url') for s in schema.get('servers', [])}
                if root_path not in server_urls:
                    schema = dict(schema)
                    schema['servers'] = [{'url': root_path}] + schema.get('servers', [])
            return JSONResponse(schema)
        routes.append(Route(openapi_url, openapi_endpoint, include_in_schema=False))

    if openapi_url and docs_url:
        from fasterapi.openapi.docs import get_swagger_ui_html
        async def swagger_ui_html(request):
            root_path = request.scope.get('root_path', '').rstrip('/')
            full_openapi_url = root_path + openapi_url
            full_oauth2 = (root_path + oauth2_redirect_url) if oauth2_redirect_url else None
            return get_swagger_ui_html(
                openapi_url=full_openapi_url,
                title=title + ' - Swagger UI',
                oauth2_redirect_url=full_oauth2,
                init_oauth=swagger_ui_init_oauth,
                swagger_ui_parameters=swagger_ui_parameters,
            )
        routes.append(Route(docs_url, swagger_ui_html, include_in_schema=False))

        if oauth2_redirect_url:
            from fasterapi.openapi.docs import get_swagger_ui_oauth2_redirect_html
            async def swagger_ui_redirect(request):
                return get_swagger_ui_oauth2_redirect_html()
            routes.append(Route(oauth2_redirect_url, swagger_ui_redirect, include_in_schema=False))

    if openapi_url and redoc_url:
        from fasterapi.openapi.docs import get_redoc_html
        async def redoc_html(request):
            root_path = request.scope.get('root_path', '').rstrip('/')
            full_openapi_url = root_path + openapi_url
            return get_redoc_html(openapi_url=full_openapi_url, title=title + ' - ReDoc')
        routes.append(Route(redoc_url, redoc_html, include_in_schema=False))

    return routes
