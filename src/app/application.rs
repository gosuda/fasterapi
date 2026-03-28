#![allow(clippy::too_many_arguments)]

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pyo3_async_runtimes::tokio::future_into_py;

use crate::app::router::{
    APIRouter, await_python, default_generate_unique_id_function,
    default_response_class as default_response_class_fn, maybe_awaitable,
};
use crate::openapi::schema::get_openapi;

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
/// Used by `FasterAPIApp.add_api_route` and `.api_route`.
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
) -> PyResult<Bound<'py, PyDict>> {
    let kwargs = PyDict::new(py);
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
    Ok(kwargs)
}

#[allow(clippy::struct_excessive_bools)]
#[pyclass(name = "FasterAPI", subclass)]
pub struct FasterAPIApp {
    #[pyo3(get)]
    pub router: Py<APIRouter>,
    #[pyo3(get)]
    pub debug: bool,
    #[pyo3(get)]
    pub state: Py<PyAny>,
    #[pyo3(get)]
    pub title: String,
    #[pyo3(get)]
    pub summary: Option<String>,
    #[pyo3(get)]
    pub description: String,
    #[pyo3(get)]
    pub version: String,
    #[pyo3(get)]
    pub openapi_url: Option<String>,
    #[pyo3(get)]
    pub openapi_tags: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub servers: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub docs_url: Option<String>,
    #[pyo3(get)]
    pub redoc_url: Option<String>,
    #[pyo3(get)]
    pub swagger_ui_oauth2_redirect_url: Option<String>,
    #[pyo3(get)]
    pub swagger_ui_init_oauth: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub swagger_ui_parameters: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub terms_of_service: Option<String>,
    #[pyo3(get)]
    pub contact: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub license_info: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub openapi_prefix: String,
    #[pyo3(get, set)]
    pub openapi_schema: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub separate_input_output_schemas: bool,
    #[pyo3(get)]
    pub openapi_external_docs: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub middleware_stack: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub exception_handlers: Py<PyAny>,
    #[pyo3(get)]
    pub on_startup: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub on_shutdown: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub lifespan: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub root_path: String,
    #[pyo3(get)]
    pub root_path_in_servers: bool,
    #[pyo3(get)]
    pub redirect_slashes: bool,
    #[pyo3(get)]
    pub default_response_class: Py<PyAny>,
    #[pyo3(get, set)]
    pub dependency_overrides: Py<PyAny>,
    #[pyo3(get)]
    pub responses: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub callbacks: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub deprecated: Option<bool>,
    #[pyo3(get)]
    pub include_in_schema: bool,
    #[pyo3(get)]
    pub generate_unique_id_function: Py<PyAny>,
    #[pyo3(get)]
    pub strict_content_type: bool,
    /// Override for the `openapi()` method (set via `app.openapi = custom_func`).
    openapi_override: Option<Py<PyAny>>,
    /// Catch-all for dynamic attributes set by users.
    extra_attrs: Option<Py<PyAny>>, // PyDict
    /// Built middleware chain (lazily constructed on first `__call__`).
    built_middleware: Option<Py<PyAny>>,
}

#[pymethods]
impl FasterAPIApp {
    #[new]
    #[pyo3(signature = (
        *,
        debug=false,
        routes=None,
        title="FastAPI".to_owned(),
        summary=None,
        description=String::new(),
        version="0.1.0".to_owned(),
        openapi_url=Some("/openapi.json".to_owned()),
        openapi_tags=None,
        servers=None,
        dependencies=None,
        default_response_class=None,
        redirect_slashes=true,
        docs_url=Some("/docs".to_owned()),
        redoc_url=Some("/redoc".to_owned()),
        swagger_ui_oauth2_redirect_url=Some("/docs/oauth2-redirect".to_owned()),
        swagger_ui_init_oauth=None,
        middleware=None,
        exception_handlers=None,
        on_startup=None,
        on_shutdown=None,
        lifespan=None,
        terms_of_service=None,
        contact=None,
        license_info=None,
        openapi_prefix=String::new(),
        root_path=String::new(),
        root_path_in_servers=true,
        responses=None,
        callbacks=None,
        deprecated=None,
        include_in_schema=true,
        swagger_ui_parameters=None,
        generate_unique_id_function=None,
        separate_input_output_schemas=true,
        openapi_external_docs=None,
        strict_content_type=true,
        dependency_overrides=None,
    ))]
    fn new(
        py: Python<'_>,
        debug: bool,
        routes: Option<Py<PyAny>>,
        title: String,
        summary: Option<String>,
        description: String,
        version: String,
        openapi_url: Option<String>,
        openapi_tags: Option<Py<PyAny>>,
        servers: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        default_response_class: Option<Py<PyAny>>,
        redirect_slashes: bool,
        docs_url: Option<String>,
        redoc_url: Option<String>,
        swagger_ui_oauth2_redirect_url: Option<String>,
        swagger_ui_init_oauth: Option<Py<PyAny>>,
        middleware: Option<Py<PyAny>>,
        exception_handlers: Option<Py<PyAny>>,
        on_startup: Option<Py<PyAny>>,
        on_shutdown: Option<Py<PyAny>>,
        lifespan: Option<Py<PyAny>>,
        terms_of_service: Option<String>,
        contact: Option<Py<PyAny>>,
        license_info: Option<Py<PyAny>>,
        openapi_prefix: String,
        root_path: String,
        root_path_in_servers: bool,
        responses: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        include_in_schema: bool,
        swagger_ui_parameters: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
        separate_input_output_schemas: bool,
        openapi_external_docs: Option<Py<PyAny>>,
        strict_content_type: bool,
        dependency_overrides: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        // Create the native router.
        let router_wrapper = Py::new(
            py,
            APIRouter::create(
                py,
                String::new(),
                None,
                dependencies.as_ref().map(|value| value.clone_ref(py)),
                default_response_class
                    .as_ref()
                    .map(|value| value.clone_ref(py)),
                responses.as_ref().map(|value| value.clone_ref(py)),
                callbacks.as_ref().map(|value| value.clone_ref(py)),
                routes.as_ref(),
                on_startup.as_ref().map(|value| value.clone_ref(py)),
                on_shutdown.as_ref().map(|value| value.clone_ref(py)),
                lifespan.as_ref().map(|value| value.clone_ref(py)),
                deprecated,
                include_in_schema,
                generate_unique_id_function
                    .as_ref()
                    .map(|value| value.clone_ref(py)),
                Some(strict_content_type),
                redirect_slashes,
                None,
            )?,
        )?;

        // Create a simple State object.
        let state = py
            .import("starlette.datastructures")?
            .getattr("State")?
            .call0()?
            .unbind();

        let exception_handlers_obj = match exception_handlers.as_ref() {
            Some(v) => v.clone_ref(py),
            None => PyDict::new(py).into_any().unbind(),
        };

        let dependency_overrides_obj = match dependency_overrides.as_ref() {
            Some(v) => v.clone_ref(py),
            None => PyDict::new(py).into_any().unbind(),
        };

        // Vendored: self.root_path = root_path or openapi_prefix
        let resolved_root_path = if root_path.is_empty() {
            openapi_prefix.clone()
        } else {
            root_path
        };

        Ok(Self {
            router: router_wrapper,
            debug,
            state,
            title,
            summary,
            description,
            version,
            openapi_url,
            openapi_tags,
            servers,
            docs_url,
            redoc_url,
            swagger_ui_oauth2_redirect_url,
            swagger_ui_init_oauth,
            swagger_ui_parameters,
            terms_of_service,
            contact,
            license_info,
            openapi_prefix,
            openapi_schema: None,
            separate_input_output_schemas,
            openapi_external_docs,
            middleware_stack: py_list_to_vec(py, middleware.as_ref())?,
            exception_handlers: exception_handlers_obj,
            on_startup: py_list_to_vec(py, on_startup.as_ref())?,
            on_shutdown: py_list_to_vec(py, on_shutdown.as_ref())?,
            lifespan,
            root_path: resolved_root_path,
            root_path_in_servers,
            redirect_slashes,
            default_response_class: default_response_class
                .unwrap_or(default_response_class_fn(py)?),
            dependency_overrides: dependency_overrides_obj,
            responses,
            callbacks,
            deprecated,
            include_in_schema,
            generate_unique_id_function: generate_unique_id_function
                .unwrap_or(default_generate_unique_id_function(py)?),
            strict_content_type,
            built_middleware: None,
            openapi_override: None,
            extra_attrs: None,
        })
    }

    // -----------------------------------------------------------------
    // Route registration — delegates to the inner router.
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, endpoint, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, methods=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, openapi_extra=None, generate_unique_id_function=None))]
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
        openapi_extra: Option<Py<PyAny>>,
        generate_unique_id_function: Option<Py<PyAny>>,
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
            None,
            openapi_extra.as_ref(),
            generate_unique_id_function.as_ref(),
        )?;
        self.router.bind(py).call_method(
            "add_api_route",
            (path, endpoint.bind(py)),
            Some(&kwargs),
        )?;
        self.openapi_schema = None;
        self.built_middleware = None;
        Ok(())
    }

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, methods=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn api_route(
        &self,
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
        )?;
        Ok(self
            .router
            .bind(py)
            .call_method("api_route", (path,), Some(&kwargs))?
            .unbind())
    }

    #[pyo3(signature = (router, *, prefix=String::new(), tags=None, dependencies=None, default_response_class=None, responses=None, callbacks=None, deprecated=None, include_in_schema=true, generate_unique_id_function=None))]
    fn include_router(
        &mut self,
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
        let kwargs = PyDict::new(py);
        kwargs.set_item("prefix", prefix)?;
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
        self.router
            .bind(py)
            .call_method("include_router", (router,), Some(&kwargs))?;
        self.openapi_schema = None;
        self.built_middleware = None;
        Ok(())
    }

    // -----------------------------------------------------------------
    // HTTP method decorators — delegate to the router.
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, *, response_model=None, status_code=None, tags=None, dependencies=None, summary=None, description=None, response_description="Successful Response".to_owned(), responses=None, deprecated=None, operation_id=None, response_model_include=None, response_model_exclude=None, response_model_by_alias=true, response_model_exclude_unset=false, response_model_exclude_defaults=false, response_model_exclude_none=false, include_in_schema=true, response_class=None, name=None, callbacks=None, openapi_extra=None, generate_unique_id_function=None))]
    fn get(
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "get",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "post",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "put",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "delete",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "patch",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "options",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "head",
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
        &self,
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
        self.app_http_method_decorator(
            py,
            path,
            "trace",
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
    // WebSocket decorators — delegate to the router.
    // -----------------------------------------------------------------

    #[pyo3(signature = (path, *, name=None, dependencies=None))]
    fn websocket(
        &self,
        py: Python<'_>,
        path: String,
        name: Option<String>,
        dependencies: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "name", name)?;
        add_optional_py(&kwargs, "dependencies", dependencies.as_ref())?;
        Ok(self
            .router
            .bind(py)
            .call_method("websocket", (path,), Some(&kwargs))?
            .unbind())
    }

    #[pyo3(signature = (path, name=None))]
    fn websocket_route(
        &self,
        py: Python<'_>,
        path: String,
        name: Option<String>,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "name", name)?;
        Ok(self
            .router
            .bind(py)
            .call_method("websocket_route", (path,), Some(&kwargs))?
            .unbind())
    }

    // -----------------------------------------------------------------
    // Middleware
    // -----------------------------------------------------------------

    #[pyo3(signature = (middleware_class, **options))]
    fn add_middleware(
        &mut self,
        py: Python<'_>,
        middleware_class: Py<PyAny>,
        options: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        // Store as Starlette Middleware tuple (cls, args, kwargs) for compat
        let starlette_middleware = py.import("starlette.middleware")?;
        let middleware_cls = starlette_middleware.getattr("Middleware")?;
        let _args = pyo3::types::PyTuple::empty(py);
        let opts = options.cloned().unwrap_or_else(|| PyDict::new(py));
        let entry = middleware_cls.call((middleware_class.bind(py),), Some(&opts))?;
        self.middleware_stack.push(entry.unbind());
        self.built_middleware = None;
        Ok(())
    }

    fn middleware(
        slf: &Bound<'_, Self>,
        py: Python<'_>,
        middleware_type: String,
    ) -> PyResult<Py<PyAny>> {
        // Return a decorator that registers a middleware function.
        // @app.middleware("http") pattern from starlette.
        let _ = middleware_type;
        let app_ref = slf.as_any().clone().unbind();
        let decorator = pyo3::types::PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, pyo3::types::PyTuple>,
                  _kwargs: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let func = args.get_item(0)?;
                // Register via add_middleware with BaseHTTPMiddleware dispatch pattern.
                let base_mw = py
                    .import("starlette.middleware.base")?
                    .getattr("BaseHTTPMiddleware")?;
                let kwargs = PyDict::new(py);
                kwargs.set_item("dispatch", &func)?;
                app_ref
                    .bind(py)
                    .call_method("add_middleware", (base_mw,), Some(&kwargs))?;
                Ok(func.unbind())
            },
        )?;
        Ok(decorator.into_any().unbind())
    }

    fn exception_handler(
        &self,
        py: Python<'_>,
        exc_class_or_status_code: Py<PyAny>,
    ) -> PyResult<Py<PyAny>> {
        // Return a decorator that registers an exception handler.
        let handlers = self.exception_handlers.clone_ref(py);
        let key = exc_class_or_status_code.clone_ref(py);
        let decorator = pyo3::types::PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, pyo3::types::PyTuple>,
                  _kwargs: Option<&Bound<'_, PyDict>>|
                  -> PyResult<Py<PyAny>> {
                let py = args.py();
                let func = args.get_item(0)?;
                handlers.bind(py).set_item(key.bind(py), &func)?;
                Ok(func.unbind())
            },
        )?;
        Ok(decorator.into_any().unbind())
    }

    fn on_event(&self, py: Python<'_>, event_type: String) -> PyResult<Py<PyAny>> {
        // Delegate to the router's on_event.
        self.router
            .bind(py)
            .call_method1("on_event", (event_type,))
            .map(Bound::unbind)
    }

    #[pyo3(signature = (event_type, func))]
    fn add_event_handler(
        &self,
        py: Python<'_>,
        event_type: String,
        func: Py<PyAny>,
    ) -> PyResult<()> {
        self.router
            .bind(py)
            .call_method1("add_event_handler", (event_type, func))?;
        Ok(())
    }

    #[pyo3(signature = (name, **path_params))]
    fn url_path_for(
        &self,
        py: Python<'_>,
        name: String,
        path_params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let router = self.router.bind(py);
        match path_params {
            Some(params) => router.call_method("url_path_for", (name,), Some(params)),
            None => router.call_method1("url_path_for", (name,)),
        }
        .map(Bound::unbind)
    }
    #[pyo3(signature = (path, app, name=None))]
    fn mount(
        &mut self,
        py: Python<'_>,
        path: String,
        app: Py<PyAny>,
        name: Option<String>,
    ) -> PyResult<()> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("app", app.bind(py))?;
        add_optional(&kwargs, "name", name)?;
        self.router
            .bind(py)
            .call_method("mount", (path,), Some(&kwargs))?;
        self.openapi_schema = None;
        self.built_middleware = None;
        Ok(())
    }

    // -----------------------------------------------------------------
    // Property accessors
    // -----------------------------------------------------------------

    /// Returns the list of routes from the underlying router.
    #[getter]
    fn routes(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.router
            .bind(py)
            .getattr("routes")
            .map(pyo3::Bound::unbind)
    }

    /// Webhooks router (lazily created on first access).
    #[getter]
    fn webhooks(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        // Check extra_attrs for a cached webhooks router
        if let Some(extra) = &self.extra_attrs {
            let dict = extra.bind(py).cast::<PyDict>()?;
            if let Some(val) = dict.get_item("_webhooks")? {
                return Ok(val.unbind());
            }
        }
        // Create a new APIRouter for webhooks
        let router_cls = py.import("fasterapi._core.app")?.getattr("APIRouter")?;
        let webhooks = router_cls.call0()?;
        // Cache it
        let dict = if let Some(d) = &self.extra_attrs {
            d.bind(py).cast::<PyDict>()?.clone()
        } else {
            let d = PyDict::new(py);
            self.extra_attrs = Some(d.clone().into_any().unbind());
            d
        };
        dict.set_item("_webhooks", &webhooks)?;
        Ok(webhooks.unbind())
    }

    // -----------------------------------------------------------------
    // OpenAPI
    // -----------------------------------------------------------------

    fn openapi(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        // If user overrode `app.openapi = custom_func`, call that instead.
        // Clone the override ref and drop the borrow BEFORE calling it,
        // so the user's function can access app attributes without borrow conflict.
        {
            let this = slf.borrow();
            if let Some(ovr) = &this.openapi_override {
                let ovr_fn = ovr.clone_ref(py);
                drop(this);
                return ovr_fn.bind(py).call0().map(pyo3::Bound::unbind);
            }
            if let Some(schema) = this.openapi_schema.as_ref() {
                return Ok(schema.clone_ref(py));
            }
        }

        // Generate schema from scratch.
        let this = slf.borrow();
        let router_ref = this.router.bind(py);
        let routes_py = router_ref.getattr("routes")?;
        let route_list = routes_py.cast::<PyList>()?;
        let mut routes: Vec<Py<PyAny>> = Vec::with_capacity(route_list.len());
        for route in route_list.iter() {
            routes.push(route.unbind());
        }

        let schema = get_openapi(
            py,
            this.title.clone(),
            this.version.clone(),
            routes,
            "3.1.0",
            this.summary.clone(),
            Some(this.description.clone()),
            {
                if let Some(ref attrs) = this.extra_attrs {
                    let dict = attrs.bind(py).cast::<PyDict>()?;
                    if let Some(wh_router) = dict.get_item("_webhooks")? {
                        let wh_routes = wh_router.getattr("routes")?;
                        let wh_list = wh_routes.cast::<PyList>()?;
                        if wh_list.is_empty() {
                            None
                        } else {
                            let mut wh: Vec<Py<PyAny>> = Vec::with_capacity(wh_list.len());
                            for r in wh_list.iter() {
                                wh.push(r.unbind());
                            }
                            Some(wh)
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            },
            this.openapi_tags.as_ref().map(|v| v.clone_ref(py)),
            this.servers.as_ref().map(|v| v.clone_ref(py)),
            this.terms_of_service.clone(),
            this.contact.as_ref().map(|v| v.clone_ref(py)),
            this.license_info.as_ref().map(|v| v.clone_ref(py)),
            this.separate_input_output_schemas,
            this.openapi_external_docs.as_ref().map(|v| v.clone_ref(py)),
        )?;
        drop(this);
        slf.borrow_mut().openapi_schema = Some(schema.clone_ref(py));
        Ok(schema)
    }

    // -----------------------------------------------------------------
    // Setup and middleware stack building
    // -----------------------------------------------------------------

    fn setup(&mut self, _py: Python<'_>) -> PyResult<()> {
        // No-op: actual setup happens lazily in __call__ via _run_setup().
        Ok(())
    }

    fn build_middleware_stack(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        // Wrap the router with lifespan handling so that on_startup/on_shutdown
        // handlers are executed during the ASGI lifespan protocol.
        let lifespan_code = r"
import asyncio
import inspect
from contextlib import contextmanager, asynccontextmanager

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
";
        let lifespan_cstr = std::ffi::CString::new(lifespan_code)
            .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
        let lifespan_mod = PyModule::from_code(
            py,
            &lifespan_cstr,
            c"fasterapi_lifespan.py",
            c"fasterapi_lifespan",
        )?;
        let wrapper_cls = lifespan_mod.getattr("_LifespanWrapper")?;
        let router_ref = self.router.bind(py);
        let router_borrow = router_ref.borrow();
        let on_startup = PyList::new(py, router_borrow.on_startup.iter().map(|h| h.bind(py)))?;
        let on_shutdown = PyList::new(py, router_borrow.on_shutdown.iter().map(|h| h.bind(py)))?;
        let lifespan_obj = match &router_borrow.lifespan {
            Some(ls) => ls.bind(py).clone().into_any(),
            None => py.None().into_bound(py),
        };
        // Collect child lifespans merged from include_router.
        let child_lifespans = PyList::new(
            py,
            router_borrow.child_lifespans.iter().map(|ls| ls.bind(py)),
        )?;
        drop(router_borrow);
        let mut app: Py<PyAny> = wrapper_cls
            .call1((
                &router_ref,
                &on_startup,
                &on_shutdown,
                &lifespan_obj,
                &child_lifespans,
            ))?
            .unbind();

        // Apply middleware in reverse order (outermost last → first in stack).
        for record in self.middleware_stack.iter().rev() {
            let bound = record.bind(py);
            // Support both Starlette Middleware objects (cls, args, kwargs)
            // and legacy dict format {"class": cls, "options": kwargs}.
            if let Ok(dict) = bound.cast::<PyDict>() {
                let mw_class = dict.get_item("class")?.expect("middleware class");
                let mw_options = dict.get_item("options")?.expect("middleware options");
                let mw_options_dict = mw_options.cast::<PyDict>()?;
                mw_options_dict.set_item("app", app.bind(py))?;
                app = mw_class.call((), Some(mw_options_dict))?.unbind();
            } else {
                // Starlette Middleware: iter -> (cls, args, kwargs)
                let items: Vec<Bound<'_, PyAny>> =
                    bound.try_iter()?.collect::<PyResult<Vec<_>>>()?;
                if items.len() == 3 {
                    let mw_class = &items[0];
                    let kwargs = items[2].cast::<PyDict>()?;
                    kwargs.set_item("app", app.bind(py))?;
                    app = mw_class.call((), Some(kwargs))?.unbind();
                } else if items.len() == 2 {
                    let mw_class = &items[0];
                    let kwargs = items[1].cast::<PyDict>()?;
                    kwargs.set_item("app", app.bind(py))?;
                    app = mw_class.call((), Some(kwargs))?.unbind();
                } else {
                    return Err(pyo3::exceptions::PyValueError::new_err(
                        "middleware entry must be dict or iterable of (cls, args, kwargs)",
                    ));
                }
            }
        }

        // Wrap in ExceptionMiddleware. Filter out the 'Exception' handler
        // since it must live on ServerErrorMiddleware (which re-raises after handling).
        let handlers_dict = self.exception_handlers.bind(py).cast::<PyDict>()?;
        let exception_cls = py.import("builtins")?.getattr("Exception")?;
        let filtered_handlers = PyDict::new(py);
        for (k, v) in handlers_dict.iter() {
            if !k.eq(&exception_cls)? {
                filtered_handlers.set_item(k, v)?;
            }
        }
        let exc_mw_cls = py
            .import("starlette.middleware.exceptions")?
            .getattr("ExceptionMiddleware")?;
        let exc_kwargs = PyDict::new(py);
        exc_kwargs.set_item("app", app.bind(py))?;
        exc_kwargs.set_item("handlers", &filtered_handlers)?;
        exc_kwargs.set_item("debug", self.debug)?;
        app = exc_mw_cls.call((), Some(&exc_kwargs))?.unbind();

        // Install default handlers for HTTPException and
        // RequestValidationError if not already configured.
        let exc_mw_bound = app.bind(py);

        // HTTPException handler — only add default if user hasn't registered
        // a handler for either fasterapi.exceptions.HTTPException OR
        // starlette.exceptions.HTTPException (the base class).
        let http_exc_cls = py
            .import("fasterapi.exceptions")?
            .getattr("HTTPException")?;
        let starlette_http_exc_cls = py
            .import("starlette.exceptions")?
            .getattr("HTTPException")?;
        let user_has_http_handler = handlers_dict.contains(&http_exc_cls)?
            || handlers_dict.contains(&starlette_http_exc_cls)?;
        if !user_has_http_handler {
            let handler = py
                .import("fasterapi.exception_handlers")?
                .getattr("http_exception_handler")?;
            exc_mw_bound.call_method1("add_exception_handler", (&http_exc_cls, &handler))?;
            // Also register for starlette.exceptions.HTTPException directly.
            // Security modules (APIKeyQuery, etc.) raise the starlette class.
            exc_mw_bound
                .call_method1("add_exception_handler", (&starlette_http_exc_cls, &handler))?;
        }

        // RequestValidationError handler
        let rv_exc_cls = py
            .import("fasterapi.exceptions")?
            .getattr("RequestValidationError")?;
        if !handlers_dict.contains(&rv_exc_cls)? {
            let handler = py
                .import("fasterapi.exception_handlers")?
                .getattr("request_validation_exception_handler")?;
            exc_mw_bound.call_method1("add_exception_handler", (&rv_exc_cls, &handler))?;
        }

        // WebSocketRequestValidationError handler
        let ws_rv_cls = py
            .import("fasterapi.exceptions")?
            .getattr("WebSocketRequestValidationError")?;
        if !handlers_dict.contains(&ws_rv_cls)? {
            let handler = py
                .import("fasterapi.exception_handlers")?
                .getattr("websocket_request_validation_exception_handler")?;
            exc_mw_bound.call_method1("add_exception_handler", (&ws_rv_cls, &handler))?;
        }

        // Wrap in ServerErrorMiddleware as the outermost layer.
        // If the user registered an Exception handler, pass it to ServerErrorMiddleware
        // so it handles generic exceptions (and re-raises for TestClient to catch).
        let server_mw_cls = py
            .import("starlette.middleware.errors")?
            .getattr("ServerErrorMiddleware")?;
        let server_kwargs = PyDict::new(py);
        server_kwargs.set_item("app", app.bind(py))?;
        server_kwargs.set_item("debug", self.debug)?;
        // exception_cls already declared above
        if let Ok(Some(exc_handler)) = handlers_dict.get_item(&exception_cls) {
            server_kwargs.set_item("handler", exc_handler)?;
        }
        app = server_mw_cls.call((), Some(&server_kwargs))?.unbind();

        self.built_middleware = Some(app.clone_ref(py));
        Ok(app)
    }

    // -----------------------------------------------------------------
    // ASGI __call__
    // -----------------------------------------------------------------

    fn __call__<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app_obj = slf.as_any().clone().unbind();
        {
            let this = slf.borrow();
            if this.built_middleware.is_none() {
                drop(this);
                // Lazy setup: add OpenAPI/docs routes before first request.
                Self::run_setup(py, &slf)?;
                let mut this = slf.borrow_mut();
                let _ = this.build_middleware_stack(py)?;
            }
        }
        let this = slf.borrow();
        let target_app = this.built_middleware.as_ref().map_or_else(
            || this.router.clone_ref(py).into_any(),
            |value| value.clone_ref(py),
        );
        let root_path = this.root_path.clone();
        drop(this);

        let scope_obj = scope.clone_ref(py);
        let receive_obj = receive.clone_ref(py);
        let send_obj = send.clone_ref(py);

        future_into_py(py, async move {
            let awaitable = Python::attach(|py| {
                let scope_dict = scope_obj.bind(py).cast::<PyDict>()?;
                scope_dict.set_item("app", app_obj.bind(py))?;
                if !root_path.is_empty() {
                    scope_dict.set_item("root_path", &root_path)?;
                }
                let result = target_app.bind(py).call1((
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

    fn __setattr__(&mut self, py: Python<'_>, name: &str, value: Py<PyAny>) -> PyResult<()> {
        match name {
            "openapi" => {
                self.openapi_override = Some(value);
                Ok(())
            }
            "openapi_schema" => {
                self.openapi_schema = Some(value);
                Ok(())
            }
            "dependency_overrides" => {
                // Mutate the existing dict in-place rather than replacing the Py<PyAny>.
                // PyO3's #[pyo3(set)] with #[pyclass(subclass)] doesn't reliably
                // replace the field, so we clear and update the existing dict.
                let current = self.dependency_overrides.bind(py).cast::<PyDict>()?;
                current.clear();
                let bound = value.bind(py);
                if !bound.is_none() {
                    if let Ok(new_dict) = bound.cast::<PyDict>() {
                        for (k, v) in new_dict.iter() {
                            current.set_item(k, v)?;
                        }
                    }
                }
                // Force middleware rebuild so routes pick up the new overrides.
                self.built_middleware = None;
                Ok(())
            }
            _ => {
                // Store in extra_attrs dict
                let dict = if let Some(d) = &self.extra_attrs {
                    d.bind(py).cast::<PyDict>()?.clone()
                } else {
                    let d = PyDict::new(py);
                    self.extra_attrs = Some(d.clone().into_any().unbind());
                    d
                };
                dict.set_item(name, value)?;
                Ok(())
            }
        }
    }

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        if name == "openapi" {
            if let Some(ovr) = &self.openapi_override {
                return Ok(ovr.clone_ref(py));
            }
        }
        if let Some(extra) = &self.extra_attrs {
            let dict = extra.bind(py).cast::<PyDict>()?;
            if let Some(val) = dict.get_item(name)? {
                return Ok(val.unbind());
            }
        }
        Err(pyo3::exceptions::PyAttributeError::new_err(format!(
            "'FasterAPI' object has no attribute {name:?}"
        )))
    }

    fn __repr__(&self) -> String {
        format!(
            "FasterAPI(title={:?}, version={:?})",
            self.title, self.version
        )
    }
}

impl FasterAPIApp {
    /// Add OpenAPI schema, Swagger UI, and ReDoc routes if configured.
    /// Called lazily from `__call__` before the first request.
    fn run_setup(py: Python<'_>, app: &Bound<'_, Self>) -> PyResult<()> {
        let code = c"
from starlette.requests import Request
from starlette.routing import Route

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
";
        let module = PyModule::from_code(
            py,
            code,
            c"fasterapi_setup_helper.py",
            c"fasterapi_setup_helper",
        )?;
        // Wire dependency_overrides_provider on the router so that
        // dependency injection can find overrides via the app reference.
        {
            let app_ref = app.as_any().clone().unbind();
            let this = app.borrow_mut();
            this.router
                .bind(py)
                .borrow_mut()
                .dependency_overrides_provider = Some(app_ref.clone_ref(py));
            // Propagate dependency_overrides_provider to all existing APIRoute instances
            // and rebuild their ASGI app closures with the correct provider reference.
            let router = this.router.bind(py);
            if let Ok(routes) = router.getattr("routes") {
                if let Ok(route_list) = routes.cast::<PyList>() {
                    for route in route_list.iter() {
                        // Only update routes that have this attribute (APIRoute) and it's currently None.
                        if route
                            .hasattr("dependency_overrides_provider")
                            .unwrap_or(false)
                        {
                            if let Ok(current) = route.getattr("dependency_overrides_provider") {
                                if current.is_none() {
                                    // Set the provider
                                    route.setattr(
                                        "dependency_overrides_provider",
                                        app_ref.clone_ref(py),
                                    )?;
                                    // Rebuild the ASGI app with the correct provider reference.
                                    route.getattr("rebuild_route_handler")?.call0()?;
                                }
                            }
                        }
                    }
                }
            }
        }

        let setup_routes = module.getattr("get_setup_routes")?.call1((app,))?;
        // Insert setup routes at the beginning so they have priority over
        // user routes (e.g., /openapi.json before /{param} catch-all routes).
        let this = app.borrow();
        let binding = this.routes(py)?;
        let route_list = binding.bind(py).cast::<PyList>()?;
        let setup_list: Vec<Bound<'_, pyo3::PyAny>> =
            setup_routes.try_iter()?.collect::<PyResult<Vec<_>>>()?;
        for (i, route) in setup_list.into_iter().enumerate() {
            route_list.insert(i, route)?;
        }
        Ok(())
    }

    /// Shared implementation for all HTTP method decorators on the app.
    /// Delegates to the router's corresponding method.
    #[allow(clippy::too_many_arguments)]
    fn app_http_method_decorator(
        &self,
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
            None,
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
        )?;
        Ok(self
            .router
            .bind(py)
            .call_method(method, (path,), Some(&kwargs))?
            .unbind())
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<FasterAPIApp>()?;

    // Mark FasterAPI.__call__ as an async callable so that
    // inspect.iscoroutinefunction(app) returns True on Python 3.13+.
    // Without this, ASGI servers (Starlette TestClient) misdetect it as ASGI2.
    //
    // Python 3.13 uses inspect._has_coroutine_mark() which checks
    // _is_coroutine_marker. Use inspect.markcoroutinefunction if available,
    // otherwise fall back to setting asyncio.coroutines._is_coroutine.
    let cls = m.getattr("FasterAPI")?;
    let inspect_mod = py.import("inspect")?;
    if let Ok(mark_fn) = inspect_mod.getattr("markcoroutinefunction") {
        // Python 3.12+: use markcoroutinefunction on the __call__ descriptor
        let call_method = cls.getattr("__call__")?;
        let _ = mark_fn.call1((&call_method,));
        // Also mark the class itself (for older starlette / <3.13)
        let _ = mark_fn.call1((&cls,));
    }
    // Always set the asyncio sentinel as well (for older starlette / <3.13)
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
    use pyo3::types::{PyBytes, PyDict, PyList};

    fn make_app(py: Python<'_>) -> FasterAPIApp {
        FasterAPIApp::new(
            py,
            false,
            None,
            "FastAPI".to_owned(),
            None,
            String::new(),
            "0.1.0".to_owned(),
            Some("/openapi.json".to_owned()),
            None,
            None,
            None,
            None,
            true,
            Some("/docs".to_owned()),
            Some("/redoc".to_owned()),
            Some("/docs/oauth2-redirect".to_owned()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            String::new(),
            String::new(),
            true,
            None,
            None,
            None,
            true,
            None,
            None,
            true,
            None,
            true,
            None,
        )
        .expect("create app")
    }

    #[test]
    #[ignore = "requires the Python facade integration environment"]
    fn fastapi_openapi_is_cached() {
        Python::initialize();
        Python::attach(|py| {
            let mut app = make_app(py);
            let first = app.openapi(py).expect("first openapi");
            let second = app.openapi(py).expect("second openapi");
            assert!(first.bind(py).is(second.bind(py)));
        });
    }

    #[test]
    #[ignore = "requires the Python facade integration environment"]
    fn fastapi_call_runs_registered_handler() {
        Python::initialize();
        Python::attach(|py| {
            let app = Py::new(py, make_app(py)).expect("wrap app");
            let globals = PyDict::new(py);
            globals.set_item("app", app.bind(py)).unwrap();
            globals.set_item("messages", PyList::empty(py)).unwrap();
            py.import("builtins")
                .unwrap()
                .call_method1(
                    "exec",
                    (
                        r#"
@app.get("/hello")
async def hello():
    return {"hello": "world"}

async def receive():
    return {"type": "http.request", "body": b"", "more_body": False}

async def send(message):
    messages.append(dict(message))
"#,
                        &globals,
                    ),
                )
                .unwrap();

            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            scope.set_item("asgi", PyDict::new(py)).unwrap();
            scope.set_item("http_version", "1.1").unwrap();
            scope.set_item("method", "GET").unwrap();
            scope.set_item("scheme", "http").unwrap();
            scope.set_item("path", "/hello").unwrap();
            scope
                .set_item("raw_path", PyBytes::new(py, b"/hello"))
                .unwrap();
            scope
                .set_item("query_string", PyBytes::new(py, b""))
                .unwrap();
            scope
                .set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())
                .unwrap();
            scope.set_item("client", ("127.0.0.1", 12345)).unwrap();
            scope.set_item("server", ("testserver", 80)).unwrap();
            scope.set_item("root_path", "").unwrap();

            let awaitable = app
                .bind(py)
                .call1((
                    scope.into_any().unbind(),
                    globals.get_item("receive").unwrap().unwrap().unbind(),
                    globals.get_item("send").unwrap().unwrap().unbind(),
                ))
                .unwrap();
            py.import("asyncio")
                .unwrap()
                .call_method1("run", (&awaitable,))
                .unwrap();

            let messages_obj = globals.get_item("messages").unwrap().unwrap();
            let messages = messages_obj.cast::<PyList>().unwrap();
            let start = messages.get_item(0).unwrap();
            let status: u16 = start.get_item("status").unwrap().extract().unwrap();
            assert_eq!(status, 200);
        });
    }
}
