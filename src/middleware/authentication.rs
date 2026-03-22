use super::{call_asgi_app, scope_headers, scope_type};
use cookie::Cookie;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule, PyTuple};

#[pyclass(subclass)]
pub struct AuthenticationMiddleware {
    app: Py<PyAny>,
    backend: Py<PyAny>,
}

#[pyclass]
pub struct AuthCredentials {
    #[pyo3(get)]
    pub scopes: Vec<String>,
}

#[pyclass]
pub struct UnauthenticatedUser {}

#[pyclass(subclass)]
pub struct SimpleUser {
    #[pyo3(get)]
    pub username: String,
}

#[pymethods]
impl AuthCredentials {
    #[new]
    #[pyo3(signature = (scopes=None))]
    fn new(scopes: Option<Vec<String>>) -> Self {
        Self {
            scopes: scopes.unwrap_or_default(),
        }
    }

    fn __contains__(&self, scope: &str) -> bool {
        self.scopes.iter().any(|candidate| candidate == scope)
    }

    fn has_scopes(&self, scopes: Vec<String>) -> bool {
        scopes.iter().all(|scope| self.scopes.contains(scope))
    }

    fn __repr__(&self) -> String {
        format!("AuthCredentials({:?})", self.scopes)
    }
}

#[pymethods]
impl UnauthenticatedUser {
    #[new]
    fn new() -> Self {
        Self {}
    }

    #[getter]
    fn is_authenticated(&self) -> bool {
        false
    }

    #[getter]
    fn display_name(&self) -> &'static str {
        ""
    }

    #[getter]
    fn identity(&self) -> &'static str {
        ""
    }

    fn __repr__(&self) -> &'static str {
        "UnauthenticatedUser()"
    }
}

#[pymethods]
impl SimpleUser {
    #[new]
    fn new(username: String) -> Self {
        Self { username }
    }

    #[getter]
    fn is_authenticated(&self) -> bool {
        true
    }

    #[getter]
    fn display_name(&self) -> String {
        self.username.clone()
    }

    #[getter]
    fn identity(&self) -> String {
        self.username.clone()
    }

    fn __repr__(&self) -> String {
        format!("SimpleUser(username={:?})", self.username)
    }
}

#[pymethods]
impl AuthenticationMiddleware {
    #[new]
    fn new(app: Py<PyAny>, backend: Py<PyAny>) -> Self {
        Self { app, backend }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let backend = self.backend.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let scope_kind = Python::attach(|py| scope_type(py, &scope))?;
            if !matches!(scope_kind.as_str(), "http" | "websocket") {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let connection = Python::attach(|py| build_connection(py, &scope))?;
            let authenticate_result = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(backend
                    .bind(py)
                    .call_method1("authenticate", (connection.bind(py),))?
                    .unbind())
            })?;
            let auth_result = await_python_value(authenticate_result).await?;

            Python::attach(|py| -> PyResult<()> {
                let scope_dict = scope.bind(py).cast::<PyDict>()?;
                if auth_result.bind(py).is_none() {
                    let auth = Py::new(py, AuthCredentials::new(None))?;
                    let user = Py::new(py, UnauthenticatedUser::new())?;
                    scope_dict.set_item("auth", auth.bind(py))?;
                    scope_dict.set_item("user", user.bind(py))?;
                } else {
                    let tuple = auth_result.bind(py).cast::<PyTuple>()?;
                    if tuple.len() != 2 {
                        return Err(pyo3::exceptions::PyRuntimeError::new_err(
                            "Authentication backend must return (auth, user) or None",
                        ));
                    }
                    scope_dict.set_item("auth", tuple.get_item(0)?)?;
                    scope_dict.set_item("user", tuple.get_item(1)?)?;
                }
                Ok(())
            })?;

            call_asgi_app(&app, scope, receive, send).await
        })
    }
}

fn build_connection(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<Py<PyAny>> {
    let types = py.import("types")?;
    let kwargs = PyDict::new(py);
    let headers = PyDict::new(py);
    let cookies = PyDict::new(py);
    for (name, value) in scope_headers(py, scope)? {
        let header_name = String::from_utf8_lossy(&name).into_owned();
        let header_value = String::from_utf8_lossy(&value).into_owned();
        headers.set_item(&header_name, &header_value)?;
        if header_name.eq_ignore_ascii_case("cookie") {
            for cookie in Cookie::split_parse(header_value.as_str()).flatten() {
                cookies.set_item(cookie.name(), cookie.value())?;
            }
        }
    }
    kwargs.set_item("scope", scope.bind(py))?;
    kwargs.set_item("headers", headers)?;
    kwargs.set_item("cookies", cookies)?;
    Ok(types
        .getattr("SimpleNamespace")?
        .call((), Some(&kwargs))?
        .unbind())
}

async fn await_python_value(result: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let is_awaitable = Python::attach(|py| -> PyResult<bool> {
        let inspect = py.import("inspect")?;
        inspect
            .call_method1("isawaitable", (&result.bind(py),))?
            .extract()
    })?;
    if is_awaitable {
        let future =
            Python::attach(|py| pyo3_async_runtimes::tokio::into_future(result.bind(py).clone()))?;
        future.await
    } else {
        Ok(result)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<AuthenticationMiddleware>()?;
    m.add_class::<AuthCredentials>()?;
    m.add_class::<UnauthenticatedUser>()?;
    m.add_class::<SimpleUser>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyBytes, PyDict, PyList};

    fn exec(py: Python<'_>, globals: &Bound<'_, PyDict>, code: &str) {
        py.import("builtins")
            .unwrap()
            .call_method1("exec", (code, globals))
            .unwrap();
    }

    fn run_awaitable(py: Python<'_>, awaitable: &Bound<'_, PyAny>) {
        py.import("asyncio")
            .unwrap()
            .call_method1("run", (awaitable,))
            .unwrap();
    }

    fn run_in_event_loop(
        py: Python<'_>,
        globals: &Bound<'_, PyDict>,
        middleware: &Bound<'_, PyAny>,
        scope: Py<PyAny>,
    ) {
        exec(
            py,
            globals,
            r"
async def invoke(middleware, scope, receive, send):
    await middleware(scope, receive, send)
",
        );

        let invoke = globals.get_item("invoke").unwrap().unwrap();
        let awaitable = invoke
            .call1((
                middleware,
                scope,
                globals.get_item("receive").unwrap().unwrap(),
                globals.get_item("send").unwrap().unwrap(),
            ))
            .unwrap();
        run_awaitable(py, &awaitable);
    }

    fn http_scope(py: Python<'_>, headers: Vec<(Vec<u8>, Vec<u8>)>) -> Bound<'_, PyDict> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http").unwrap();
        scope.set_item("method", "GET").unwrap();
        scope.set_item("path", "/").unwrap();
        scope.set_item("headers", headers).unwrap();
        scope
            .set_item("query_string", PyBytes::new(py, b""))
            .unwrap();
        scope
    }

    fn receive_and_send<'py>(py: Python<'py>, globals: &Bound<'py, PyDict>) {
        globals.set_item("messages", PyList::empty(py)).unwrap();
        exec(
            py,
            globals,
            r#"
async def receive():
    return {"type": "http.request", "body": b"", "more_body": False}

async def send(message):
    copied = dict(message)
    if "headers" in copied:
        copied["headers"] = list(copied["headers"])
    messages.append(copied)
"#,
        );
    }

    fn body_text(messages: &Bound<'_, PyList>) -> String {
        let body = messages
            .get_item(1)
            .unwrap()
            .get_item("body")
            .unwrap()
            .extract::<Vec<u8>>()
            .unwrap();
        String::from_utf8(body).unwrap()
    }

    fn messages_list<'py>(globals: &Bound<'py, PyDict>) -> Bound<'py, PyList> {
        let messages = globals.get_item("messages").unwrap().unwrap();
        messages.cast::<PyList>().unwrap().clone()
    }

    #[test]
    fn auth_credentials_support_membership_checks() {
        let credentials = AuthCredentials::new(Some(vec!["authenticated".into(), "admin".into()]));
        assert!(credentials.__contains__("admin"));
        assert!(!credentials.__contains__("missing"));
    }

    #[test]
    fn auth_credentials_support_multiple_scope_checks() {
        let credentials = AuthCredentials::new(Some(vec!["authenticated".into(), "admin".into()]));
        assert!(credentials.has_scopes(vec!["authenticated".into(), "admin".into()]));
        assert!(!credentials.has_scopes(vec!["authenticated".into(), "staff".into()]));
    }

    #[test]
    fn simple_user_reports_identity() {
        let user = SimpleUser::new("alice".into());
        assert!(user.is_authenticated());
        assert_eq!(user.display_name(), "alice");
        assert_eq!(user.identity(), "alice");
    }

    #[test]
    fn unauthenticated_user_reports_anonymous_identity() {
        let user = UnauthenticatedUser::new();
        assert!(!user.is_authenticated());
        assert_eq!(user.display_name(), "");
        assert_eq!(user.identity(), "");
    }

    #[test]
    #[cfg(feature = "testing")]
    fn authentication_middleware_sets_scope_auth_and_user() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "AuthCredentials",
                    middleware_mod.getattr("AuthCredentials").unwrap(),
                )
                .unwrap();
            globals
                .set_item("SimpleUser", middleware_mod.getattr("SimpleUser").unwrap())
                .unwrap();
            globals
                .set_item(
                    "AuthenticationMiddleware",
                    middleware_mod.getattr("AuthenticationMiddleware").unwrap(),
                )
                .unwrap();
            globals
                .set_item(
                    "PlainTextResponse",
                    fasterapi.getattr("PlainTextResponse").unwrap(),
                )
                .unwrap();
            receive_and_send(py, &globals);
            exec(
                py,
                &globals,
                r#"
class Backend:
    async def authenticate(self, conn):
        return AuthCredentials(["authenticated", "admin"]), SimpleUser("alice")

async def app(scope, receive, send):
    response = PlainTextResponse(scope["user"].username)
    await response(scope, receive, send)
"#,
            );
            let middleware = middleware_mod
                .getattr("AuthenticationMiddleware")
                .unwrap()
                .call1((
                    globals.get_item("app").unwrap().unwrap(),
                    globals
                        .get_item("Backend")
                        .unwrap()
                        .unwrap()
                        .call0()
                        .unwrap(),
                ))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py, Vec::new()).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "alice");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn authentication_middleware_defaults_to_unauthenticated_user() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "AuthenticationMiddleware",
                    middleware_mod.getattr("AuthenticationMiddleware").unwrap(),
                )
                .unwrap();
            globals
                .set_item(
                    "PlainTextResponse",
                    fasterapi.getattr("PlainTextResponse").unwrap(),
                )
                .unwrap();
            receive_and_send(py, &globals);
            exec(
                py,
                &globals,
                r#"
class Backend:
    async def authenticate(self, conn):
        return None

async def app(scope, receive, send):
    response = PlainTextResponse(str(scope["user"].is_authenticated))
    await response(scope, receive, send)
"#,
            );
            let middleware = middleware_mod
                .getattr("AuthenticationMiddleware")
                .unwrap()
                .call1((
                    globals.get_item("app").unwrap().unwrap(),
                    globals
                        .get_item("Backend")
                        .unwrap()
                        .unwrap()
                        .call0()
                        .unwrap(),
                ))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py, Vec::new()).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "False");
        });
    }
}
