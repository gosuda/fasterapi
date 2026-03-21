use std::collections::{BTreeMap, BTreeSet};

use matchit::Router as MatchitRouter;
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyNone};
use pyo3_async_runtimes::tokio::{future_into_py, into_future};

const MOUNT_REST_PARAM: &str = "__mount_path";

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

    #[test]
    fn convert_path_handles_starlette_converters() {
        assert_eq!(
            convert_path("/users/{user_id:int}/files/{path:path}"),
            "/users/{user_id}/files/{*path}"
        );
        assert_eq!(convert_path("/scores/{value:float}"), "/scores/{value}");
        assert_eq!(convert_path("/items/{slug}"), "/items/{slug}");
    }

    // Python-backed routing tests require `cargo test --features testing --lib`.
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
    fn router_resolves_method_mismatch_as_partial() {
        Python::initialize();
        Python::attach(|py| {
            let endpoint = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .add_route(
                    py,
                    "/items/{item_id}",
                    endpoint.clone_ref(py),
                    Some(vec!["GET".into()]),
                    Some("item".into()),
                )
                .unwrap();

            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            scope.set_item("path", "/items/abc").unwrap();
            scope.set_item("method", "POST").unwrap();

            let resolved = router.resolve_scope(&scope).unwrap();
            assert!(matches!(
                resolved.outcome,
                MatchOutcome::MethodNotAllowed { .. }
            ));
            assert_eq!(
                resolved.path_params.get("item_id"),
                Some(&"abc".to_string())
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires end-to-end ASGI mount integration coverage"]
    fn router_resolves_mount_root_path() {
        Python::initialize();
        Python::attach(|py| {
            let app = PyNone::get(py).to_owned().into_any().unbind();
            let mut router = Router::new(true, None);
            router
                .mount(py, "/api", Some(app), Some("api".into()))
                .unwrap();

            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            scope.set_item("path", "/api/items/1").unwrap();
            scope.set_item("method", "GET").unwrap();
            scope.set_item("root_path", "").unwrap();

            let resolved = router.resolve_scope(&scope).unwrap();
            assert!(matches!(resolved.outcome, MatchOutcome::Dispatch));
            assert_eq!(resolved.root_path.as_deref(), Some("/api"));
        });
    }
}
