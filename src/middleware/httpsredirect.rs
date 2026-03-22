use super::{call_asgi_app, get_header, scope_headers, scope_type, send_body, send_start};
use pyo3::prelude::*;
use pyo3::types::PyDict;

#[pyclass]
pub struct HTTPSRedirectMiddleware {
    app: Py<PyAny>,
}

#[pymethods]
impl HTTPSRedirectMiddleware {
    #[new]
    fn new(app: Py<PyAny>) -> Self {
        Self { app }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let redirect = Python::attach(|py| should_redirect(py, &scope))?;
            if let Some(location) = redirect {
                let headers = redirect_headers(&location);
                send_start(&send, 307, &headers).await?;
                send_body(&send, b"", false).await?;
                return Ok(());
            }

            call_asgi_app(&app, scope, receive, send).await
        })
    }
}

fn should_redirect(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<Option<String>> {
    let scope_kind = scope_type(py, scope)?;
    if !matches!(scope_kind.as_str(), "http" | "websocket") {
        return Ok(None);
    }

    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let scheme = scope_dict
        .get_item("scheme")?
        .and_then(|value| value.extract::<String>().ok())
        .unwrap_or_default();
    let redirect_scheme = match scheme.as_str() {
        "http" => "https",
        "ws" => "wss",
        _ => return Ok(None),
    };

    Ok(Some(build_redirect_url(py, scope, redirect_scheme)?))
}

fn build_redirect_url(
    py: Python<'_>,
    scope: &Py<PyAny>,
    redirect_scheme: &str,
) -> PyResult<String> {
    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let path = scope_dict
        .get_item("path")?
        .and_then(|value| value.extract::<String>().ok())
        .unwrap_or_else(|| String::from("/"));
    let root_path = scope_dict
        .get_item("root_path")?
        .and_then(|value| value.extract::<String>().ok())
        .unwrap_or_default();
    let query_string = scope_dict
        .get_item("query_string")?
        .and_then(|value| value.extract::<Vec<u8>>().ok())
        .unwrap_or_default();

    let host = redirect_host(py, scope, redirect_scheme)?;
    let full_path = format!("{root_path}{path}");
    if query_string.is_empty() {
        Ok(format!("{redirect_scheme}://{host}{full_path}"))
    } else {
        Ok(format!(
            "{redirect_scheme}://{host}{full_path}?{}",
            String::from_utf8_lossy(&query_string)
        ))
    }
}

fn redirect_host(py: Python<'_>, scope: &Py<PyAny>, redirect_scheme: &str) -> PyResult<String> {
    let headers = scope_headers(py, scope)?;
    if let Some(host) = get_header(&headers, "host") {
        return Ok(canonical_netloc(&host, redirect_scheme));
    }

    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    if let Some(server) = scope_dict.get_item("server")? {
        if let Ok((host, port)) = server.extract::<(String, u16)>() {
            return Ok(canonical_server_netloc(&host, port, redirect_scheme));
        }
    }

    Ok(String::from("localhost"))
}

fn canonical_netloc(value: &str, redirect_scheme: &str) -> String {
    let (host, port) = split_host_port(value);
    match port {
        Some(port) if is_default_port(port, redirect_scheme) => host.to_owned(),
        _ => value.to_owned(),
    }
}

fn canonical_server_netloc(host: &str, port: u16, redirect_scheme: &str) -> String {
    if is_default_port(port, redirect_scheme) {
        host.to_owned()
    } else {
        format!("{host}:{port}")
    }
}

fn is_default_port(port: u16, redirect_scheme: &str) -> bool {
    match redirect_scheme {
        "https" | "wss" => matches!(port, 80 | 443),
        _ => false,
    }
}

fn split_host_port(value: &str) -> (&str, Option<u16>) {
    if let Some(stripped) = value.strip_prefix('[') {
        if let Some(end) = stripped.find(']') {
            let host_end = end + 2;
            let host = &value[..host_end];
            let remainder = &value[host_end..];
            if let Some(port) = remainder
                .strip_prefix(':')
                .and_then(|port| port.parse::<u16>().ok())
            {
                return (host, Some(port));
            }
            return (value, None);
        }
    }

    if value.matches(':').count() == 1 {
        if let Some((host, port)) = value.rsplit_once(':') {
            if let Ok(port) = port.parse::<u16>() {
                return (host, Some(port));
            }
        }
    }

    (value, None)
}

fn redirect_headers(location: &str) -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![
        (b"location".to_vec(), location.as_bytes().to_vec()),
        (b"content-length".to_vec(), b"0".to_vec()),
    ]
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<HTTPSRedirectMiddleware>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use crate::middleware::{
        get_header, message_body, message_headers, message_status, message_type,
    };
    use pyo3::types::{PyBytes, PyList, PyTuple};

    fn call_middleware(
        py: Python<'_>,
        middleware: HTTPSRedirectMiddleware,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Py<PyAny>> {
        let middleware = Py::new(py, middleware)?;
        let args = PyTuple::new(py, [scope, receive, send])?;
        crate::server::run_in_event_loop(
            py,
            middleware.bind(py).clone().into_any(),
            args,
            PyDict::new(py),
        )
    }

    fn capture_send(py: Python<'_>) -> PyResult<(Py<PyAny>, Py<PyList>)> {
        let locals = PyDict::new(py);
        let messages = PyList::empty(py);
        locals.set_item("messages", &messages)?;
        py.import("builtins")?.call_method1(
            "exec",
            (
                r"
async def send(message):
    copied = dict(message)
    if 'headers' in copied:
        copied['headers'] = list(copied['headers'])
    messages.append(copied)
",
                &locals,
            ),
        )?;
        let send = locals
            .get_item("send")?
            .expect("send should exist")
            .unbind();
        Ok((send, messages.unbind()))
    }

    fn noop_receive(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let locals = PyDict::new(py);
        py.import("builtins")?.call_method1(
            "exec",
            (
                r"
async def receive():
    return {'type': 'http.request', 'body': b'', 'more_body': False}
",
                &locals,
            ),
        )?;
        Ok(locals
            .get_item("receive")?
            .expect("receive should exist")
            .unbind())
    }

    fn recording_app(py: Python<'_>) -> PyResult<(Py<PyAny>, Py<PyList>)> {
        let locals = PyDict::new(py);
        let seen = PyList::empty(py);
        locals.set_item("seen", &seen)?;
        py.import("builtins")?.call_method1(
            "exec",
            (
                r"
async def app(scope, receive, send):
    seen.append(dict(scope))
",
                &locals,
            ),
        )?;
        let app = locals.get_item("app")?.expect("app should exist").unbind();
        Ok((app, seen.unbind()))
    }

    fn scope(
        py: Python<'_>,
        scope_type: &str,
        scheme: &str,
        path: &str,
        query_string: &[u8],
        headers: &[(&str, &str)],
    ) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", scope_type)?;
        scope.set_item("scheme", scheme)?;
        scope.set_item("path", path)?;
        scope.set_item("root_path", "")?;
        scope.set_item("query_string", PyBytes::new(py, query_string))?;
        let header_list = PyList::empty(py);
        for (name, value) in headers {
            header_list.append(PyTuple::new(
                py,
                [
                    PyBytes::new(py, name.as_bytes()),
                    PyBytes::new(py, value.as_bytes()),
                ],
            )?)?;
        }
        scope.set_item("headers", header_list)?;
        scope.set_item("server", ("example.com", 80))?;
        Ok(scope.into_any().unbind())
    }

    #[test]
    fn http_scope_redirects_to_https() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, _seen) = recording_app(py)?;
            let middleware = HTTPSRedirectMiddleware::new(app);
            let request_scope = scope(
                py,
                "http",
                "http",
                "/items",
                b"page=2",
                &[("host", "example.com:80")],
            )?;
            let receive = noop_receive(py)?;
            let (send, messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let captured: Vec<Py<PyAny>> =
                messages.bind(py).iter().map(pyo3::Bound::unbind).collect();
            assert_eq!(captured.len(), 2);
            assert_eq!(message_type(py, &captured[0])?, "http.response.start");
            assert_eq!(message_status(py, &captured[0])?, 307);
            let headers = message_headers(py, &captured[0])?;
            assert_eq!(
                get_header(&headers, "location").as_deref(),
                Some("https://example.com/items?page=2")
            );
            assert_eq!(message_body(py, &captured[1])?, Vec::<u8>::new());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn websocket_scope_redirects_to_wss() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, _seen) = recording_app(py)?;
            let middleware = HTTPSRedirectMiddleware::new(app);
            let request_scope = scope(
                py,
                "websocket",
                "ws",
                "/chat",
                b"",
                &[("host", "example.com")],
            )?;
            let receive = noop_receive(py)?;
            let (send, messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let captured: Vec<Py<PyAny>> =
                messages.bind(py).iter().map(pyo3::Bound::unbind).collect();
            let headers = message_headers(py, &captured[0])?;
            assert_eq!(
                get_header(&headers, "location").as_deref(),
                Some("wss://example.com/chat")
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn https_scope_passes_through_app() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = HTTPSRedirectMiddleware::new(app);
            let request_scope = scope(
                py,
                "http",
                "https",
                "/secure",
                b"",
                &[("host", "example.com")],
            )?;
            let receive = noop_receive(py)?;
            let (send, messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            assert_eq!(seen.bind(py).len(), 1);
            assert_eq!(messages.bind(py).len(), 0);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn wss_scope_passes_through_app() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = HTTPSRedirectMiddleware::new(app);
            let request_scope = scope(
                py,
                "websocket",
                "wss",
                "/socket",
                b"",
                &[("host", "example.com")],
            )?;
            let receive = noop_receive(py)?;
            let (send, _messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            assert_eq!(seen.bind(py).len(), 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn redirect_preserves_non_default_port() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let request_scope = scope(
                py,
                "http",
                "http",
                "/items",
                b"",
                &[("host", "example.com:8443")],
            )?;
            let location = should_redirect(py, &request_scope)?.expect("redirect location");
            assert_eq!(location, "https://example.com:8443/items");
            Ok(())
        })
        .unwrap();
    }
}
