#![allow(clippy::too_many_arguments)]

use std::path::PathBuf;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyModule};
use pyo3_async_runtimes::tokio::{future_into_py, into_future};

pub(crate) fn ensure_fastapi_module<'py>(
    py: Python<'py>,
    module_name: &str,
) -> PyResult<Bound<'py, PyModule>> {
    if let Ok(module) = py.import(module_name) {
        return Ok(module);
    }

    let sys = py.import("sys")?;
    let sys_path = sys.getattr("path")?;
    let path = sys_path.cast::<PyList>()?;
    let fastapi_checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fastapi");
    let fastapi_checkout = fastapi_checkout.to_string_lossy().into_owned();
    let already_present = path
        .iter()
        .filter_map(|entry| entry.extract::<String>().ok())
        .any(|entry| entry == fastapi_checkout);
    if !already_present {
        path.insert(0, fastapi_checkout)?;
    }

    py.import(module_name)
}

pub(crate) fn default_shadow_response_class(py: Python<'_>) -> PyResult<Py<PyAny>> {
    Ok(ensure_fastapi_module(py, "fastapi.responses")?
        .getattr("JSONResponse")?
        .unbind()
        .into_any())
}

pub(crate) fn default_generate_unique_id_function(py: Python<'_>) -> PyResult<Py<PyAny>> {
    Ok(ensure_fastapi_module(py, "fastapi.utils")?
        .getattr("generate_unique_id")?
        .unbind()
        .into_any())
}

pub(crate) fn map_shadow_response_class(
    py: Python<'_>,
    response_class: Option<&Py<PyAny>>,
) -> PyResult<Option<Py<PyAny>>> {
    let Some(response_class) = response_class else {
        return Ok(None);
    };

    let bound = response_class.bind(py);
    let name = match bound.getattr("__name__") {
        Ok(name) => name.extract::<String>()?,
        Err(_) => return Ok(Some(response_class.clone_ref(py))),
    };

    let responses = ensure_fastapi_module(py, "fastapi.responses")?;
    match responses.getattr(name.as_str()) {
        Ok(mapped) => Ok(Some(mapped.unbind().into_any())),
        Err(_) => Ok(Some(response_class.clone_ref(py))),
    }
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
    add_optional(&kwargs, "strict_content_type", strict_content_type)?;
    Ok(kwargs)
}

#[pyclass(subclass)]
pub struct APIRouter {
    pub(crate) shadow_router: Py<PyAny>,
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
    pub deprecated: Option<bool>,
    #[pyo3(get)]
    pub include_in_schema: bool,
    #[pyo3(get)]
    pub generate_unique_id_function: Py<PyAny>,
    #[pyo3(get)]
    pub strict_content_type: bool,
}

impl APIRouter {
    pub(crate) fn from_shadow(
        py: Python<'_>,
        shadow_router: Py<PyAny>,
        prefix: String,
        tags: Option<Py<PyAny>>,
        dependencies: Option<Py<PyAny>>,
        default_response_class: Option<Py<PyAny>>,
        responses: Option<Py<PyAny>>,
        callbacks: Option<Py<PyAny>>,
        on_startup: Option<Py<PyAny>>,
        on_shutdown: Option<Py<PyAny>>,
        lifespan: Option<Py<PyAny>>,
        deprecated: Option<bool>,
        include_in_schema: bool,
        generate_unique_id_function: Option<Py<PyAny>>,
        strict_content_type: bool,
    ) -> PyResult<Self> {
        Ok(Self {
            shadow_router,
            prefix,
            tags: maybe_dict(py, tags),
            dependencies: maybe_dict(py, dependencies),
            default_response_class: default_response_class
                .unwrap_or(default_shadow_response_class(py)?),
            responses: maybe_dict(py, responses),
            callbacks: maybe_list(py, callbacks),
            on_startup: py_list_to_vec(py, on_startup.as_ref())?,
            on_shutdown: py_list_to_vec(py, on_shutdown.as_ref())?,
            lifespan,
            deprecated,
            include_in_schema,
            generate_unique_id_function: generate_unique_id_function
                .unwrap_or(default_generate_unique_id_function(py)?),
            strict_content_type,
        })
    }
}

#[pymethods]
impl APIRouter {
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
        strict_content_type=true,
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
        strict_content_type: bool,
    ) -> PyResult<Self> {
        let routing = ensure_fastapi_module(py, "fastapi.routing")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("prefix", &prefix)?;
        kwargs.set_item("redirect_slashes", redirect_slashes)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        kwargs.set_item("strict_content_type", strict_content_type)?;
        add_optional_py(&kwargs, "tags", tags.as_ref())?;
        add_optional_py(&kwargs, "dependencies", dependencies.as_ref())?;
        if let Some(default_response_class) =
            map_shadow_response_class(py, default_response_class.as_ref())?
        {
            kwargs.set_item("default_response_class", default_response_class.bind(py))?;
        }
        add_optional_py(&kwargs, "responses", responses.as_ref())?;
        add_optional_py(&kwargs, "callbacks", callbacks.as_ref())?;
        add_optional_py(&kwargs, "routes", routes.as_ref())?;
        add_optional_py(&kwargs, "default", default.as_ref())?;
        add_optional_py(
            &kwargs,
            "dependency_overrides_provider",
            dependency_overrides_provider.as_ref(),
        )?;
        add_optional_py(&kwargs, "route_class", route_class.as_ref())?;
        add_optional_py(&kwargs, "on_startup", on_startup.as_ref())?;
        add_optional_py(&kwargs, "on_shutdown", on_shutdown.as_ref())?;
        add_optional_py(&kwargs, "lifespan", lifespan.as_ref())?;
        add_optional(&kwargs, "deprecated", deprecated)?;
        add_optional_py(
            &kwargs,
            "generate_unique_id_function",
            generate_unique_id_function.as_ref(),
        )?;

        let shadow_router = routing
            .getattr("APIRouter")?
            .call((), Some(&kwargs))?
            .unbind();
        Self::from_shadow(
            py,
            shadow_router,
            prefix,
            tags,
            dependencies,
            default_response_class,
            responses,
            callbacks,
            on_startup,
            on_shutdown,
            lifespan,
            deprecated,
            include_in_schema,
            generate_unique_id_function,
            strict_content_type,
        )
    }

    #[getter]
    fn routes(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(self.shadow_router.bind(py).getattr("routes")?.unbind())
    }

    #[getter]
    fn dependency_overrides_provider(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(self
            .shadow_router
            .bind(py)
            .getattr("dependency_overrides_provider")?
            .unbind())
    }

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
        self.shadow_router.bind(py).call_method(
            "add_api_route",
            (path, endpoint.bind(py)),
            Some(&kwargs),
        )?;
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
            None,
        )?;
        Ok(self
            .shadow_router
            .bind(py)
            .call_method("api_route", (path,), Some(&kwargs))?
            .unbind())
    }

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
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "methods", methods)?;
        add_optional(&kwargs, "name", name)?;
        kwargs.set_item("include_in_schema", include_in_schema)?;
        self.shadow_router.bind(py).call_method(
            "add_route",
            (path, endpoint.bind(py)),
            Some(&kwargs),
        )?;
        Ok(())
    }

    #[pyo3(signature = (path, methods=None, name=None, include_in_schema=true))]
    fn route(
        &self,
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
        Ok(self
            .shadow_router
            .bind(py)
            .call_method("route", (path,), Some(&kwargs))?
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
        let kwargs = PyDict::new(py);
        add_optional(&kwargs, "name", name)?;
        add_optional_py(&kwargs, "dependencies", dependencies.as_ref())?;
        self.shadow_router.bind(py).call_method(
            "add_api_websocket_route",
            (path, endpoint.bind(py)),
            Some(&kwargs),
        )?;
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
            .shadow_router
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
            .shadow_router
            .bind(py)
            .call_method("websocket_route", (path,), Some(&kwargs))?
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
        let shadow_child = router.borrow().shadow_router.clone_ref(py);
        self.shadow_router.bind(py).call_method(
            "include_router",
            (shadow_child.bind(py),),
            Some(&kwargs),
        )?;
        Ok(())
    }

    fn on_event(&self, py: Python<'_>, event_type: String) -> PyResult<Py<PyAny>> {
        Ok(self
            .shadow_router
            .bind(py)
            .call_method1("on_event", (event_type,))?
            .unbind())
    }

    #[pyo3(signature = (path, app=None, name=None))]
    fn mount(
        &mut self,
        py: Python<'_>,
        path: String,
        app: Option<Py<PyAny>>,
        name: Option<String>,
    ) -> PyResult<()> {
        let kwargs = PyDict::new(py);
        add_optional_py(&kwargs, "app", app.as_ref())?;
        add_optional(&kwargs, "name", name)?;
        self.shadow_router
            .bind(py)
            .call_method("mount", (path,), Some(&kwargs))?;
        Ok(())
    }

    #[pyo3(signature = (name, **path_params))]
    fn url_path_for(
        &self,
        py: Python<'_>,
        name: String,
        path_params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<String> {
        let kwargs = path_params.cloned();
        self.shadow_router
            .bind(py)
            .call_method("url_path_for", (name,), kwargs.as_ref())?
            .extract()
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let shadow_router = self.shadow_router.clone_ref(py);
        let scope_obj = scope.clone_ref(py);
        let receive_obj = receive.clone_ref(py);
        let send_obj = send.clone_ref(py);
        future_into_py(py, async move {
            let awaitable = Python::attach(|py| {
                let result = shadow_router.bind(py).call1((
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
        Ok(self.shadow_router.bind(py).getattr(name)?.unbind())
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        self.shadow_router.bind(py).repr()?.extract()
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<APIRouter>()?;

    // Mark APIRouter as an async callable so that
    // inspect.iscoroutinefunction(router) returns True (ASGI3 detection).
    let coroutines = py.import("asyncio.coroutines")?;
    let sentinel = coroutines.getattr("_is_coroutine")?;
    let cls = m.getattr("APIRouter")?;
    cls.setattr("_is_coroutine", sentinel)?;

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
