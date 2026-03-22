use super::{call_asgi_app, get_header, scope_headers, scope_type, send_body, send_start};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

const INVALID_WILDCARD_MESSAGE: &str = "Domain wildcard patterns must be like '*.example.com'.";
const INVALID_HOST_BODY: &[u8] = b"Invalid host header";

#[pyclass]
pub struct TrustedHostMiddleware {
    app: Py<PyAny>,
    allowed_hosts: Vec<String>,
    www_redirect: bool,
}

#[pymethods]
impl TrustedHostMiddleware {
    #[new]
    #[pyo3(signature = (app, allowed_hosts=None, www_redirect=true))]
    fn new(
        app: Py<PyAny>,
        allowed_hosts: Option<Vec<String>>,
        www_redirect: bool,
    ) -> PyResult<Self> {
        let allowed_hosts = allowed_hosts.unwrap_or_else(|| vec![String::from("*")]);
        validate_allowed_hosts(&allowed_hosts)?;
        Ok(Self {
            app,
            allowed_hosts,
            www_redirect,
        })
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let allowed_hosts = self.allowed_hosts.clone();
        let www_redirect = self.www_redirect;

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let decision =
                Python::attach(|py| evaluate_host(py, &scope, &allowed_hosts, www_redirect))?;
            match decision {
                HostDecision::Allow => call_asgi_app(&app, scope, receive, send).await,
                HostDecision::Redirect(location) => {
                    let headers = vec![
                        (b"location".to_vec(), location.into_bytes()),
                        (b"content-length".to_vec(), b"0".to_vec()),
                    ];
                    send_start(&send, 307, &headers).await?;
                    send_body(&send, b"", false).await
                }
                HostDecision::Reject => {
                    let headers = vec![
                        (
                            b"content-type".to_vec(),
                            b"text/plain; charset=utf-8".to_vec(),
                        ),
                        (
                            b"content-length".to_vec(),
                            INVALID_HOST_BODY.len().to_string().into_bytes(),
                        ),
                    ];
                    send_start(&send, 400, &headers).await?;
                    send_body(&send, INVALID_HOST_BODY, false).await
                }
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HostDecision {
    Allow,
    Redirect(String),
    Reject,
}

fn validate_allowed_hosts(allowed_hosts: &[String]) -> PyResult<()> {
    for pattern in allowed_hosts {
        if pattern.is_empty() {
            continue;
        }
        if pattern[1..].contains('*') {
            return Err(PyValueError::new_err(INVALID_WILDCARD_MESSAGE));
        }
        if pattern.starts_with('*') && pattern != "*" && !pattern.starts_with("*.") {
            return Err(PyValueError::new_err(INVALID_WILDCARD_MESSAGE));
        }
    }
    Ok(())
}

fn evaluate_host(
    py: Python<'_>,
    scope: &Py<PyAny>,
    allowed_hosts: &[String],
    www_redirect: bool,
) -> PyResult<HostDecision> {
    if allowed_hosts.iter().any(|pattern| pattern == "*") {
        return Ok(HostDecision::Allow);
    }

    let scope_kind = scope_type(py, scope)?;
    if !matches!(scope_kind.as_str(), "http" | "websocket") {
        return Ok(HostDecision::Allow);
    }

    let headers = scope_headers(py, scope)?;
    let Some(host_header) = get_header(&headers, "host") else {
        return Ok(HostDecision::Reject);
    };
    let host = host_name(&host_header);

    let mut found_www_redirect = false;
    for pattern in allowed_hosts {
        if host_matches_pattern(&host, pattern) {
            return Ok(HostDecision::Allow);
        }
        if www_redirect && would_match_with_www(&host, pattern) {
            found_www_redirect = true;
        }
    }

    if found_www_redirect {
        let location = build_scope_url(py, scope, &prepend_www_to_netloc(&host_header))?;
        Ok(HostDecision::Redirect(location))
    } else {
        Ok(HostDecision::Reject)
    }
}

fn host_matches_pattern(host: &str, pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }

    let host = host.to_ascii_lowercase();
    let pattern = pattern.to_ascii_lowercase();
    host == pattern || (pattern.starts_with("*.") && host.ends_with(&pattern[1..]))
}

fn would_match_with_www(host: &str, pattern: &str) -> bool {
    host_matches_pattern(&format!("www.{host}"), pattern)
}

fn host_name(host_header: &str) -> String {
    split_host_port(host_header).0.to_owned()
}

fn prepend_www_to_netloc(netloc: &str) -> String {
    let (host, port) = split_host_port(netloc);
    match port {
        Some(port) => format!("www.{host}:{port}"),
        None => format!("www.{host}"),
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

fn build_scope_url(py: Python<'_>, scope: &Py<PyAny>, netloc: &str) -> PyResult<String> {
    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let scheme = scope_dict
        .get_item("scheme")?
        .and_then(|value| value.extract::<String>().ok())
        .unwrap_or_else(|| String::from("http"));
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
    let full_path = format!("{root_path}{path}");

    if query_string.is_empty() {
        Ok(format!("{scheme}://{netloc}{full_path}"))
    } else {
        Ok(format!(
            "{scheme}://{netloc}{full_path}?{}",
            String::from_utf8_lossy(&query_string)
        ))
    }
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<TrustedHostMiddleware>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middleware::{get_header, message_body, message_headers, message_status};
    use pyo3::types::{PyBytes, PyList, PyTuple};

    fn call_middleware(
        py: Python<'_>,
        middleware: TrustedHostMiddleware,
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
        Ok((
            locals
                .get_item("send")?
                .expect("send should exist")
                .unbind(),
            messages.unbind(),
        ))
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
        Ok((
            locals.get_item("app")?.expect("app should exist").unbind(),
            seen.unbind(),
        ))
    }

    fn scope(py: Python<'_>, scope_type: &str, scheme: &str, host: &str) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", scope_type)?;
        scope.set_item("scheme", scheme)?;
        scope.set_item("path", "/")?;
        scope.set_item("root_path", "")?;
        scope.set_item("query_string", PyBytes::new(py, b""))?;
        let headers = PyList::empty(py);
        headers.append(PyTuple::new(
            py,
            [PyBytes::new(py, b"host"), PyBytes::new(py, host.as_bytes())],
        )?)?;
        scope.set_item("headers", headers)?;
        Ok(scope.into_any().unbind())
    }

    #[test]
    #[cfg(feature = "testing")]
    fn allowed_host_passes_through() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware =
                TrustedHostMiddleware::new(app, Some(vec![String::from("example.com")]), true)?;
            let request_scope = scope(py, "http", "http", "example.com")?;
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
    #[cfg(feature = "testing")]
    fn disallowed_host_returns_400() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, _seen) = recording_app(py)?;
            let middleware =
                TrustedHostMiddleware::new(app, Some(vec![String::from("example.com")]), true)?;
            let request_scope = scope(py, "http", "http", "evil.com")?;
            let receive = noop_receive(py)?;
            let (send, messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let captured: Vec<Py<PyAny>> =
                messages.bind(py).iter().map(pyo3::Bound::unbind).collect();
            assert_eq!(message_status(py, &captured[0])?, 400);
            let headers = message_headers(py, &captured[0])?;
            assert_eq!(
                get_header(&headers, "content-type").as_deref(),
                Some("text/plain; charset=utf-8")
            );
            assert_eq!(message_body(py, &captured[1])?, INVALID_HOST_BODY);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn wildcard_subdomain_is_allowed() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware =
                TrustedHostMiddleware::new(app, Some(vec![String::from("*.example.com")]), true)?;
            let request_scope = scope(py, "http", "http", "api.example.com")?;
            let receive = noop_receive(py)?;
            let (send, _messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            assert_eq!(seen.bind(py).len(), 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn www_redirect_redirects_to_www_host() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, _seen) = recording_app(py)?;
            let middleware =
                TrustedHostMiddleware::new(app, Some(vec![String::from("www.example.com")]), true)?;
            let request_scope = scope(py, "http", "http", "example.com:8080")?;
            let receive = noop_receive(py)?;
            let (send, messages) = capture_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let captured: Vec<Py<PyAny>> =
                messages.bind(py).iter().map(pyo3::Bound::unbind).collect();
            assert_eq!(message_status(py, &captured[0])?, 307);
            let headers = message_headers(py, &captured[0])?;
            assert_eq!(
                get_header(&headers, "location").as_deref(),
                Some("http://www.example.com:8080/")
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn host_with_port_matches_plain_host_pattern() {
        assert!(host_matches_pattern(
            &host_name("example.com:8443"),
            "example.com"
        ));
    }

    #[test]
    #[cfg(feature = "testing")]
    fn invalid_wildcard_pattern_is_rejected() {
        Python::initialize();
        Python::attach(|py| {
            let err = TrustedHostMiddleware::new(
                py.None(),
                Some(vec![String::from("*example.com")]),
                true,
            )
            .err()
            .expect("invalid wildcard should fail");
            assert!(err.is_instance_of::<PyValueError>(py));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }
}
