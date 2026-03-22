#![allow(clippy::too_many_arguments)]

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyModule};
use pyo3_async_runtimes::tokio::future_into_py;

use crate::app::router::{
    APIRouter, await_python, default_generate_unique_id_function, default_shadow_response_class,
    ensure_fastapi_module, map_shadow_response_class, maybe_awaitable,
};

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
    if let Some(response_class) = map_shadow_response_class(py, response_class)? {
        kwargs.set_item("response_class", response_class.bind(py))?;
    }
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
    #[pyo3(get)]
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
    #[pyo3(get)]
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
    shadow_app: Py<PyAny>,
    compiled_app: Option<Py<PyAny>>,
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
        let applications = ensure_fastapi_module(py, "fastapi.applications")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("debug", debug)?;
        kwargs.set_item("title", &title)?;
        kwargs.set_item("description", &description)?;
        kwargs.set_item("version", &version)?;
        kwargs.set_item("redirect_slashes", redirect_slashes)?;
        kwargs.set_item("root_path_in_servers", root_path_in_servers)?;
        kwargs.set_item(
            "separate_input_output_schemas",
            separate_input_output_schemas,
        )?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        kwargs.set_item("strict_content_type", strict_content_type)?;
        add_optional_py(&kwargs, "routes", routes.as_ref())?;
        add_optional(&kwargs, "summary", summary.clone())?;
        add_optional(&kwargs, "openapi_url", openapi_url.clone())?;
        add_optional_py(&kwargs, "openapi_tags", openapi_tags.as_ref())?;
        add_optional_py(&kwargs, "servers", servers.as_ref())?;
        add_optional_py(&kwargs, "dependencies", dependencies.as_ref())?;
        if let Some(default_response_class) =
            map_shadow_response_class(py, default_response_class.as_ref())?
        {
            kwargs.set_item("default_response_class", default_response_class.bind(py))?;
        }
        add_optional(&kwargs, "docs_url", docs_url.clone())?;
        add_optional(&kwargs, "redoc_url", redoc_url.clone())?;
        add_optional(
            &kwargs,
            "swagger_ui_oauth2_redirect_url",
            swagger_ui_oauth2_redirect_url.clone(),
        )?;
        add_optional_py(
            &kwargs,
            "swagger_ui_init_oauth",
            swagger_ui_init_oauth.as_ref(),
        )?;
        add_optional_py(&kwargs, "middleware", middleware.as_ref())?;
        add_optional_py(&kwargs, "exception_handlers", exception_handlers.as_ref())?;
        add_optional_py(&kwargs, "on_startup", on_startup.as_ref())?;
        add_optional_py(&kwargs, "on_shutdown", on_shutdown.as_ref())?;
        add_optional_py(&kwargs, "lifespan", lifespan.as_ref())?;
        add_optional(&kwargs, "terms_of_service", terms_of_service.clone())?;
        add_optional_py(&kwargs, "contact", contact.as_ref())?;
        add_optional_py(&kwargs, "license_info", license_info.as_ref())?;
        kwargs.set_item("openapi_prefix", &openapi_prefix)?;
        kwargs.set_item("root_path", &root_path)?;
        add_optional_py(&kwargs, "responses", responses.as_ref())?;
        add_optional_py(&kwargs, "callbacks", callbacks.as_ref())?;
        add_optional(&kwargs, "deprecated", deprecated)?;
        add_optional_py(
            &kwargs,
            "swagger_ui_parameters",
            swagger_ui_parameters.as_ref(),
        )?;
        add_optional_py(
            &kwargs,
            "generate_unique_id_function",
            generate_unique_id_function.as_ref(),
        )?;
        add_optional_py(
            &kwargs,
            "openapi_external_docs",
            openapi_external_docs.as_ref(),
        )?;

        let shadow_app = applications
            .getattr("FastAPI")?
            .call((), Some(&kwargs))?
            .unbind();
        if let Some(dependency_overrides) = dependency_overrides.as_ref() {
            shadow_app
                .bind(py)
                .setattr("dependency_overrides", dependency_overrides.bind(py))?;
        }

        let shadow_router = shadow_app.bind(py).getattr("router")?.unbind();
        let router_wrapper = Py::new(
            py,
            APIRouter::from_shadow(
                py,
                shadow_router,
                String::new(),
                None,
                dependencies.as_ref().map(|value| value.clone_ref(py)),
                default_response_class
                    .as_ref()
                    .map(|value| value.clone_ref(py)),
                responses.as_ref().map(|value| value.clone_ref(py)),
                callbacks.as_ref().map(|value| value.clone_ref(py)),
                on_startup.as_ref().map(|value| value.clone_ref(py)),
                on_shutdown.as_ref().map(|value| value.clone_ref(py)),
                lifespan.as_ref().map(|value| value.clone_ref(py)),
                deprecated,
                include_in_schema,
                generate_unique_id_function
                    .as_ref()
                    .map(|value| value.clone_ref(py)),
                strict_content_type,
            )?,
        )?;

        let state = shadow_app.bind(py).getattr("state")?.unbind();
        let exception_handlers_obj = shadow_app.bind(py).getattr("exception_handlers")?.unbind();
        let dependency_overrides_obj = shadow_app
            .bind(py)
            .getattr("dependency_overrides")?
            .unbind();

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
            root_path,
            root_path_in_servers,
            redirect_slashes,
            default_response_class: default_response_class
                .unwrap_or(default_shadow_response_class(py)?),
            dependency_overrides: dependency_overrides_obj,
            responses,
            callbacks,
            deprecated,
            include_in_schema,
            generate_unique_id_function: generate_unique_id_function
                .unwrap_or(default_generate_unique_id_function(py)?),
            strict_content_type,
            shadow_app,
            compiled_app: None,
        })
    }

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
        self.shadow_app.bind(py).call_method(
            "add_api_route",
            (path, endpoint.bind(py)),
            Some(&kwargs),
        )?;
        self.openapi_schema = None;
        self.compiled_app = None;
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
            .shadow_app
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
        if let Some(default_response_class) =
            map_shadow_response_class(py, default_response_class.as_ref())?
        {
            kwargs.set_item("default_response_class", default_response_class.bind(py))?;
        }
        add_optional_py(&kwargs, "responses", responses.as_ref())?;
        add_optional_py(&kwargs, "callbacks", callbacks.as_ref())?;
        add_optional(&kwargs, "deprecated", deprecated)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        add_optional_py(
            &kwargs,
            "generate_unique_id_function",
            generate_unique_id_function.as_ref(),
        )?;
        let shadow_router = router.borrow().shadow_router.clone_ref(py);
        self.shadow_app.bind(py).call_method(
            "include_router",
            (shadow_router.bind(py),),
            Some(&kwargs),
        )?;
        self.openapi_schema = None;
        self.compiled_app = None;
        Ok(())
    }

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
            .shadow_app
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
            .shadow_app
            .bind(py)
            .call_method("websocket_route", (path,), Some(&kwargs))?
            .unbind())
    }

    #[pyo3(signature = (middleware_class, **options))]
    fn add_middleware(
        &mut self,
        py: Python<'_>,
        middleware_class: Py<PyAny>,
        options: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        let record = PyDict::new(py);
        record.set_item("class", middleware_class.bind(py))?;
        record.set_item(
            "options",
            options
                .cloned()
                .unwrap_or_else(|| PyDict::new(py))
                .into_any(),
        )?;
        self.middleware_stack.push(record.into_any().unbind());
        self.shadow_app.bind(py).call_method(
            "add_middleware",
            (middleware_class.bind(py),),
            options,
        )?;
        self.compiled_app = None;
        Ok(())
    }

    fn middleware(&self, py: Python<'_>, middleware_type: String) -> PyResult<Py<PyAny>> {
        Ok(self
            .shadow_app
            .bind(py)
            .call_method1("middleware", (middleware_type,))?
            .unbind())
    }

    fn exception_handler(
        &self,
        py: Python<'_>,
        exc_class_or_status_code: Py<PyAny>,
    ) -> PyResult<Py<PyAny>> {
        Ok(self
            .shadow_app
            .bind(py)
            .call_method1("exception_handler", (exc_class_or_status_code.bind(py),))?
            .unbind())
    }

    fn on_event(&self, py: Python<'_>, event_type: String) -> PyResult<Py<PyAny>> {
        Ok(self
            .shadow_app
            .bind(py)
            .call_method1("on_event", (event_type,))?
            .unbind())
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
        self.shadow_app
            .bind(py)
            .call_method("mount", (path,), Some(&kwargs))?;
        self.openapi_schema = None;
        self.compiled_app = None;
        Ok(())
    }

    fn openapi(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        if let Some(schema) = self.openapi_schema.as_ref() {
            return Ok(schema.clone_ref(py));
        }
        let schema = self.shadow_app.bind(py).call_method0("openapi")?.unbind();
        self.openapi_schema = Some(schema.clone_ref(py));
        Ok(schema)
    }

    fn setup(&mut self, py: Python<'_>) -> PyResult<()> {
        self.shadow_app.bind(py).call_method0("setup")?;
        let middleware_stack = self.shadow_app.bind(py).getattr("middleware_stack")?;
        if !middleware_stack.is_none() {
            self.compiled_app = Some(middleware_stack.unbind());
        }
        Ok(())
    }

    fn build_middleware_stack(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let stack = self
            .shadow_app
            .bind(py)
            .call_method0("build_middleware_stack")?
            .unbind();
        self.compiled_app = Some(stack.clone_ref(py));
        Ok(stack)
    }

    fn __call__<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app_obj = slf.as_any().clone().unbind();
        let mut this = slf.borrow_mut();
        if this.compiled_app.is_none() {
            let _ = this.build_middleware_stack(py)?;
        }
        let target_app = this.compiled_app.as_ref().map_or_else(
            || this.shadow_app.clone_ref(py),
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

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        Ok(self.shadow_app.bind(py).getattr(name)?.unbind())
    }

    fn __repr__(&self) -> String {
        format!(
            "FasterAPI(title={:?}, version={:?})",
            self.title, self.version
        )
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<FasterAPIApp>()?;

    // Mark FasterAPI as an async callable so that
    // inspect.iscoroutinefunction(app) returns True.
    // Without this, ASGI servers (Starlette TestClient) misdetect it as ASGI2.
    let coroutines = py.import("asyncio.coroutines")?;
    let sentinel = coroutines.getattr("_is_coroutine")?;
    let cls = m.getattr("FasterAPI")?;
    cls.setattr("_is_coroutine", sentinel)?;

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
