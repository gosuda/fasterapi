use std::collections::{BTreeMap, BTreeSet};

use matchit::Router as MatchitRouter;
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyNone};
use pyo3_async_runtimes::tokio::{future_into_py, into_future};

const MOUNT_REST_PARAM: &str = "__mount_path";
const MAX_ROUTES: usize = 10_000;

#[pyclass(from_py_object)]
pub struct Route {
    #[pyo3(get)]
    pub path: String,
    #[pyo3(get)]
    pub endpoint: Py<PyAny>,
    #[pyo3(get)]
    pub methods: Option<Vec<String>>,
    #[pyo3(get)]
    pub name: Option<String>,
    converted_path: String,
}

impl Clone for Route {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            path: self.path.clone(),
            endpoint: self.endpoint.clone_ref(py),
            methods: self.methods.clone(),
            name: self.name.clone(),
            converted_path: self.converted_path.clone(),
        })
    }
}

#[pymethods]
impl Route {
    #[new]
    #[pyo3(signature = (path, endpoint, methods=None, name=None))]
    fn new(
        py: Python<'_>,
        path: &str,
        endpoint: Py<PyAny>,
        methods: Option<Vec<String>>,
        name: Option<String>,
    ) -> PyResult<Self> {
        let path = validate_route_path(path)?;
        let methods = normalize_methods(methods);
        Ok(Self {
            converted_path: convert_path(&path),
            path,
            endpoint: endpoint.clone_ref(py),
            methods,
            name: infer_name(py, &endpoint, name)?,
        })
    }

    fn __repr__(&self) -> String {
        format!(
            "Route(path={:?}, name={:?}, methods={:?})",
            self.path, self.name, self.methods
        )
    }
}

#[pyclass(from_py_object)]
pub struct WebSocketRoute {
    #[pyo3(get)]
    pub path: String,
    #[pyo3(get)]
    pub endpoint: Py<PyAny>,
    #[pyo3(get)]
    pub name: Option<String>,
    converted_path: String,
}

impl Clone for WebSocketRoute {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            path: self.path.clone(),
            endpoint: self.endpoint.clone_ref(py),
            name: self.name.clone(),
            converted_path: self.converted_path.clone(),
        })
    }
}

#[pymethods]
impl WebSocketRoute {
    #[new]
    #[pyo3(signature = (path, endpoint, name=None))]
    fn new(
        py: Python<'_>,
        path: &str,
        endpoint: Py<PyAny>,
        name: Option<String>,
    ) -> PyResult<Self> {
        let path = validate_route_path(path)?;
        Ok(Self {
            converted_path: convert_path(&path),
            path,
            endpoint: endpoint.clone_ref(py),
            name: infer_name(py, &endpoint, name)?,
        })
    }

    fn __repr__(&self) -> String {
        format!("WebSocketRoute(path={:?}, name={:?})", self.path, self.name)
    }
}

#[pyclass]
pub struct Mount {
    #[pyo3(get)]
    pub path: String,
    #[pyo3(get)]
    pub app: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub name: Option<String>,
    #[pyo3(get)]
    pub routes: Vec<Py<PyAny>>,
}

#[pymethods]
impl Mount {
    #[new]
    #[pyo3(signature = (path, app=None, name=None, routes=None))]
    fn new(
        py: Python<'_>,
        path: &str,
        app: Option<Py<PyAny>>,
        name: Option<String>,
        routes: Option<Vec<Py<PyAny>>>,
    ) -> PyResult<Self> {
        Ok(Self {
            path: normalize_mount_path(path)?,
            app: app.map(|value| value.clone_ref(py)),
            name,
            routes: routes.unwrap_or_default(),
        })
    }

    fn __repr__(&self) -> String {
        format!("Mount(path={:?}, name={:?})", self.path, self.name)
    }
}

struct RouteEntry {
    path: String,
    converted_path: String,
    endpoint: Py<PyAny>,
    methods: Option<Vec<String>>,
    name: Option<String>,
    is_websocket: bool,
    is_mount: bool,
}

impl Clone for RouteEntry {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            path: self.path.clone(),
            converted_path: self.converted_path.clone(),
            endpoint: self.endpoint.clone_ref(py),
            methods: self.methods.clone(),
            name: self.name.clone(),
            is_websocket: self.is_websocket,
            is_mount: self.is_mount,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MatchOutcome {
    Dispatch,
    MethodNotAllowed { allowed: Vec<String> },
    NotFound,
    Redirect { location: String },
    WebSocketClose,
}

struct ResolvedRoute {
    entry_index: Option<usize>,
    outcome: MatchOutcome,
    path_params: BTreeMap<String, String>,
    root_path: Option<String>,
    endpoint: Option<Py<PyAny>>,
}

impl Clone for ResolvedRoute {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            entry_index: self.entry_index,
            outcome: self.outcome.clone(),
            path_params: self.path_params.clone(),
            root_path: self.root_path.clone(),
            endpoint: self
                .endpoint
                .as_ref()
                .map(|endpoint| endpoint.clone_ref(py)),
        })
    }
}

#[pyclass]
pub struct Router {
    routes: Vec<RouteEntry>,
    redirect_slashes: bool,
    default_response: Option<Py<PyAny>>,
    route_objects: Vec<Py<PyAny>>,
    matcher: MatchitRouter<usize>,
}

#[pymethods]
impl Router {

    #[new]
    #[pyo3(signature = (*, redirect_slashes=true, default_response=None))]
    fn new(redirect_slashes: bool, default_response: Option<Py<PyAny>>) -> Self {
        Self {
            routes: Vec::new(),
            redirect_slashes,
            default_response,
            route_objects: Vec::new(),
            matcher: MatchitRouter::new(),
        }
    }

    #[pyo3(signature = (path, endpoint, methods=None, name=None))]
    fn add_route(
        &mut self,
        py: Python<'_>,
        path: &str,
        endpoint: Py<PyAny>,
        methods: Option<Vec<String>>,
        name: Option<String>,
    ) -> PyResult<()> {
        self.ensure_route_capacity()?;
        let route = Route::new(py, path, endpoint, methods, name)?;
        self.routes.push(RouteEntry {
            path: route.path.clone(),
            converted_path: route.converted_path.clone(),
            endpoint: route.endpoint.clone_ref(py),
            methods: route.methods.clone(),
            name: route.name.clone(),
            is_websocket: false,
            is_mount: false,
        });
        self.route_objects.push(Py::new(py, route)?.into_any());
        self.rebuild_matcher()
    }

    #[pyo3(signature = (path, endpoint, name=None))]
    fn add_websocket_route(
        &mut self,
        py: Python<'_>,
        path: &str,
        endpoint: Py<PyAny>,
        name: Option<String>,
    ) -> PyResult<()> {
        self.ensure_route_capacity()?;
        let route = WebSocketRoute::new(py, path, endpoint, name)?;
        self.routes.push(RouteEntry {
            path: route.path.clone(),
            converted_path: route.converted_path.clone(),
            endpoint: route.endpoint.clone_ref(py),
            methods: None,
            name: route.name.clone(),
            is_websocket: true,
            is_mount: false,
        });
        self.route_objects.push(Py::new(py, route)?.into_any());
        self.rebuild_matcher()
    }

    #[pyo3(signature = (path, app=None, name=None))]
    fn mount(
        &mut self,
        py: Python<'_>,
        path: &str,
        app: Option<Py<PyAny>>,
        name: Option<String>,
    ) -> PyResult<()> {
        self.ensure_route_capacity()?;
        let mount = Mount::new(py, path, app, name, None)?;
        let endpoint = mount.app.as_ref().map_or_else(
            || PyNone::get(py).to_owned().into_any().unbind(),
            |value| value.clone_ref(py),
        );
        self.routes.push(RouteEntry {
            path: mount.path.clone(),
            converted_path: mount.path.clone(),
            endpoint,
            methods: None,
            name: mount.name.clone(),
            is_websocket: false,
            is_mount: true,
        });
        self.route_objects.push(Py::new(py, mount)?.into_any());
        self.rebuild_matcher()
    }

    #[getter]
    fn routes(&self, py: Python<'_>) -> Vec<Py<PyAny>> {
        self.route_objects
            .iter()
            .map(|route| route.clone_ref(py))
            .collect()
    }

    #[pyo3(signature = (name, **path_params))]
    fn url_path_for(
        &self,
        name: &str,
        path_params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<String> {
        for entry in &self.routes {
            if entry.name.as_deref() == Some(name) {
                return render_path(&entry.path, path_params, entry.is_mount);
            }
        }
        Err(PyKeyError::new_err(format!("No route named {name:?}")))
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let routes = self.routes.clone();
        let redirect_slashes = self.redirect_slashes;
        let default_response = self
            .default_response
            .as_ref()
            .map(|value| value.clone_ref(py));
        let scope_obj = scope.clone_ref(py);
        let receive_obj = receive.clone_ref(py);
        let send_obj = send.clone_ref(py);

        future_into_py(py, async move {
            let resolved = Python::attach(|py| {
                let scope_dict = scope_obj.bind(py).cast::<PyDict>()?;
                resolve_scope_from_routes(
                    &routes,
                    redirect_slashes,
                    default_response.as_ref(),
                    scope_dict,
                )
            })?;
            execute_plan(scope_obj, receive_obj, send_obj, resolved).await?;
            Python::attach(|py| Ok(PyNone::get(py).to_owned().into_any().unbind()))
        })
    }
}

impl Router {
    fn rebuild_matcher(&mut self) -> PyResult<()> {
        self.matcher = build_matcher(&self.routes)?;
        Ok(())
    }

    #[allow(dead_code)]
    fn resolve_scope(&self, scope: &Bound<'_, PyDict>) -> PyResult<ResolvedRoute> {
        resolve_scope_with_matcher(
            &self.matcher,
            &self.routes,
            self.redirect_slashes,
            self.default_response.as_ref(),
            scope,
        )
    }

    fn ensure_route_capacity(&self) -> PyResult<()> {
        if self.routes.len() >= MAX_ROUTES {
            return Err(PyRuntimeError::new_err(format!(
                "Router supports at most {MAX_ROUTES} routes."
            )));
        }
        Ok(())
    }
}

fn validate_route_path(path: &str) -> PyResult<String> {
    if !path.starts_with('/') {
        return Err(PyValueError::new_err("Routed paths must start with '/'."));
    }
    Ok(path.to_owned())
}

fn normalize_mount_path(path: &str) -> PyResult<String> {
    if !path.is_empty() && !path.starts_with('/') {
        return Err(PyValueError::new_err(
            "Mount paths must be empty or start with '/'.",
        ));
    }
    if path.is_empty() || path == "/" {
        return Ok(path.to_owned());
    }
    Ok(path.trim_end_matches('/').to_owned())
}

fn normalize_methods(methods: Option<Vec<String>>) -> Option<Vec<String>> {
    let mut values = methods?;
    let mut normalized = BTreeSet::new();
    for method in values.drain(..) {
        normalized.insert(method.to_uppercase());
    }
    if normalized.contains("GET") {
        normalized.insert(String::from("HEAD"));
    }
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.into_iter().collect())
    }
}

fn infer_name(
    py: Python<'_>,
    endpoint: &Py<PyAny>,
    explicit: Option<String>,
) -> PyResult<Option<String>> {
    if explicit.is_some() {
        return Ok(explicit);
    }
    let bound = endpoint.bind(py);
    if let Ok(name) = bound.getattr("__name__") {
        if let Ok(name) = name.extract::<String>() {
            return Ok(Some(name));
        }
    }
    if let Ok(class_) = bound.getattr("__class__") {
        if let Ok(name) = class_.getattr("__name__") {
            if let Ok(name) = name.extract::<String>() {
                return Ok(Some(name));
            }
        }
    }
    Ok(None)
}

fn convert_path(path: &str) -> String {
    let mut converted = String::with_capacity(path.len());
    let mut chars = path.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '{' {
            converted.push(ch);
            continue;
        }

        let mut param = String::new();
        for next in chars.by_ref() {
            if next == '}' {
                break;
            }
            param.push(next);
        }

        let (name, kind) = param.split_once(':').unwrap_or((&param, ""));
        if kind == "path" {
            converted.push('{');
            converted.push('*');
            converted.push_str(name);
            converted.push('}');
        } else {
            converted.push('{');
            converted.push_str(name);
            converted.push('}');
        }
    }
    converted
}

fn extract_param_specs(path: &str) -> Vec<(String, Option<String>)> {
    let mut specs = Vec::new();
    let mut chars = path.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '{' {
            continue;
        }
        let mut param = String::new();
        for next in chars.by_ref() {
            if next == '}' {
                break;
            }
            param.push(next);
        }
        let (name, kind) = param
            .split_once(':')
            .map_or((param.as_str(), None), |(name, kind)| {
                (name, Some(kind.to_owned()))
            });
        specs.push((name.to_owned(), kind));
    }
    specs
}

fn render_path(
    path: &str,
    path_params: Option<&Bound<'_, PyDict>>,
    is_mount: bool,
) -> PyResult<String> {
    let params = path_params.ok_or_else(|| PyKeyError::new_err("Missing path parameters."))?;
    let expected = extract_param_specs(path);
    let expected_names: BTreeSet<&str> = expected.iter().map(|(name, _)| name.as_str()).collect();
    let seen_names: BTreeSet<String> = params
        .iter()
        .map(|(key, _)| key.extract::<String>())
        .collect::<PyResult<_>>()?;
    if expected_names.len() != seen_names.len()
        || expected_names
            .iter()
            .any(|name| !seen_names.contains(*name))
    {
        return Err(PyKeyError::new_err(
            "Path parameters do not match route definition.",
        ));
    }

    let mut rendered = path.to_owned();
    for (name, kind) in expected {
        let value = params
            .get_item(&name)?
            .ok_or_else(|| PyKeyError::new_err(format!("Missing path parameter {name:?}")))?;
        let mut text = value.str()?.to_str()?.to_owned();
        if is_mount && name == "path" {
            text = text.trim_start_matches('/').to_owned();
        }
        let placeholder = kind.as_deref().map_or_else(
            || format!("{{{name}}}"),
            |kind| format!("{{{name}:{kind}}}"),
        );
        rendered = rendered.replace(&placeholder, &text);
    }
    Ok(rendered)
}

fn build_matcher(routes: &[RouteEntry]) -> PyResult<MatchitRouter<usize>> {
    let mut matcher = MatchitRouter::new();
    for (index, entry) in routes.iter().enumerate() {
        if entry.is_mount {
            insert_match_route(&mut matcher, &mount_exact_pattern(&entry.path), index)?;
            insert_match_route(&mut matcher, &mount_prefix_pattern(&entry.path), index)?;
        } else {
            insert_match_route(&mut matcher, &entry.converted_path, index)?;
        }
    }
    Ok(matcher)
}

fn insert_match_route(
    matcher: &mut MatchitRouter<usize>,
    pattern: &str,
    index: usize,
) -> PyResult<()> {
    matcher.insert(pattern, index).map_err(|error| {
        PyValueError::new_err(format!("Invalid route pattern {pattern:?}: {error}"))
    })
}

fn mount_exact_pattern(path: &str) -> String {
    match path {
        "" | "/" => String::from("/"),
        value => value.to_owned(),
    }
}

fn mount_prefix_pattern(path: &str) -> String {
    match path {
        "" | "/" => format!("/{{*{MOUNT_REST_PARAM}}}"),
        value => format!("{value}/{{*{MOUNT_REST_PARAM}}}"),
    }
}

fn resolve_scope_from_routes(
    routes: &[RouteEntry],
    redirect_slashes: bool,
    default_response: Option<&Py<PyAny>>,
    scope: &Bound<'_, PyDict>,
) -> PyResult<ResolvedRoute> {
    let matcher = build_matcher(routes)?;
    resolve_scope_with_matcher(&matcher, routes, redirect_slashes, default_response, scope)
}

fn resolve_scope_with_matcher(
    matcher: &MatchitRouter<usize>,
    routes: &[RouteEntry],
    redirect_slashes: bool,
    default_response: Option<&Py<PyAny>>,
    scope: &Bound<'_, PyDict>,
) -> PyResult<ResolvedRoute> {
    let py = scope.py();
    let scope_type = scope_string(scope, "type")?;
    let route_path = get_route_path(scope)?;

    if let Ok(matched) = matcher.at(&route_path) {
        return resolve_match(
            scope,
            routes,
            &route_path,
            *matched.value,
            matched.params.iter().collect(),
        );
    }

    if scope_type == "http" && redirect_slashes && route_path != "/" {
        let alternate = if route_path.ends_with('/') {
            route_path.trim_end_matches('/').to_owned()
        } else {
            format!("{route_path}/")
        };
        if matcher.at(&alternate).is_ok() {
            return Ok(ResolvedRoute {
                entry_index: None,
                outcome: MatchOutcome::Redirect {
                    location: redirect_location(scope, &alternate)?,
                },
                path_params: BTreeMap::new(),
                root_path: None,
                endpoint: None,
            });
        }
    }

    if let Some(default_response) = default_response {
        return Ok(ResolvedRoute {
            entry_index: None,
            outcome: MatchOutcome::Dispatch,
            path_params: BTreeMap::new(),
            root_path: None,
            endpoint: Some(default_response.clone_ref(py)),
        });
    }

    let outcome = if scope_type == "websocket" {
        MatchOutcome::WebSocketClose
    } else {
        MatchOutcome::NotFound
    };
    Ok(ResolvedRoute {
        entry_index: None,
        outcome,
        path_params: BTreeMap::new(),
        root_path: None,
        endpoint: None,
    })
}

fn resolve_match(
    scope: &Bound<'_, PyDict>,
    routes: &[RouteEntry],
    route_path: &str,
    index: usize,
    params: Vec<(&str, &str)>,
) -> PyResult<ResolvedRoute> {
    let py = scope.py();
    let entry = routes
        .get(index)
        .ok_or_else(|| PyRuntimeError::new_err("Matched route index is out of bounds."))?;
    let scope_type = scope_string(scope, "type")?;
    let path_params = collect_path_params(params.iter().copied(), entry.is_mount);

    if entry.is_mount {
        if scope_type != "http" && scope_type != "websocket" {
            return Ok(ResolvedRoute {
                entry_index: Some(index),
                outcome: MatchOutcome::NotFound,
                path_params,
                root_path: None,
                endpoint: None,
            });
        }
        if entry.endpoint.is_none(py) {
            return Ok(ResolvedRoute {
                entry_index: Some(index),
                outcome: if scope_type == "websocket" {
                    MatchOutcome::WebSocketClose
                } else {
                    MatchOutcome::NotFound
                },
                path_params,
                root_path: None,
                endpoint: None,
            });
        }
        return Ok(ResolvedRoute {
            entry_index: Some(index),
            outcome: MatchOutcome::Dispatch,
            root_path: Some(join_root_path(
                scope
                    .get_item("root_path")?
                    .map(|value| value.extract::<String>())
                    .transpose()?
                    .unwrap_or_default(),
                &matched_mount_path(route_path, entry.path.as_str(), params.iter().copied()),
            )),
            path_params,
            endpoint: Some(entry.endpoint.clone_ref(py)),
        });
    }

    if entry.is_websocket {
        if scope_type != "websocket" {
            return Ok(ResolvedRoute {
                entry_index: Some(index),
                outcome: MatchOutcome::NotFound,
                path_params,
                root_path: None,
                endpoint: None,
            });
        }
        return Ok(ResolvedRoute {
            entry_index: Some(index),
            outcome: MatchOutcome::Dispatch,
            path_params,
            root_path: None,
            endpoint: Some(entry.endpoint.clone_ref(py)),
        });
    }

    if scope_type != "http" {
        return Ok(ResolvedRoute {
            entry_index: Some(index),
            outcome: MatchOutcome::NotFound,
            path_params,
            root_path: None,
            endpoint: None,
        });
    }

    let method = scope_string(scope, "method")?.to_uppercase();
    if let Some(allowed) = &entry.methods {
        if !allowed.iter().any(|candidate| candidate == &method) {
            return Ok(ResolvedRoute {
                entry_index: Some(index),
                outcome: MatchOutcome::MethodNotAllowed {
                    allowed: allowed.clone(),
                },
                path_params,
                root_path: None,
                endpoint: Some(entry.endpoint.clone_ref(py)),
            });
        }
    }

    Ok(ResolvedRoute {
        entry_index: Some(index),
        outcome: MatchOutcome::Dispatch,
        path_params,
        root_path: None,
        endpoint: Some(entry.endpoint.clone_ref(py)),
    })
}

fn collect_path_params<'a>(
    params: impl Iterator<Item = (&'a str, &'a str)>,
    is_mount: bool,
) -> BTreeMap<String, String> {
    let mut collected = BTreeMap::new();
    for (name, value) in params {
        if is_mount && name == MOUNT_REST_PARAM {
            continue;
        }
        collected.insert(name.to_owned(), value.to_owned());
    }
    collected
}

fn matched_mount_path<'a>(
    route_path: &str,
    mount_path: &str,
    params: impl Iterator<Item = (&'a str, &'a str)>,
) -> String {
    if route_path == mount_path || (mount_path.is_empty() && route_path == "/") {
        return mount_path.to_owned();
    }
    if let Some((_, rest)) = params
        .into_iter()
        .find(|(name, _)| *name == MOUNT_REST_PARAM)
    {
        if rest.is_empty() {
            return mount_path.to_owned();
        }
        let suffix = format!("/{rest}");
        if let Some(prefix) = route_path.strip_suffix(&suffix) {
            return prefix.to_owned();
        }
    }
    mount_path.to_owned()
}

fn join_root_path(existing_root: String, matched_path: &str) -> String {
    if matched_path.is_empty() || matched_path == "/" {
        return existing_root;
    }
    if existing_root.is_empty() {
        return matched_path.to_owned();
    }
    format!("{}{}", existing_root.trim_end_matches('/'), matched_path)
}

fn scope_string(scope: &Bound<'_, PyDict>, key: &str) -> PyResult<String> {
    scope
        .get_item(key)?
        .ok_or_else(|| PyKeyError::new_err(key.to_owned()))?
        .extract::<String>()
}

fn get_route_path(scope: &Bound<'_, PyDict>) -> PyResult<String> {
    let path = scope_string(scope, "path")?;
    let root_path = scope
        .get_item("root_path")?
        .map(|value| value.extract::<String>())
        .transpose()?
        .unwrap_or_default();
    if root_path.is_empty() || !path.starts_with(&root_path) {
        return Ok(path);
    }
    let stripped = &path[root_path.len()..];
    if stripped.is_empty() {
        Ok(String::from("/"))
    } else {
        Ok(stripped.to_owned())
    }
}

fn redirect_location(scope: &Bound<'_, PyDict>, alternate_path: &str) -> PyResult<String> {
    let root_path = scope
        .get_item("root_path")?
        .map(|value| value.extract::<String>())
        .transpose()?
        .unwrap_or_default();
    let query_string = scope
        .get_item("query_string")?
        .map(|value| value.extract::<Vec<u8>>())
        .transpose()?
        .unwrap_or_default();
    let mut location = format!("{root_path}{alternate_path}");
    if !query_string.is_empty() {
        location.push('?');
        location.push_str(&String::from_utf8_lossy(&query_string));
    }
    Ok(location)
}

async fn execute_plan(
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
    resolved: ResolvedRoute,
) -> PyResult<()> {
    match resolved.outcome {
        MatchOutcome::Dispatch => {
            let endpoint = resolved
                .endpoint
                .ok_or_else(|| PyRuntimeError::new_err("Dispatch plan missing endpoint."))?;
            let awaitable = Python::attach(|py| {
                let scope_dict = scope.bind(py).cast::<PyDict>()?;
                apply_scope_updates(
                    scope_dict,
                    &resolved.path_params,
                    resolved.root_path.as_deref(),
                    &endpoint,
                )?;
                let result = endpoint.bind(py).call1((
                    scope.clone_ref(py),
                    receive.clone_ref(py),
                    send.clone_ref(py),
                ))?;
                maybe_awaitable(py, result)
            })?;
            if let Some(awaitable) = awaitable {
                let _ = await_python(awaitable).await?;
            }
        }
        MatchOutcome::MethodNotAllowed { allowed } => {
            let allow = allowed.join(", ");
            send_plain_response(
                send,
                405,
                &[(&b"allow"[..], allow.as_bytes())],
                b"Method Not Allowed",
            )
            .await?;
        }
        MatchOutcome::NotFound => {
            send_plain_response(send, 404, &[], b"Not Found").await?;
        }
        MatchOutcome::Redirect { location } => {
            send_plain_response(send, 307, &[(&b"location"[..], location.as_bytes())], b"").await?;
        }
        MatchOutcome::WebSocketClose => {
            send_websocket_close(send).await?;
        }
    }
    Ok(())
}

fn apply_scope_updates(
    scope: &Bound<'_, PyDict>,
    path_params: &BTreeMap<String, String>,
    root_path: Option<&str>,
    endpoint: &Py<PyAny>,
) -> PyResult<()> {
    let py = scope.py();
    if !path_params.is_empty() {
        let merged = PyDict::new(py);
        if let Some(existing) = scope.get_item("path_params")? {
            let existing = existing.cast::<PyDict>()?;
            for (key, value) in existing.iter() {
                merged.set_item(key, value)?;
            }
        }
        for (key, value) in path_params {
            merged.set_item(key, value)?;
        }
        scope.set_item("path_params", merged)?;
    }
    if let Some(root_path) = root_path {
        scope.set_item("root_path", root_path)?;
    }
    scope.set_item("endpoint", endpoint.clone_ref(py))?;
    Ok(())
}

fn maybe_awaitable(py: Python<'_>, result: Bound<'_, PyAny>) -> PyResult<Option<Py<PyAny>>> {
    let inspect = py.import("inspect")?;
    let is_awaitable: bool = inspect.call_method1("isawaitable", (&result,))?.extract()?;
    if is_awaitable {
        Ok(Some(result.unbind()))
    } else {
        Ok(None)
    }
}

async fn await_python(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future = Python::attach(|py| into_future(awaitable.bind(py).clone()))?;
    future.await
}

async fn send_plain_response(
    send: Py<PyAny>,
    status: u16,
    headers: &[(&[u8], &[u8])],
    body: &[u8],
) -> PyResult<()> {
    let start = Python::attach(|py| -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", "http.response.start")?;
        message.set_item("status", status)?;
        let header_list = PyList::empty(py);
        for (name, value) in headers {
            header_list.append((PyBytes::new(py, name), PyBytes::new(py, value)))?;
        }
        message.set_item("headers", header_list)?;
        Ok(message.into_any().unbind())
    })?;
    let send_clone = Python::attach(|py| send.clone_ref(py));
    send_message(send_clone, start).await?;

    let body_message = Python::attach(|py| -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", "http.response.body")?;
        message.set_item("body", PyBytes::new(py, body))?;
        Ok(message.into_any().unbind())
    })?;
    send_message(send, body_message).await
}

async fn send_websocket_close(send: Py<PyAny>) -> PyResult<()> {
    let message = Python::attach(|py| -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", "websocket.close")?;
        message.set_item("code", 1000)?;
        Ok(message.into_any().unbind())
    })?;
    send_message(send, message).await
}

async fn send_message(send: Py<PyAny>, message: Py<PyAny>) -> PyResult<()> {
    let awaitable = Python::attach(|py| {
        let result = send.bind(py).call1((message,))?;
        maybe_awaitable(py, result)
    })?;
    if let Some(awaitable) = awaitable {
        let _ = await_python(awaitable).await?;
    }
    Ok(())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Route>()?;
    m.add_class::<WebSocketRoute>()?;
    m.add_class::<Mount>()?;
    m.add_class::<Router>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "testing")]
    use pyo3::types::PyDict;

    // ── convert_path ──────────────────────────────────────────────────

    #[test]
    fn convert_path_no_params() {
        assert_eq!(convert_path("/"), "/");
        assert_eq!(convert_path("/users"), "/users");
        assert_eq!(convert_path("/a/b/c"), "/a/b/c");
    }

    #[test]
    fn convert_path_simple_param_unchanged() {
        assert_eq!(convert_path("/items/{slug}"), "/items/{slug}");
        assert_eq!(convert_path("/{name}"), "/{name}");
    }

    #[test]
    fn convert_path_int_stripped() {
        assert_eq!(convert_path("/users/{id:int}"), "/users/{id}");
    }

    #[test]
    fn convert_path_float_stripped() {
        assert_eq!(convert_path("/scores/{value:float}"), "/scores/{value}");
    }

    #[test]
    fn convert_path_path_becomes_catchall() {
        assert_eq!(convert_path("/files/{rest:path}"), "/files/{*rest}");
    }

    #[test]
    fn convert_path_mixed_params() {
        assert_eq!(
            convert_path("/users/{user_id:int}/files/{path:path}"),
            "/users/{user_id}/files/{*path}"
        );
    }

    #[test]
    fn convert_path_multiple_typed_params() {
        assert_eq!(
            convert_path("/a/{x:int}/b/{y:float}/c/{z:path}"),
            "/a/{x}/b/{y}/c/{*z}"
        );
    }

    #[test]
    fn convert_path_empty_string() {
        assert_eq!(convert_path(""), "");
    }

    // ── extract_param_specs ────────────────────────────────────────────

    #[test]
    fn extract_param_specs_no_params() {
        assert!(extract_param_specs("/static/path").is_empty());
    }

    #[test]
    fn extract_param_specs_untyped() {
        let specs = extract_param_specs("/items/{item_id}");
        assert_eq!(specs, vec![("item_id".to_owned(), None)]);
    }

    #[test]
    fn extract_param_specs_typed() {
        let specs = extract_param_specs("/items/{item_id:int}");
        assert_eq!(specs, vec![("item_id".to_owned(), Some("int".to_owned()))]);
    }

    #[test]
    fn extract_param_specs_mixed() {
        let specs = extract_param_specs("/users/{uid:int}/files/{name}");
        assert_eq!(
            specs,
            vec![
                ("uid".to_owned(), Some("int".to_owned())),
                ("name".to_owned(), None),
            ]
        );
    }

    // ── validate_route_path ────────────────────────────────────────────

    #[test]
    fn validate_route_path_ok() {
        assert_eq!(validate_route_path("/hello").unwrap(), "/hello".to_owned());
        assert_eq!(validate_route_path("/").unwrap(), "/".to_owned());
        assert_eq!(validate_route_path("/a/b/c").unwrap(), "/a/b/c".to_owned());
    }

    // Error case needs Python for PyErr drop safety.
    #[test]
    #[cfg(feature = "testing")]
    fn validate_route_path_rejects_no_leading_slash() {
        Python::initialize();
        Python::attach(|_py| {
            assert!(validate_route_path("noslash").is_err());
            assert!(validate_route_path("").is_err());
        });
    }

    // ── normalize_mount_path ───────────────────────────────────────────

    #[test]
    fn normalize_mount_path_empty() {
        assert_eq!(normalize_mount_path("").unwrap(), "");
    }

    #[test]
    fn normalize_mount_path_root() {
        assert_eq!(normalize_mount_path("/").unwrap(), "/");
    }

    #[test]
    fn normalize_mount_path_strips_trailing_slash() {
        assert_eq!(normalize_mount_path("/api/").unwrap(), "/api");
        assert_eq!(normalize_mount_path("/api/v1/").unwrap(), "/api/v1");
    }

    #[test]
    fn normalize_mount_path_no_trailing_slash() {
        assert_eq!(normalize_mount_path("/api").unwrap(), "/api");
    }

    #[test]
    #[cfg(feature = "testing")]
    fn normalize_mount_path_rejects_no_leading_slash() {
        Python::initialize();
        Python::attach(|_py| {
            assert!(normalize_mount_path("bad").is_err());
            assert!(normalize_mount_path("no/slash").is_err());
        });
    }

    // ── normalize_methods ──────────────────────────────────────────────

    #[test]
    fn normalize_methods_none_returns_none() {
        assert!(normalize_methods(None).is_none());
    }

    #[test]
    fn normalize_methods_empty_vec_returns_none() {
        assert!(normalize_methods(Some(vec![])).is_none());
    }

    #[test]
    fn normalize_methods_uppercases() {
        let result = normalize_methods(Some(vec!["post".into()])).unwrap();
        assert_eq!(result, vec!["POST"]);
    }

    #[test]
    fn normalize_methods_get_adds_head() {
        let result = normalize_methods(Some(vec!["GET".into()])).unwrap();
        assert!(result.contains(&"GET".to_owned()));
        assert!(result.contains(&"HEAD".to_owned()));
    }

    #[test]
    fn normalize_methods_deduplicates() {
        let result =
            normalize_methods(Some(vec!["get".into(), "GET".into(), "post".into()])).unwrap();
        // BTreeSet deduplicates; result should be ["GET", "HEAD", "POST"]
        assert_eq!(result, vec!["GET", "HEAD", "POST"]);
    }

    #[test]
    fn normalize_methods_post_only_no_head() {
        let result = normalize_methods(Some(vec!["POST".into()])).unwrap();
        assert_eq!(result, vec!["POST"]);
        assert!(!result.contains(&"HEAD".to_owned()));
    }

    // ── mount_exact_pattern / mount_prefix_pattern ─────────────────────

    #[test]
    fn mount_exact_pattern_root() {
        assert_eq!(mount_exact_pattern(""), "/");
        assert_eq!(mount_exact_pattern("/"), "/");
    }

    #[test]
    fn mount_exact_pattern_non_root() {
        assert_eq!(mount_exact_pattern("/api"), "/api");
        assert_eq!(mount_exact_pattern("/api/v1"), "/api/v1");
    }

    #[test]
    fn mount_prefix_pattern_root() {
        assert_eq!(mount_prefix_pattern(""), "/{*__mount_path}");
        assert_eq!(mount_prefix_pattern("/"), "/{*__mount_path}");
    }

    #[test]
    fn mount_prefix_pattern_non_root() {
        assert_eq!(mount_prefix_pattern("/api"), "/api/{*__mount_path}");
    }

    // ── collect_path_params ────────────────────────────────────────────

    #[test]
    fn collect_path_params_basic() {
        let params = vec![("id", "42"), ("name", "alice")];
        let collected = collect_path_params(params.into_iter(), false);
        assert_eq!(collected.get("id").unwrap(), "42");
        assert_eq!(collected.get("name").unwrap(), "alice");
        assert_eq!(collected.len(), 2);
    }

    #[test]
    fn collect_path_params_mount_filters_rest() {
        let params = vec![("id", "42"), (MOUNT_REST_PARAM, "some/path")];
        let collected = collect_path_params(params.into_iter(), true);
        assert_eq!(collected.len(), 1);
        assert_eq!(collected.get("id").unwrap(), "42");
        assert!(!collected.contains_key(MOUNT_REST_PARAM));
    }

    #[test]
    fn collect_path_params_non_mount_keeps_rest() {
        let params = vec![(MOUNT_REST_PARAM, "leftover")];
        let collected = collect_path_params(params.into_iter(), false);
        assert_eq!(collected.len(), 1);
        assert!(collected.contains_key(MOUNT_REST_PARAM));
    }

    #[test]
    fn collect_path_params_empty() {
        let collected = collect_path_params(std::iter::empty(), false);
        assert!(collected.is_empty());
    }

    // ── matched_mount_path ─────────────────────────────────────────────

    #[test]
    fn matched_mount_path_exact() {
        // route_path == mount_path → returns mount_path
        let result = matched_mount_path("/api", "/api", std::iter::empty());
        assert_eq!(result, "/api");
    }

    #[test]
    fn matched_mount_path_root_mount() {
        // mount "" with route_path "/" → returns ""
        let result = matched_mount_path("/", "", std::iter::empty());
        assert_eq!(result, "");
    }

    #[test]
    fn matched_mount_path_with_rest_param() {
        let params = vec![(MOUNT_REST_PARAM, "items/1")];
        let result = matched_mount_path("/api/items/1", "/api", params.into_iter());
        assert_eq!(result, "/api");
    }

    #[test]
    fn matched_mount_path_rest_empty() {
        let params = vec![(MOUNT_REST_PARAM, "")];
        let result = matched_mount_path("/api", "/api", params.into_iter());
        assert_eq!(result, "/api");
    }

    // ── join_root_path ─────────────────────────────────────────────────

    #[test]
    fn join_root_path_empty_matched() {
        assert_eq!(join_root_path(String::new(), ""), "");
        assert_eq!(join_root_path(String::new(), "/"), "");
    }

    #[test]
    fn join_root_path_empty_existing() {
        assert_eq!(join_root_path(String::new(), "/api"), "/api");
    }

    #[test]
    fn join_root_path_both_present() {
        assert_eq!(join_root_path("/v1".to_owned(), "/api"), "/v1/api");
    }

    #[test]
    fn join_root_path_trims_trailing_slash() {
        assert_eq!(join_root_path("/v1/".to_owned(), "/api"), "/v1/api");
    }

    // ── build_matcher + matchit matching ───────────────────────────────
    // Validates that convert_path output is compatible with matchit.

    #[test]
    fn matchit_matches_converted_simple_param() {
        let mut router = MatchitRouter::new();
        let pattern = convert_path("/items/{item_id}");
        router.insert(&pattern, 0).unwrap();
        let matched = router.at("/items/foo").unwrap();
        assert_eq!(*matched.value, 0);
        assert_eq!(matched.params.get("item_id"), Some("foo"));
    }

    #[test]
    fn matchit_matches_converted_int_param() {
        let mut router = MatchitRouter::new();
        let pattern = convert_path("/users/{uid:int}");
        router.insert(&pattern, 0).unwrap();
        // matchit does not enforce types; it matches the segment as a string.
        let matched = router.at("/users/42").unwrap();
        assert_eq!(matched.params.get("uid"), Some("42"));
        // Non-numeric also matches at the routing level (validation happens later).
        assert!(router.at("/users/abc").is_ok());
    }

    #[test]
    fn matchit_matches_converted_path_param() {
        let mut router = MatchitRouter::new();
        let pattern = convert_path("/files/{rest:path}");
        router.insert(&pattern, 0).unwrap();
        let matched = router.at("/files/a/b/c").unwrap();
        assert_eq!(matched.params.get("rest"), Some("a/b/c"));
    }

    #[test]
    fn matchit_no_match_returns_err() {
        let mut router = MatchitRouter::new();
        router.insert("/items/{id}", 0).unwrap();
        assert!(router.at("/nonexistent").is_err());
        assert!(router.at("/items/").is_err());
    }

    #[test]
    fn matchit_mount_patterns() {
        let mut router = MatchitRouter::new();
        let exact = mount_exact_pattern("/api");
        let prefix = mount_prefix_pattern("/api");
        router.insert(&exact, 0).unwrap();
        router.insert(&prefix, 1).unwrap();

        // Exact mount path matches index 0.
        let matched = router.at("/api").unwrap();
        assert_eq!(*matched.value, 0);

        // Subpath matches the prefix pattern (index 1).
        let matched = router.at("/api/items").unwrap();
        assert_eq!(*matched.value, 1);
        assert_eq!(matched.params.get(MOUNT_REST_PARAM), Some("items"));
    }

    // ── MatchOutcome equality (sanity) ─────────────────────────────────

    #[test]
    fn match_outcome_variants_eq() {
        assert_eq!(MatchOutcome::Dispatch, MatchOutcome::Dispatch);
        assert_eq!(MatchOutcome::NotFound, MatchOutcome::NotFound);
        assert_ne!(MatchOutcome::Dispatch, MatchOutcome::NotFound);
        assert_eq!(
            MatchOutcome::Redirect {
                location: "/foo".into()
            },
            MatchOutcome::Redirect {
                location: "/foo".into()
            }
        );
        assert_eq!(
            MatchOutcome::MethodNotAllowed {
                allowed: vec!["GET".into()]
            },
            MatchOutcome::MethodNotAllowed {
                allowed: vec!["GET".into()]
            }
        );
    }

    // ── Additional pure Rust edge-case tests ──────────────────────────

    #[test]
    fn convert_path_str_type_stripped() {
        assert_eq!(convert_path("/items/{name:str}"), "/items/{name}");
    }

    #[test]
    fn convert_path_consecutive_typed_params() {
        assert_eq!(convert_path("/{a:int}/{b:float}"), "/{a}/{b}");
    }

    #[test]
    fn extract_param_specs_path_type() {
        let specs = extract_param_specs("/files/{fp:path}");
        assert_eq!(specs, vec![("fp".to_owned(), Some("path".to_owned()))]);
    }

    #[test]
    fn extract_param_specs_multiple_untyped() {
        let specs = extract_param_specs("/{a}/{b}/{c}");
        assert_eq!(specs.len(), 3);
        for (_, kind) in &specs {
            assert!(kind.is_none());
        }
    }

    #[test]
    fn normalize_methods_mixed_case_all_dedup() {
        let result =
            normalize_methods(Some(vec!["Get".into(), "get".into(), "GET".into()])).unwrap();
        assert_eq!(result, vec!["GET", "HEAD"]);
    }

    #[test]
    fn normalize_methods_head_not_duplicated() {
        let result = normalize_methods(Some(vec!["GET".into(), "HEAD".into()])).unwrap();
        assert_eq!(result, vec!["GET", "HEAD"]);
    }

    #[test]
    fn collect_path_params_values_pass_through() {
        let params = vec![("q", "hello%20world")];
        let collected = collect_path_params(params.into_iter(), false);
        assert_eq!(collected.get("q").unwrap(), "hello%20world");
    }

    #[test]
    fn matched_mount_path_deep_rest() {
        let params = vec![(MOUNT_REST_PARAM, "a/b/c")];
        let result = matched_mount_path("/api/a/b/c", "/api", params.into_iter());
        assert_eq!(result, "/api");
    }

    #[test]
    fn join_root_path_nested() {
        assert_eq!(join_root_path("/v1/api".to_owned(), "/sub"), "/v1/api/sub");
    }

    #[test]
    fn matchit_catches_all_deeply_nested_segments() {
        let mut router = MatchitRouter::new();
        let pattern = convert_path("/files/{rest:path}");
        router.insert(&pattern, 0).unwrap();
        let matched = router.at("/files/a/b/c/d").unwrap();
        assert_eq!(matched.params.get("rest"), Some("a/b/c/d"));
    }

    #[test]
    fn mount_exact_pattern_deep() {
        assert_eq!(mount_exact_pattern("/a/b/c"), "/a/b/c");
    }

    #[test]
    fn mount_prefix_pattern_deep() {
        assert_eq!(mount_prefix_pattern("/a/b/c"), "/a/b/c/{*__mount_path}");
    }

    #[test]
    fn convert_path_unknown_type_stripped() {
        // Any type annotation that isn't "path" gets stripped
        assert_eq!(convert_path("/items/{id:uuid}"), "/items/{id}");
    }

    // ── Python-backed Router tests ─────────────────────────────────────
    // Require `cargo test --features testing --lib`.

    #[test]
    #[cfg(feature = "testing")]
    fn router_url_path_for_replaces_named_params() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/users/{user_id:int}",
                    endpoint.clone_ref(py),
                    None,
                    Some("user-detail".into()),
                )
                .unwrap();

            let params = PyDict::new(py);
            params.set_item("user_id", 42).unwrap();
            let path = router.url_path_for("user-detail", Some(&params)).unwrap();
            assert_eq!(path, "/users/42");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_url_path_for_unknown_name_errors() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/items/{id}", endpoint, None, Some("item".into()))
                .unwrap();
            assert!(router.url_path_for("nonexistent", None).is_err());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_url_path_for_multiple_params() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/users/{uid:int}/posts/{pid}",
                    endpoint,
                    None,
                    Some("user-post".into()),
                )
                .unwrap();

            let params = PyDict::new(py);
            params.set_item("uid", 5).unwrap();
            params.set_item("pid", "hello").unwrap();
            let path = router.url_path_for("user-post", Some(&params)).unwrap();
            assert_eq!(path, "/users/5/posts/hello");
        });
    }

    /// Helper: create a scope dict with type, path, method.
    #[cfg(feature = "testing")]
    fn make_http_scope<'py>(py: Python<'py>, path: &str, method: &str) -> Bound<'py, PyDict> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http").unwrap();
        scope.set_item("path", path).unwrap();
        scope.set_item("method", method).unwrap();
        scope
    }

    /// Helper: create a websocket scope dict.
    #[cfg(feature = "testing")]
    fn make_ws_scope<'py>(py: Python<'py>, path: &str) -> Bound<'py, PyDict> {
        let scope = PyDict::new(py);
        scope.set_item("type", "websocket").unwrap();
        scope.set_item("path", path).unwrap();
        scope
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_resolves_exact_match_dispatch() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/hello", endpoint, None, Some("hello".into()))
                .unwrap();

            let scope = make_http_scope(py, "/hello", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert!(resolved.path_params.is_empty());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_resolves_param_extraction() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/items/{item_id}",
                    endpoint,
                    Some(vec!["GET".into()]),
                    Some("item".into()),
                )
                .unwrap();

            let scope = make_http_scope(py, "/items/abc", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert_eq!(resolved.path_params.get("item_id"), Some(&"abc".to_owned()));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_resolves_not_found() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/items", endpoint, None, None)
                .unwrap();

            let scope = make_http_scope(py, "/nonexistent", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_resolves_method_not_allowed() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/items/{item_id}",
                    endpoint,
                    Some(vec!["GET".into()]),
                    Some("item".into()),
                )
                .unwrap();

            let scope = make_http_scope(py, "/items/abc", "POST");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert!(matches!(
                resolved.outcome,
                MatchOutcome::MethodNotAllowed { .. }
            ));
            // Still extracts path params even on method mismatch.
            assert_eq!(resolved.path_params.get("item_id"), Some(&"abc".to_owned()));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_method_not_allowed_includes_allowed_methods() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/data",
                    endpoint,
                    Some(vec!["GET".into(), "POST".into()]),
                    None,
                )
                .unwrap();

            let scope = make_http_scope(py, "/data", "DELETE");
            let resolved = router.resolve_scope(&scope).unwrap();
            if let MatchOutcome::MethodNotAllowed { allowed } = &resolved.outcome {
                assert!(allowed.contains(&"GET".to_owned()));
                assert!(allowed.contains(&"HEAD".to_owned())); // GET implies HEAD
                assert!(allowed.contains(&"POST".to_owned()));
            } else {
                panic!("expected MethodNotAllowed, got {:?}", resolved.outcome);
            }
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_no_methods_filter_accepts_any() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            // methods=None means all HTTP methods accepted.
            router.add_route(py, "/open", endpoint, None, None).unwrap();

            for method in &["GET", "POST", "PUT", "DELETE", "PATCH"] {
                let scope = make_http_scope(py, "/open", method);
                let resolved = router.resolve_scope(&scope).unwrap();
                assert_eq!(
                    resolved.outcome,
                    MatchOutcome::Dispatch,
                    "method {method} should dispatch"
                );
            }
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_redirect_slashes_adds_trailing() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None); // redirect_slashes=true
            router
                .add_route(py, "/hello/", endpoint, None, None)
                .unwrap();

            // Request without trailing slash → redirect.
            let scope = make_http_scope(py, "/hello", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert!(matches!(resolved.outcome, MatchOutcome::Redirect { .. }));
            if let MatchOutcome::Redirect { location } = &resolved.outcome {
                assert_eq!(location, "/hello/");
            }
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_redirect_slashes_strips_trailing() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/hello", endpoint, None, None)
                .unwrap();

            // Request with trailing slash → redirect to without.
            let scope = make_http_scope(py, "/hello/", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert!(matches!(resolved.outcome, MatchOutcome::Redirect { .. }));
            if let MatchOutcome::Redirect { location } = &resolved.outcome {
                assert_eq!(location, "/hello");
            }
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_redirect_slashes_disabled_returns_not_found() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(false, None); // redirect_slashes=false
            router
                .add_route(py, "/hello/", endpoint, None, None)
                .unwrap();

            let scope = make_http_scope(py, "/hello", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_redirect_does_not_apply_to_root() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router.add_route(py, "/a", endpoint, None, None).unwrap();

            // "/" should not redirect (special-cased).
            let scope = make_http_scope(py, "/", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_redirect_preserves_query_string() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/hello/", endpoint, None, None)
                .unwrap();

            let scope = make_http_scope(py, "/hello", "GET");
            scope
                .set_item("query_string", PyBytes::new(py, b"q=test"))
                .unwrap();
            let resolved = router.resolve_scope(&scope).unwrap();
            if let MatchOutcome::Redirect { location } = &resolved.outcome {
                assert_eq!(location, "/hello/?q=test");
            } else {
                panic!("expected redirect");
            }
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_multiple_routes_dispatch_correct_one() {
        Python::initialize();
        Python::attach(|py| {
            let ep1 = PyNone::get(py).to_owned().into_any().unbind();
            let ep2 = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/users", ep1, None, Some("users".into()))
                .unwrap();
            router
                .add_route(py, "/items/{item_id}", ep2, None, Some("items".into()))
                .unwrap();

            // Match first route.
            let scope = make_http_scope(py, "/users", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert!(resolved.path_params.is_empty());
            assert_eq!(resolved.entry_index, Some(0));

            // Match second route.
            let scope = make_http_scope(py, "/items/42", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert_eq!(resolved.path_params.get("item_id"), Some(&"42".to_owned()));
            assert_eq!(resolved.entry_index, Some(1));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_websocket_route_dispatch() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_websocket_route(py, "/ws/{room}", endpoint, Some("ws-room".into()))
                .unwrap();

            // WebSocket scope type → dispatch.
            let scope = make_ws_scope(py, "/ws/lobby");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert_eq!(resolved.path_params.get("room"), Some(&"lobby".to_owned()));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_websocket_route_http_scope_not_found() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_websocket_route(py, "/ws", endpoint, None)
                .unwrap();

            // HTTP scope hitting a websocket route → NotFound.
            let scope = make_http_scope(py, "/ws", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_websocket_no_match_closes() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/http-only", endpoint, None, None)
                .unwrap();

            // WebSocket scope with no matching ws route → close.
            let scope = make_ws_scope(py, "/nonexistent");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::WebSocketClose);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_mount_dispatch() {
        Python::initialize();
        Python::attach(|py| {
            // Create a trivial callable (lambda) as the mounted app.
            let app = py
                .eval(pyo3::ffi::c_str!("lambda *a: None"), None, None)
                .unwrap()
                .unbind();
            let mut router = Router::new(true, None);
            router
                .mount(py, "/api", Some(app), Some("api".into()))
                .unwrap();

            let scope = make_http_scope(py, "/api/items/1", "GET");
            scope.set_item("root_path", "").unwrap();
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
            assert_eq!(resolved.root_path.as_deref(), Some("/api"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_mount_exact_path() {
        Python::initialize();
        Python::attach(|py| {
            let app = py
                .eval(pyo3::ffi::c_str!("lambda *a: None"), None, None)
                .unwrap()
                .unbind();
            let mut router = Router::new(true, None);
            router
                .mount(py, "/api", Some(app), Some("api".into()))
                .unwrap();

            // Exact mount path also dispatches.
            let scope = make_http_scope(py, "/api", "GET");
            scope.set_item("root_path", "").unwrap();
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_mount_without_app_returns_not_found() {
        Python::initialize();
        Python::attach(|py| {
            let mut router = Router::new(true, None);
            // Mount with no app (app=None) → NotFound.
            router.mount(py, "/static", None, None).unwrap();

            let scope = make_http_scope(py, "/static/file.txt", "GET");
            scope.set_item("root_path", "").unwrap();
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_root_path_stripping() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(py, "/items", endpoint, None, None)
                .unwrap();

            // When root_path is set, path is stripped before matching.
            let scope = make_http_scope(py, "/v1/items", "GET");
            scope.set_item("root_path", "/v1").unwrap();
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::Dispatch);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn router_empty_has_no_routes() {
        Python::initialize();
        Python::attach(|py| {
            let router = Router::new(true, None);
            let scope = make_http_scope(py, "/anything", "GET");
            let resolved = router.resolve_scope(&scope).unwrap();
            assert_eq!(resolved.outcome, MatchOutcome::NotFound);
        });
    }

    #[test]
    fn router_rejects_more_than_max_routes() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router.routes = (0..MAX_ROUTES)
                .map(|index| RouteEntry {
                    path: format!("/route-{index}"),
                    converted_path: format!("/route-{index}"),
                    endpoint: endpoint.clone_ref(py),
                    methods: None,
                    name: None,
                    is_websocket: false,
                    is_mount: false,
                })
                .collect();

            let err = router
                .add_route(py, "/overflow", endpoint, None, Some("overflow".into()))
                .unwrap_err();
            assert!(err.is_instance_of::<PyRuntimeError>(py));
            assert!(err.to_string().contains(&MAX_ROUTES.to_string()));
        });
    }
}
