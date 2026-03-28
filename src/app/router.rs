#![allow(clippy::too_many_arguments)]

use std::ffi::CString;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyModule, PyTuple};
use pyo3_async_runtimes::tokio::{future_into_py, into_future};

// ---------------------------------------------------------------------------
// Embedded Python helper for route creation and ASGI dispatch.
//
// Creates `fastapi.routing.APIRoute` objects (which carry pre-computed DI
// dependants, response fields, unique IDs, etc.) and dispatches incoming
// ASGI requests by iterating over the stored route list.
// ---------------------------------------------------------------------------
const ROUTING_HELPER: &str = r#"
import sys

# ---------------------------------------------------------------------------
# Resolve our Rust-backed core module first, fall back to vendored fastapi.
# ---------------------------------------------------------------------------
_core = None
for _mod_name in ('fasterapi._core', '_fasterapi'):
    if _mod_name in sys.modules:
        _core = sys.modules[_mod_name]
        break

try:
    from fasterapi.routing import APIRoute, APIWebSocketRoute
    from fasterapi.responses import JSONResponse
    from fasterapi.utils import generate_unique_id as _default_generate_unique_id
    from fasterapi.utils import get_value_or_default
except ImportError:
    try:
        from fasterapi.routing import APIRoute, APIWebSocketRoute
        from fasterapi.responses import JSONResponse
        from fasterapi.utils import generate_unique_id as _default_generate_unique_id
        from fasterapi.utils import get_value_or_default
    except ImportError:
        APIRoute = None
        APIWebSocketRoute = None
        JSONResponse = None
        _default_generate_unique_id = None
        def get_value_or_default(first_item, *extra_items):
            for item in (first_item,) + extra_items:
                if not hasattr(item, 'value'):
                    return item
            return first_item


def _first_real_value(*items):
    """Return the first item that is not None and not a DefaultPlaceholder."""
    from fasterapi.datastructures import DefaultPlaceholder
    for item in items:
        if item is not None and not isinstance(item, DefaultPlaceholder):
            return item
    return items[-1] if items else None


def default_response_class():
    """Return the default response class (JSONResponse)."""
    return JSONResponse


def default_generate_unique_id_function():
    """Return the default generate_unique_id callable."""
    return _default_generate_unique_id


def _first_non_default_strict(*items):
    """Return the first strict_content_type that was explicitly set.
    
    Skips DefaultPlaceholder values (meaning 'inherited, not explicit').
    Raw True/False are considered explicit.
    """
    from fasterapi.datastructures import DefaultPlaceholder
    for item in items:
        if isinstance(item, DefaultPlaceholder):
            continue
        if item is not None:
            return item
    # All defaults — return None so caller omits it (route gets own default).
    return None


def merge_and_create_route(router, path, endpoint, route_class_override=None, **kwargs):
    """
    Merge router defaults with incoming args, then create the route.
    Ports the merge logic from fastapi.routing.APIRouter.add_api_route.
    """
    route_class = route_class_override or router.route_class or APIRoute

    # 1. Prefix path
    merged_path = router.prefix + path

    # 2. Merge tags (list)
    current_tags = list(router.tags or [])
    extra_tags = kwargs.pop('tags', None)
    if extra_tags:
        current_tags.extend(extra_tags)
    kwargs['tags'] = current_tags

    # 3. Merge dependencies (list)
    current_deps = list(router.dependencies or [])
    extra_deps = kwargs.pop('dependencies', None)
    if extra_deps:
        current_deps.extend(extra_deps)
    kwargs['dependencies'] = current_deps

    # 4. Merge callbacks (list)
    current_callbacks = list(router.callbacks or [])
    extra_callbacks = kwargs.pop('callbacks', None)
    if extra_callbacks:
        current_callbacks.extend(extra_callbacks)
    kwargs['callbacks'] = current_callbacks

    # 5. Merge responses (dict)
    responses = kwargs.pop('responses', None) or {}
    router_responses = dict(router.responses or {})
    combined_responses = {**router_responses, **responses}
    kwargs['responses'] = combined_responses

    # 6. response_class: None means 'use default from router'
    response_class = kwargs.pop('response_class', None)
    if response_class is not None and not hasattr(response_class, 'value'):
        kwargs['response_class'] = response_class
    else:
        kwargs['response_class'] = get_value_or_default(
            router.default_response_class
        )

    # 7. generate_unique_id_function: None means 'use default from router'
    gen_uid = kwargs.pop('generate_unique_id_function', None)
    if gen_uid is not None and not hasattr(gen_uid, 'value'):
        kwargs['generate_unique_id_function'] = gen_uid
    else:
        kwargs['generate_unique_id_function'] = get_value_or_default(
            router.generate_unique_id_function
        )

    # 8. deprecated
    deprecated = kwargs.get('deprecated', None)
    kwargs['deprecated'] = deprecated or router.deprecated

    # 9. include_in_schema (AND)
    kwargs['include_in_schema'] = kwargs.get('include_in_schema', True) and router.include_in_schema

    # 10. strict_content_type: None means 'use default from router'
    strict = kwargs.pop('strict_content_type', None)
    if strict is not None and not hasattr(strict, 'value'):
        kwargs['strict_content_type'] = strict
    elif hasattr(getattr(router, 'strict_content_type', None), '__class__'):
        router_strict = getattr(router, 'strict_content_type', None)
        if router_strict is not None:
            kwargs['strict_content_type'] = router_strict

    # 11. dependency_overrides_provider
    kwargs['dependency_overrides_provider'] = router.dependency_overrides_provider

    route = route_class(merged_path, endpoint=endpoint, **kwargs)
    return route


def include_router_impl(self_router, router, *, prefix='', tags=None, dependencies=None,
                        default_response_class=None, responses=None, callbacks=None,
                        deprecated=None, include_in_schema=True, generate_unique_id_function=None):
    """
    Port of fastapi.routing.APIRouter.include_router.
    Reconstructs routes via self.add_api_route instead of copy.copy.
    """
    from starlette import routing
    from fasterapi.datastructures import Default
    from fasterapi.exceptions import FastAPIError

    if prefix:
        assert prefix.startswith('/'), "A path prefix must start with '/'"
        assert not prefix.endswith('/'), (
            "A path prefix must not end with '/', as the routes will start with '/'"
        )
    else:
        for r in router.routes:
            r_path = getattr(r, 'path', None)
            name = getattr(r, 'name', 'unknown')
            if r_path is not None and not r_path:
                raise FastAPIError(
                    f"Prefix and path cannot be both empty (path operation: {name})"
                )

    if responses is None:
        responses = {}

    for route in router.routes:
        if isinstance(route, APIRoute):
            combined_responses = {**responses, **route.responses}
            use_response_class = _first_real_value(
                route.response_class,
                router.default_response_class,
                default_response_class,
                self_router.default_response_class,
            )
            current_tags = []
            if tags:
                current_tags.extend(tags)
            if route.tags:
                current_tags.extend(route.tags)
            current_dependencies = []
            if dependencies:
                current_dependencies.extend(dependencies)
            if route.dependencies:
                current_dependencies.extend(route.dependencies)
            current_callbacks = []
            if callbacks:
                current_callbacks.extend(callbacks)
            if route.callbacks:
                current_callbacks.extend(route.callbacks)
            current_generate_unique_id = _first_real_value(
                route.generate_unique_id_function,
                router.generate_unique_id_function,
                generate_unique_id_function,
                self_router.generate_unique_id_function,
            )
            self_router.add_api_route(
                prefix + route.path,
                route.endpoint,
                **({'response_model': route.response_model} if route.response_model is not None else {}),
                status_code=route.status_code,
                tags=current_tags,
                dependencies=current_dependencies,
                summary=route.summary,
                description=route.description,
                response_description=route.response_description,
                responses=combined_responses,
                deprecated=route.deprecated or deprecated or self_router.deprecated,
                methods=list(route.methods) if route.methods else None,
                operation_id=route.operation_id,
                response_model_include=route.response_model_include,
                response_model_exclude=route.response_model_exclude,
                response_model_by_alias=route.response_model_by_alias,
                response_model_exclude_unset=route.response_model_exclude_unset,
                response_model_exclude_defaults=route.response_model_exclude_defaults,
                response_model_exclude_none=route.response_model_exclude_none,
                include_in_schema=route.include_in_schema
                    and self_router.include_in_schema
                    and include_in_schema,
                response_class=use_response_class,
                name=route.name,
                route_class_override=type(route),
                callbacks=current_callbacks,
                openapi_extra=route.openapi_extra,
                generate_unique_id_function=current_generate_unique_id,
                strict_content_type=_first_non_default_strict(
                    route.strict_content_type,
                    router.strict_content_type if getattr(router, 'strict_content_type_is_set', False) else Default(router.strict_content_type),
                    self_router.strict_content_type if getattr(self_router, 'strict_content_type_is_set', False) else Default(getattr(self_router, 'strict_content_type', True)),
                ),
            )
        elif isinstance(route, APIWebSocketRoute):
            current_dependencies = []
            if dependencies:
                current_dependencies.extend(dependencies)
            if route.dependencies:
                current_dependencies.extend(route.dependencies)
            self_router.add_api_websocket_route(
                prefix + route.path,
                route.endpoint,
                dependencies=current_dependencies,
                name=route.name,
            )
        elif isinstance(route, routing.Route):
            methods = list(route.methods or [])
            self_router.add_route(
                prefix + route.path,
                route.endpoint,
                methods=methods,
                include_in_schema=route.include_in_schema,
                name=route.name,
            )
        elif isinstance(route, routing.WebSocketRoute):
            self_router.add_websocket_route(
                prefix + route.path, route.endpoint, name=route.name
            )

    for handler in router.on_startup:
        self_router.add_event_handler('startup', handler)
    for handler in router.on_shutdown:
        self_router.add_event_handler('shutdown', handler)
    # Merge lifespan context managers from child router.
    child_lifespan = getattr(router, 'lifespan', None)
    if child_lifespan is not None:
        self_router.append_child_lifespan(child_lifespan)
    # Also merge any child lifespans from nested include_router calls.
    for nested_ls in getattr(router, 'child_lifespans', []):
        self_router.append_child_lifespan(nested_ls)


def create_api_route(path, endpoint, **kwargs):
    """Create a fastapi.routing.APIRoute with the given parameters."""
    return APIRoute(path, endpoint=endpoint, **kwargs)


def create_decorator(router_ref, path, methods, kwargs):
    """
    Return a decorator that, when applied to a function, calls
    ``router_ref.add_api_route`` with the resolved parameters.

    This mirrors ``fastapi.routing.APIRouter.get / .post / ...`` which
    return a decorator that registers the decorated function.
    """
    def decorator(func):
        merged = dict(kwargs)
        merged["methods"] = methods
        router_ref.add_api_route(path, func, **merged)
        return func
    return decorator


def create_api_route_decorator(router_ref, path, kwargs):
    """
    Return a decorator for ``api_route`` --- like ``create_decorator`` but
    without forcing methods (they may be in kwargs already).
    """
    def decorator(func):
        router_ref.add_api_route(path, func, **kwargs)
        return func
    return decorator
"#;

fn load_routing_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(ROUTING_HELPER).expect("routing helper must not contain NUL bytes");
    let filename =
        CString::new("fasterapi_routing_helper.py").expect("static filename must be valid");
    let name = CString::new("fasterapi_routing_helper").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

// ---------------------------------------------------------------------------
// Public helpers (used by application.rs and elsewhere)
// ---------------------------------------------------------------------------

pub(crate) fn default_response_class(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let helper = load_routing_helper(py)?;
    Ok(helper.getattr("default_response_class")?.call0()?.unbind())
}

pub(crate) fn default_generate_unique_id_function(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let helper = load_routing_helper(py)?;
    Ok(helper
        .getattr("default_generate_unique_id_function")?
        .call0()?
        .unbind())
}

pub(crate) fn maybe_awaitable(
    py: Python<'_>,
    result: Bound<'_, PyAny>,
) -> PyResult<Option<Py<PyAny>>> {
    let inspect = py.import("inspect")?;
    let is_awaitable: bool = inspect.call_method1("isawaitable", (&result,))?.extract()?;
    if is_awaitable {
        Ok(Some(result.unbind()))
    } else {
        Ok(None)
    }
}

pub(crate) async fn await_python(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future = Python::attach(|py| into_future(awaitable.bind(py).clone()))?;
    future.await
}

// ---------------------------------------------------------------------------
// Utility helpers
// ---------------------------------------------------------------------------

fn py_list_to_vec(py: Python<'_>, value: Option<&Py<PyAny>>) -> PyResult<Vec<Py<PyAny>>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .bind(py)
        .cast::<PyList>()?
        .iter()
        .map(|item| Ok(item.unbind()))
        .collect()
}

fn maybe_dict(py: Python<'_>, value: Option<Py<PyAny>>) -> Py<PyAny> {
    value.unwrap_or_else(|| PyDict::new(py).into_any().unbind())
}

fn maybe_list(py: Python<'_>, value: Option<Py<PyAny>>) -> Py<PyAny> {
    value.unwrap_or_else(|| PyList::empty(py).into_any().unbind())
}

fn add_optional<'py, T>(kwargs: &Bound<'py, PyDict>, name: &str, value: Option<T>) -> PyResult<()>
where
    T: IntoPyObject<'py>,
{
    if let Some(value) = value {
        kwargs.set_item(name, value)?;
    }
    Ok(())
}

fn add_optional_py(
    kwargs: &Bound<'_, PyDict>,
    name: &str,
    value: Option<&Py<PyAny>>,
) -> PyResult<()> {
    if let Some(value) = value {
        kwargs.set_item(name, value.bind(kwargs.py()))?;
    }
    Ok(())
}

/// Build the kwargs dict that `fastapi.routing.APIRoute.__init__` expects.
fn build_api_route_kwargs<'py>(
    py: Python<'py>,
    response_model: Option<&Py<PyAny>>,
    status_code: Option<u16>,
    tags: Option<&Py<PyAny>>,
    dependencies: Option<&Py<PyAny>>,
    summary: Option<String>,
    description: Option<String>,
    response_description: String,
    responses: Option<&Py<PyAny>>,
    deprecated: Option<bool>,
    methods: Option<Vec<String>>,
    operation_id: Option<String>,
    response_model_include: Option<&Py<PyAny>>,
    response_model_exclude: Option<&Py<PyAny>>,
    response_model_by_alias: bool,
    response_model_exclude_unset: bool,
    response_model_exclude_defaults: bool,
    response_model_exclude_none: bool,
    include_in_schema: bool,
    response_class: Option<&Py<PyAny>>,
    name: Option<String>,
    callbacks: Option<&Py<PyAny>>,
    openapi_extra: Option<&Py<PyAny>>,
    generate_unique_id_function: Option<&Py<PyAny>>,
    strict_content_type: Option<bool>,
) -> PyResult<Bound<'py, PyDict>> {
    let kwargs = PyDict::new(py);
    // For response_model, distinguish 'not provided' from 'explicitly None'.
    // 'Not provided' → omit from kwargs so APIRoute.__init__ gets Default(None).
    // 'Explicitly None' → pass None so annotation check is skipped.
    // PyO3 can't tell these apart with Option<Py<PyAny>>. We rely on
    // the Python caller always providing response_model when explicitly set.
    add_optional_py(&kwargs, "response_model", response_model)?;
    add_optional(&kwargs, "status_code", status_code)?;
    add_optional_py(&kwargs, "tags", tags)?;
    add_optional_py(&kwargs, "dependencies", dependencies)?;
    add_optional(&kwargs, "summary", summary)?;
    add_optional(&kwargs, "description", description)?;
    kwargs.set_item("response_description", response_description)?;
    add_optional_py(&kwargs, "responses", responses)?;
    add_optional(&kwargs, "deprecated", deprecated)?;
    add_optional(&kwargs, "methods", methods)?;
    add_optional(&kwargs, "operation_id", operation_id)?;
    add_optional_py(&kwargs, "response_model_include", response_model_include)?;
    add_optional_py(&kwargs, "response_model_exclude", response_model_exclude)?;
    kwargs.set_item("response_model_by_alias", response_model_by_alias)?;
    kwargs.set_item("response_model_exclude_unset", response_model_exclude_unset)?;
    kwargs.set_item(
        "response_model_exclude_defaults",
        response_model_exclude_defaults,
    )?;
    kwargs.set_item("response_model_exclude_none", response_model_exclude_none)?;
    kwargs.set_item("include_in_schema", include_in_schema)?;
    add_optional_py(&kwargs, "response_class", response_class)?;
    add_optional(&kwargs, "name", name)?;
    add_optional_py(&kwargs, "callbacks", callbacks)?;
    add_optional_py(&kwargs, "openapi_extra", openapi_extra)?;
    add_optional_py(
        &kwargs,
        "generate_unique_id_function",
        generate_unique_id_function,
    )?;
    add_optional(&kwargs, "strict_content_type", strict_content_type)?;
    Ok(kwargs)
}

// ---------------------------------------------------------------------------
// APIRouter
// ---------------------------------------------------------------------------

#[allow(clippy::struct_excessive_bools)]
#[pyclass(subclass)]
pub struct APIRouter {
    /// Native route storage: each element is a `fastapi.routing.APIRoute`.
    #[pyo3(get)]
    pub routes: Py<PyAny>,
    #[pyo3(get)]
    pub prefix: String,
    #[pyo3(get)]
    pub tags: Py<PyAny>,
    #[pyo3(get)]
    pub dependencies: Py<PyAny>,
    #[pyo3(get)]
    pub default_response_class: Py<PyAny>,
    #[pyo3(get)]
    pub responses: Py<PyAny>,
    #[pyo3(get)]
    pub callbacks: Py<PyAny>,
    #[pyo3(get)]
    pub on_startup: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub on_shutdown: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub lifespan: Option<Py<PyAny>>,
    #[pyo3(get)]
    /// Child lifespans merged from include_router.
    pub child_lifespans: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub deprecated: Option<bool>,
    #[pyo3(get)]
    pub include_in_schema: bool,
    #[pyo3(get)]
    pub generate_unique_id_function: Py<PyAny>,
    #[pyo3(get)]
    pub strict_content_type: bool,
    #[pyo3(get)]
    pub strict_content_type_is_set: bool,
    #[pyo3(get)]
    pub redirect_slashes: bool,
    #[pyo3(get)]
    pub dependency_overrides_provider: Option<Py<PyAny>>,
    #[pyo3(get, set)]
    pub route_class: Option<Py<PyAny>>,
}

impl APIRouter {
    pub(crate) fn create(
        py: Python<'_>,
        prefix: String,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        default_response_class: Option<Py<PyAny>>,
        responses: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        routes: Option<&Py<PyAny>>,
        on_startup: Option<Py<PyAny>>,
        on_shutdown: Option<Py<PyAny>>,
        lifespan: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        include_in_schema: bool,
        generate_unique_id_function: Option<Py<PyAny>>,
        strict_content_type: Option<bool>,
        redirect_slashes: bool,
        dependency_overrides_provider: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let route_list = PyList::empty(py);
        // Seed with any initial routes.
        if let Some(initial_routes) = routes {
            let bound = initial_routes.bind(py);
            if let Ok(py_list) = bound.cast::<PyList>() {
                for item in py_list.iter() {
                    route_list.append(item)?;
                }
            }
        }
        // Wrap defaults in DefaultPlaceholder so _first_real_value can distinguish
        // 'explicitly set' from 'inherited default' during include_router.
        let ds = py.import("fasterapi.datastructures")?;
        let resolved_drc = if let Some(drc) = default_response_class {
            drc
        } else {
            ds.getattr("Default")?
                .call1((default_response_class_value(py)?,))?
                .unbind()
        };
        let resolved_uid = if let Some(f) = generate_unique_id_function {
            f
        } else {
            ds.getattr("Default")?
                .call1((default_generate_unique_id_function(py)?,))?
                .unbind()
        };
        Ok(Self {
            routes: route_list.into_any().unbind(),
            prefix,
            tags: maybe_list(py, tags),
            dependencies: maybe_list(py, dependencies),
            default_response_class: resolved_drc,
            responses: maybe_dict(py, responses),
            callbacks: maybe_list(py, callbacks),
            on_startup: py_list_to_vec(py, on_startup.as_ref())?,
            on_shutdown: py_list_to_vec(py, on_shutdown.as_ref())?,
            lifespan,
            child_lifespans: Vec::new(),
            deprecated,
            include_in_schema,
            generate_unique_id_function: resolved_uid,
            strict_content_type_is_set: strict_content_type.is_some(),
            strict_content_type: strict_content_type.unwrap_or(true),
            redirect_slashes,
            dependency_overrides_provider,
            route_class: None,
        })
    }
}

/// Workaround: `default_response_class` (the field initializer) shares a name
/// with the pub(crate) fn; use a separate name internally to avoid recursion.
fn default_response_class_value(py: Python<'_>) -> PyResult<Py<PyAny>> {
    default_response_class(py)
}

#[pymethods]
impl APIRouter {
    #[allow(clippy::similar_names)]
    #[new]
    #[pyo3(signature = (
        *,
        prefix=String::new(),
        tags=None,
        dependencies=None,
        default_response_class=None,
        responses=None,
        callbacks=None,
        routes=None,
        redirect_slashes=true,
        default=None,
        dependency_overrides_provider=None,
        route_class=None,
        on_startup=None,
        on_shutdown=None,
        lifespan=None,
        deprecated=None,
        include_in_schema=true,
        generate_unique_id_function=None,
        strict_content_type=None,
    ))]
    fn new(
        py: Python<'_>,
        prefix: String,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        default_response_class: Option<Py<PyAny>>,
        responses: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        routes: Option<Py<PyAny>>,
        redirect_slashes: bool,
        default: Option<Py<PyAny>>,
        dependency_overrides_provider: Option<Py<PyAny>>,
        route_class: Option<Py<PyAny>>,
        on_startup: Option<Py<PyAny>>,
        on_shutdown: Option<Py<PyAny>>,
        lifespan: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        include_in_schema: bool,
        generate_unique_id_function: Option<Py<PyAny>>,
        strict_content_type: Option<bool>,
    ) -> PyResult<Self> {
        // `default` is accepted for API compatibility but not stored.
        let _ = default;
        let mut router = Self::create(
            py,
            prefix,
            tags,
            dependencies,
            default_response_class,
            responses,
            callbacks,
            routes.as_ref(),
            on_startup,
            on_shutdown,
            lifespan,
            deprecated,
            include_in_schema,
            generate_unique_id_function,
            strict_content_type,
            redirect_slashes,
            dependency_overrides_provider,
        )?;
        router.route_class = route_class;
        Ok(router)
    }

    // -----------------------------------------------------------------
    // Route registration
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, endpoint, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, methods=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, route_class_override=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None, strict_content_type=None))]
    fn add_api_route(
        &mut self,
        py: Python<'_>,
        path: String,
        endpoint: Py<PyAny>,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        methods: Option<Vec<String>>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        route_class_override: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
        strict_content_type: Option<bool>,
    ) -> PyResult<()> {
        let kwargs = build_api_route_kwargs(
            py,
            response_model.as_ref(),
            status_code,
            tags.as_ref(),
            dependencies.as_ref(),
            summary,
            description,
            response_description,
            responses.as_ref(),
            deprecated,
            methods,
            operation_id,
            response_model_include.as_ref(),
            response_model_exclude.as_ref(),
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class.as_ref(),
            name,
            callbacks.as_ref(),
            openapi_extra.as_ref(),
            generate_unique_id_function.as_ref(),
            strict_content_type,
        )?;
        add_optional_py(
            &kwargs,
            "route_class_override",
            route_class_override.as_ref(),
        )?;

        let helper = load_routing_helper(py)?;
        let self_py = pyo3::types::PyNone::get(py);
        // Build a minimal namespace so the helper can read self.prefix etc.
        let self_proxy = PyDict::new(py);
        self_proxy.set_item("prefix", &self.prefix)?;
        self_proxy.set_item("tags", self.tags.bind(py))?;
        self_proxy.set_item("dependencies", self.dependencies.bind(py))?;
        self_proxy.set_item("callbacks", self.callbacks.bind(py))?;
        self_proxy.set_item("responses", self.responses.bind(py))?;
        self_proxy.set_item(
            "default_response_class",
            self.default_response_class.bind(py),
        )?;
        self_proxy.set_item(
            "generate_unique_id_function",
            self.generate_unique_id_function.bind(py),
        )?;
        self_proxy.set_item("deprecated", self.deprecated)?;
        self_proxy.set_item("include_in_schema", self.include_in_schema)?;
        // Use strict_content_type_is_set to distinguish explicit from default.
        // Wrap default in DefaultPlaceholder so _first_non_default_strict skips it.
        if self.strict_content_type_is_set {
            // Explicitly set by user — pass raw bool.
            self_proxy.set_item("strict_content_type", self.strict_content_type)?;
        } else {
            // Default value — wrap in DefaultPlaceholder for inheritance.
            let ds = py.import("fasterapi.datastructures")?;
            self_proxy.set_item(
                "strict_content_type",
                ds.getattr("Default")?.call1((self.strict_content_type,))?,
            )?;
        }
        add_optional_py(
            &self_proxy,
            "dependency_overrides_provider",
            self.dependency_overrides_provider.as_ref(),
        )?;
        if self.dependency_overrides_provider.is_none() {
            self_proxy.set_item("dependency_overrides_provider", self_py)?;
        }
        match &self.route_class {
            Some(rc) => self_proxy.set_item("route_class", rc.bind(py))?,
            None => self_proxy.set_item("route_class", py.None())?,
        }

        // Use SimpleNamespace so attribute access works in the helper.
        let types_mod = py.import("types")?;
        let ns = types_mod
            .getattr("SimpleNamespace")?
            .call((), Some(&self_proxy))?;

        let route = helper
            .getattr("merge_and_create_route")?
            .call((ns, path, endpoint.bind(py)), Some(&kwargs))?;
        self.routes.bind(py).cast::<PyList>()?.append(route)?;
        Ok(())
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, methods=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn api_route(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        methods: Option<Vec<String>>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = build_api_route_kwargs(
            py,
            response_model.as_ref(),
            status_code,
            tags.as_ref(),
            dependencies.as_ref(),
            summary,
            description,
            response_description,
            responses.as_ref(),
            deprecated,
            methods,
            operation_id,
            response_model_include.as_ref(),
            response_model_exclude.as_ref(),
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class.as_ref(),
            name,
            callbacks.as_ref(),
            openapi_extra.as_ref(),
            generate_unique_id_function.as_ref(),
            None,
        )?;

        let helper = load_routing_helper(py)?;
        Ok(helper
            .getattr("create_api_route_decorator")?
            .call1((slf.as_any(), path, &kwargs))?
            .unbind())
    }

    // -----------------------------------------------------------------
    // HTTP method decorators
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn get(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "GET",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn post(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "POST",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn put(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "PUT",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn delete(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "DELETE",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn patch(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "PATCH",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn options(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "OPTIONS",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn head(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "HEAD",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn trace(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        response_model: Option<Py<PyAny>>,
        status_code: Option<u16>,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        summary: Option<String>,
        description: Option<String>,
        response_description: String,
        responses: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        operation_id: Option<String>,
        response_model_include: Option<Py<PyAny>>,
        response_model_exclude: Option<Py<PyAny>>,
        response_model_by_alias: bool,
        response_model_exclude_unset: bool,
        response_model_exclude_defaults: bool,
        response_model_exclude_none: bool,
        include_in_schema: bool,
        response_class: Option<Py<PyAny>>,
        name: Option<String>,
        callbacks: Option<Py<PyAny>>,
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        http_method_decorator(
            slf,
            py,
            path,
            "TRACE",
            response_model,
            status_code,
            tags,
            dependencies,
            summary,
            description,
            response_description,
            responses,
            deprecated,
            operation_id,
            response_model_include,
            response_model_exclude,
            response_model_by_alias,
            response_model_exclude_unset,
            response_model_exclude_defaults,
            response_model_exclude_none,
            include_in_schema,
            response_class,
            name,
            callbacks,
            openapi_extra,
            generate_unique_id_function,
        )
    }

    // -----------------------------------------------------------------
    // Low-level route / websocket passthroughs
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, endpoint, *, methods=None, name=None, include_in_schema=true))]
    fn add_route(
        &mut self,
        py: Python<'_>,
        path: String,
        endpoint: Py<PyAny>,
        methods: Option<Vec<String>>,
        name: Option<String>,
        include_in_schema: bool,
    ) -> PyResult<()> {
        // add_route with just methods/name/include_in_schema — lightweight.
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "methods", methods)?;
        add_optional(&kwargs, "name", name)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        let helper = load_routing_helper(py)?;
        let route = helper
            .getattr("create_api_route")?
            .call((path, endpoint.bind(py)), Some(&kwargs))?;
        self.routes.bind(py).cast::<PyList>()?.append(route)?;
        Ok(())
    }

    #[pyo3(signature = (path, methods=None, name=None, include_in_schema=true))]
    fn route(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        methods: Option<Vec<String>>,
        name: Option<String>,
        include_in_schema: bool,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "methods", methods)?;
        add_optional(&kwargs, "name", name)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        let helper = load_routing_helper(py)?;
        Ok(helper
            .getattr("create_api_route_decorator")?
            .call1((slf.as_any(), path, &kwargs))?
            .unbind())
    }

    #[pyo3(signature = (path, endpoint, *, name=None, dependencies=None))]
    fn add_api_websocket_route(
        &mut self,
        py: Python<'_>,
        path: String,
        endpoint: Py<PyAny>,
        name: Option<String>,
        dependencies: Option<Py<PyAny>>,
    ) -> PyResult<()> {
        // Prepend prefix and merge dependencies, matching vendored behavior.
        let full_path = format!("{}{path}", self.prefix);

        // Merge self.dependencies + incoming dependencies.
        let merged_deps = PyList::empty(py);
        let self_deps = self.dependencies.bind(py);
        if let Ok(dep_list) = self_deps.try_iter() {
            for dep in dep_list {
                merged_deps.append(dep?)?;
            }
        }
        if let Some(ref extra_deps) = dependencies {
            if let Ok(dep_list) = extra_deps.bind(py).try_iter() {
                for dep in dep_list {
                    merged_deps.append(dep?)?;
                }
            }
        }

        let routing = py
            .import("fasterapi.routing")
            .or_else(|_| py.import("fastapi.routing"))?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("path", &full_path)?;
        kwargs.set_item("endpoint", endpoint.bind(py))?;
        add_optional(&kwargs, "name", name)?;
        kwargs.set_item("dependencies", &merged_deps)?;
        add_optional_py(
            &kwargs,
            "dependency_overrides_provider",
            self.dependency_overrides_provider.as_ref(),
        )?;
        let route = routing
            .getattr("APIWebSocketRoute")?
            .call((), Some(&kwargs))?;
        self.routes.bind(py).cast::<PyList>()?.append(route)?;
        Ok(())
    }

    #[pyo3(signature = (path, *, name=None, dependencies=None))]
    fn websocket(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        name: Option<String>,
        dependencies: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        // Return a decorator that calls add_api_websocket_route.
        let router_ref = slf.as_any().clone().unbind();
        let ws_name = name.clone();
        let ws_deps = dependencies.as_ref().map(|d| d.clone_ref(py));
        let ws_path = path.clone();
        let decorator = pyo3::types::PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, pyo3::types::PyTuple>,
                  _kwargs: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let func = args.get_item(0)?;
                let add_kwargs = PyDict::new(py);
                add_optional(&add_kwargs, "name", ws_name.clone())?;
                if let Some(ref deps) = ws_deps {
                    add_kwargs.set_item("dependencies", deps.bind(py))?;
                }
                router_ref.bind(py).call_method(
                    "add_api_websocket_route",
                    (&ws_path, &func),
                    Some(&add_kwargs),
                )?;
                Ok(func.unbind())
            },
        )?;
        Ok(decorator.into_any().unbind())
    }

    #[pyo3(signature = (path, name=None))]
    fn websocket_route(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        path: String,
        name: Option<String>,
    ) -> PyResult<Py<PyAny>> {
        // Alias for websocket() without dependencies.
        Self::websocket(slf, py, path, name, None)
    }

    // -----------------------------------------------------------------
    // include_router
    // -----------------------------------------------------------------

    #[pyo3(signature = (router, *, prefix=String::new(), tags=None, dependencies=None, default_response_class=None, responses=None, callbacks=None, deprecated=None, include_in_schema=true, generate_unique_id_function=None))]
    fn include_router(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        router: &Bound<'_, APIRouter>,
        prefix: String,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        default_response_class: Option<Py<PyAny>>,
        responses: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        include_in_schema: bool,
        generate_unique_id_function: Option<Py<PyAny>>,
    ) -> PyResult<()> {
        // Prevent including a router into itself.
        if slf.as_any().is(router.as_any()) {
            return Err(pyo3::exceptions::PyAssertionError::new_err(
                "Cannot include the same APIRouter instance into itself. \
                 Did you mean to include a different router?",
            ));
        }
        let helper = load_routing_helper(py)?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("prefix", &prefix)?;
        add_optional_py(&kwargs, "tags", tags.as_ref())?;
        add_optional_py(&kwargs, "dependencies", dependencies.as_ref())?;
        add_optional_py(
            &kwargs,
            "default_response_class",
            default_response_class.as_ref(),
        )?;
        add_optional_py(&kwargs, "responses", responses.as_ref())?;
        add_optional_py(&kwargs, "callbacks", callbacks.as_ref())?;
        add_optional(&kwargs, "deprecated", deprecated)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        add_optional_py(
            &kwargs,
            "generate_unique_id_function",
            generate_unique_id_function.as_ref(),
        )?;
        helper
            .getattr("include_router_impl")?
            .call((slf.as_any(), router.as_any()), Some(&kwargs))?;
        Ok(())
    }

    // -----------------------------------------------------------------
    // Event handlers and mounting
    // -----------------------------------------------------------------

    fn on_event(slf: &Bound<'_, Self>, py: Python<'_>, event_type: String) -> PyResult<Py<PyAny>> {
        // Emit deprecation warning matching vendored FastAPI behavior.
        let warnings = py.import("warnings")?;
        warnings.call_method1(
            "warn",
            (
                "on_event is deprecated, use lifespan event handlers instead.",
                py.import("builtins")?.getattr("DeprecationWarning")?,
                2_i32, // stacklevel
            ),
        )?;
        // Validate event type.
        match event_type.as_str() {
            "startup" | "shutdown" => {}
            _ => {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "Invalid event type: {event_type}"
                )));
            }
        }
        // Capture a reference to the router object so the closure can call
        // add_event_handler when the decorated function is applied.
        let router_ref = slf.as_any().clone().unbind();
        let event = event_type;
        let decorator = pyo3::types::PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, pyo3::types::PyTuple>,
                  _kwargs: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let func = args.get_item(0)?;
                router_ref
                    .bind(py)
                    .call_method1("add_event_handler", (&event, &func))?;
                Ok(func.unbind())
            },
        )?;
        Ok(decorator.into_any().unbind())
    }

    #[pyo3(signature = (event_type, func))]
    fn add_event_handler(
        &mut self,
        _py: Python<'_>,
        event_type: String,
        func: Py<PyAny>,
    ) -> PyResult<()> {
        match event_type.as_str() {
            "startup" => self.on_startup.push(func),
            "shutdown" => self.on_shutdown.push(func),
            _ => {
                return Err(pyo3::exceptions::PyValueError::new_err(format!(
                    "Invalid event type: {event_type}"
                )));
            }
        }
        Ok(())
    }

    fn append_child_lifespan(&mut self, lifespan: Py<PyAny>) {
        self.child_lifespans.push(lifespan);
    }

    #[pyo3(signature = (path, endpoint, *, name=None))]
    fn add_websocket_route(
        &mut self,
        py: Python<'_>,
        path: String,
        endpoint: Py<PyAny>,
        name: Option<String>,
    ) -> PyResult<()> {
        // Plain starlette websocket route (no DI, no dependencies).
        let routing = py.import("starlette.routing")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("path", &path)?;
        kwargs.set_item("endpoint", endpoint.bind(py))?;
        add_optional(&kwargs, "name", name)?;
        let route = routing.getattr("WebSocketRoute")?.call((), Some(&kwargs))?;
        self.routes.bind(py).cast::<PyList>()?.append(route)?;
        Ok(())
    }

    #[pyo3(signature = (path, app=None, name=None))]
    fn mount(
        &mut self,
        py: Python<'_>,
        path: String,
        app: Option<Py<PyAny>>,
        name: Option<String>,
    ) -> PyResult<()> {
        // Create a Mount route from starlette.
        let routing = py.import("starlette.routing")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("path", &path)?;
        add_optional_py(&kwargs, "app", app.as_ref())?;
        add_optional(&kwargs, "name", name)?;
        let mount = routing.getattr("Mount")?.call((), Some(&kwargs))?;
        self.routes.bind(py).cast::<PyList>()?.append(mount)?;
        Ok(())
    }

    #[pyo3(signature = (name, **path_params))]
    fn url_path_for(
        &self,
        py: Python<'_>,
        name: String,
        path_params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        // Iterate routes looking for one with the matching name.
        let routes = self.routes.bind(py).cast::<PyList>()?;
        for route in routes.iter() {
            let route_name: Option<String> =
                route.getattr("name").ok().and_then(|n| n.extract().ok());
            if route_name.as_deref() == Some(name.as_str()) {
                // Delegate to the route's own url_path_for if it has one.
                if let Ok(method) = route.getattr("url_path_for") {
                    let result = match path_params {
                        Some(params) => method.call((&name,), Some(params))?,
                        None => method.call1((&name,))?,
                    };
                    return Ok(result.unbind());
                }
            }
        }
        Err(pyo3::exceptions::PyKeyError::new_err(format!(
            "No route with name '{name}'"
        )))
    }

    // -----------------------------------------------------------------
    // ASGI __call__: iterate routes, find matching handler, dispatch.
    // -----------------------------------------------------------------

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let routes = self.routes.clone_ref(py);
        let redirect_slashes = self.redirect_slashes;
        let scope_obj = scope.clone_ref(py);
        let receive_obj = receive.clone_ref(py);
        let send_obj = send.clone_ref(py);
        future_into_py(py, async move {
            // Check scope type for lifespan handling.
            let scope_type: String = Python::attach(|py| {
                let scope_dict = scope_obj.bind(py).cast::<PyDict>()?;
                scope_dict
                    .get_item("type")?
                    .map(|v| v.extract())
                    .transpose()?
                    .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("scope missing 'type'"))
            })?;

            // Handle lifespan protocol: startup → complete → shutdown → complete.
            if scope_type == "lifespan" {
                // receive startup event
                let startup_fut = Python::attach(|py| into_future(receive_obj.bind(py).call0()?))?;
                let _ = startup_fut.await?;
                // send startup.complete
                let complete_fut = Python::attach(|py| {
                    let msg = PyDict::new(py);
                    msg.set_item("type", "lifespan.startup.complete")?;
                    into_future(send_obj.bind(py).call1((msg,))?)
                })?;
                let _ = complete_fut.await?;
                // receive shutdown event
                let shutdown_fut = Python::attach(|py| into_future(receive_obj.bind(py).call0()?))?;
                let _ = shutdown_fut.await?;
                // send shutdown.complete
                let done_fut = Python::attach(|py| {
                    let msg = PyDict::new(py);
                    msg.set_item("type", "lifespan.shutdown.complete")?;
                    into_future(send_obj.bind(py).call1((msg,))?)
                })?;
                let _ = done_fut.await?;
                return Python::attach(|py| Ok(py.None()));
            }

            // Non-lifespan: route matching.
            let awaitable = Python::attach(|py| -> PyResult<Option<Py<PyAny>>> {
                let scope_dict = scope_obj.bind(py).cast::<PyDict>()?;

                // -------------------------------------------------------
                // Starlette-compatible route matching via route.matches()
                // -------------------------------------------------------
                let route_list = routes.bind(py).cast::<PyList>()?;
                let mut partial_route: Option<Bound<'_, PyAny>> = None;
                let mut partial_scope: Option<Bound<'_, PyAny>> = None;

                for route in route_list.iter() {
                    // route.matches(scope) -> (Match, child_scope)
                    let Ok(match_result) = route.call_method1("matches", (scope_dict,)) else {
                        continue; // skip routes without matches()
                    };
                    let result_tuple = match_result.cast::<PyTuple>()?;
                    let match_val: i32 = result_tuple.get_item(0)?.getattr("value")?.extract()?;
                    let child_scope = result_tuple.get_item(1)?;

                    if match_val == 2 {
                        // Match.FULL — update scope and dispatch.
                        scope_dict.call_method1("update", (&child_scope,))?;
                        let result = route.call_method1(
                            "handle",
                            (
                                scope_obj.clone_ref(py),
                                receive_obj.clone_ref(py),
                                send_obj.clone_ref(py),
                            ),
                        )?;
                        return maybe_awaitable(py, result);
                    } else if match_val == 1 && partial_route.is_none() {
                        // Match.PARTIAL — remember first partial.
                        partial_route = Some(route.clone());
                        partial_scope = Some(child_scope);
                    }
                    // Match.NONE (0) — continue.
                }

                // Dispatch first partial match if any.
                if let (Some(route), Some(child)) = (partial_route, partial_scope) {
                    scope_dict.call_method1("update", (&child,))?;
                    let result = route.call_method1(
                        "handle",
                        (
                            scope_obj.clone_ref(py),
                            receive_obj.clone_ref(py),
                            send_obj.clone_ref(py),
                        ),
                    )?;
                    return maybe_awaitable(py, result);
                }

                // -------------------------------------------------------
                // Redirect slashes: try alternate path (with/without '/').
                // -------------------------------------------------------
                let path: String = scope_dict
                    .get_item("path")?
                    .map(|v| v.extract())
                    .transpose()?
                    .unwrap_or_default();

                if redirect_slashes && scope_type == "http" && path != "/" {
                    let redirect_scope = scope_dict.call_method0("copy")?;
                    let redir_dict = redirect_scope.cast::<PyDict>()?;
                    if path.ends_with('/') {
                        let trimmed = path.trim_end_matches('/');
                        redir_dict.set_item("path", trimmed)?;
                    } else {
                        let slashed = format!("{path}/");
                        redir_dict.set_item("path", slashed)?;
                    }
                    for route in route_list.iter() {
                        let Ok(mr) = route.call_method1("matches", (redir_dict,)) else {
                            continue;
                        };
                        let rt = mr.cast::<PyTuple>()?;
                        let mv: i32 = rt.get_item(0)?.getattr("value")?.extract()?;
                        if mv != 0 {
                            let url_cls = py.import("starlette.datastructures")?.getattr("URL")?;
                            let kwargs = PyDict::new(py);
                            kwargs.set_item("scope", redir_dict)?;
                            let url = url_cls.call((), Some(&kwargs))?;
                            let redirect_cls = py
                                .import("starlette.responses")?
                                .getattr("RedirectResponse")?;
                            let url_str = url.call_method0("__str__")?;
                            let response = redirect_cls.call1((&url_str,))?;
                            let result = response.call1((
                                scope_obj.clone_ref(py),
                                receive_obj.clone_ref(py),
                                send_obj.clone_ref(py),
                            ))?;
                            return maybe_awaitable(py, result);
                        }
                    }
                }

                // -------------------------------------------------------
                // No match — send 404 (HTTP) or close (WebSocket).
                // -------------------------------------------------------
                if scope_type == "websocket" {
                    let ws_close = py
                        .import("starlette.websockets")?
                        .getattr("WebSocketClose")?
                        .call0()?;
                    let result = ws_close.call1((
                        scope_obj.clone_ref(py),
                        receive_obj.clone_ref(py),
                        send_obj.clone_ref(py),
                    ))?;
                    return maybe_awaitable(py, result);
                }
                let not_found = py.import("fasterapi.responses")?.getattr("JSONResponse")?;
                let kwargs = PyDict::new(py);
                kwargs.set_item("status_code", 404_i32)?;
                let content = PyDict::new(py);
                content.set_item("detail", "Not Found")?;
                let response = not_found.call((content,), Some(&kwargs))?;
                let result = response.call1((
                    scope_obj.clone_ref(py),
                    receive_obj.clone_ref(py),
                    send_obj.clone_ref(py),
                ))?;
                maybe_awaitable(py, result)
            })?;
            if let Some(awaitable) = awaitable {
                let _ = await_python(awaitable).await?;
            }
            Python::attach(|py| Ok(py.None()))
        })
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let route_count = self.routes.bind(py).cast::<PyList>()?.len();
        Ok(format!(
            "APIRouter(prefix={:?}, routes={})",
            self.prefix, route_count
        ))
    }
}

// ---------------------------------------------------------------------------
// Shared helper for all HTTP method decorators.
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn http_method_decorator(
    slf: &Bound<'_, APIRouter>,
    py: Python<'_>,
    path: String,
    method: &str,
    response_model: Option<Py<PyAny>>,
    status_code: Option<u16>,
    tags: Option<Py<PyAny>>,
    dependencies: Option<Py<PyAny>>,
    summary: Option<String>,
    description: Option<String>,
    response_description: String,
    responses: Option<Py<PyAny>>,
    deprecated: Option<bool>,
    operation_id: Option<String>,
    response_model_include: Option<Py<PyAny>>,
    response_model_exclude: Option<Py<PyAny>>,
    response_model_by_alias: bool,
    response_model_exclude_unset: bool,
    response_model_exclude_defaults: bool,
    response_model_exclude_none: bool,
    include_in_schema: bool,
    response_class: Option<Py<PyAny>>,
    name: Option<String>,
    callbacks: Option<Py<PyAny>>,
    openapi_extra: Option<Py<PyAny>>,
    generate_unique_id_function: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let kwargs = build_api_route_kwargs(
        py,
        response_model.as_ref(),
        status_code,
        tags.as_ref(),
        dependencies.as_ref(),
        summary,
        description,
        response_description,
        responses.as_ref(),
        deprecated,
        None, // methods set below via the helper
        operation_id,
        response_model_include.as_ref(),
        response_model_exclude.as_ref(),
        response_model_by_alias,
        response_model_exclude_unset,
        response_model_exclude_defaults,
        response_model_exclude_none,
        include_in_schema,
        response_class.as_ref(),
        name,
        callbacks.as_ref(),
        openapi_extra.as_ref(),
        generate_unique_id_function.as_ref(),
        None,
    )?;
    let methods = PyList::new(py, [method])?;
    let helper = load_routing_helper(py)?;
    Ok(helper
        .getattr("create_decorator")?
        .call1((slf.as_any(), path, methods, &kwargs))?
        .unbind())
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<APIRouter>()?;

    // Mark APIRouter.__call__ as async (ASGI3 detection).
    let cls = m.getattr("APIRouter")?;
    let inspect_mod = py.import("inspect")?;
    if let Ok(mark_fn) = inspect_mod.getattr("markcoroutinefunction") {
        let call_method = cls.getattr("__call__")?;
        let _ = mark_fn.call1((&call_method,));
        let _ = mark_fn.call1((&cls,));
    }
    if let Ok(coroutines) = py.import("asyncio.coroutines") {
        if let Ok(sentinel) = coroutines.getattr("_is_coroutine") {
            let _ = cls.setattr("_is_coroutine", sentinel);
        }
    }

    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::{PyDict, PyList};

    #[test]
    #[ignore = "requires the Python facade integration environment"]
    fn router_decorators_register_routes() {
        Python::initialize();
        Python::attach(|py| {
            let router = Py::new(
                py,
                APIRouter::new(
                    py,
                    String::new(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    true,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    true,
                    None,
                    true,
                )
                .expect("create router"),
            )
            .expect("wrap router");
            let globals = PyDict::new(py);
            globals.set_item("router", router.bind(py)).unwrap();
            py.import("builtins")
                .unwrap()
                .call_method1(
                    "exec",
                    (
                        r#"
@router.get("/items")
async def read_items():
    return {"items": [1, 2, 3]}
"#,
                        &globals,
                    ),
                )
                .unwrap();

            let routes_obj = globals
                .get_item("router")
                .unwrap()
                .unwrap()
                .getattr("routes")
                .unwrap();
            let routes = routes_obj.cast::<PyList>().unwrap();
            assert_eq!(routes.len(), 1);
        });
    }
}
