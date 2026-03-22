use super::{call_asgi_app, get_header, scope_headers, scope_type};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[pyclass]
pub struct ProxyHeadersMiddleware {
    app: Py<PyAny>,
    trusted_hosts: Vec<String>,
}

#[pymethods]
impl ProxyHeadersMiddleware {
    #[new]
    #[pyo3(signature = (app, trusted_hosts=vec![String::from("127.0.0.1")]))]
    fn new(app: Py<PyAny>, trusted_hosts: Vec<String>) -> Self {
        if trusted_hosts.iter().any(|host| host == "*") {
            tracing::warn!(
                "ProxyHeadersMiddleware: trusted_hosts='*' trusts ALL clients. Use specific IPs in production."
            );
        }

        Self { app, trusted_hosts }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let trusted_hosts = self.trusted_hosts.clone();

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| apply_proxy_headers(py, &scope, &trusted_hosts))?;
            call_asgi_app(&app, scope, receive, send).await
        })
    }
}

fn apply_proxy_headers(
    py: Python<'_>,
    scope: &Py<PyAny>,
    trusted_hosts: &[String],
) -> PyResult<()> {
    let scope_kind = scope_type(py, scope)?;
    if scope_kind == "lifespan" {
        return Ok(());
    }

    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let client_host = scope_dict
        .get_item("client")?
        .and_then(|value| value.extract::<(String, u16)>().ok())
        .map(|(host, _)| host);
    let Some(client_host) = client_host else {
        return Ok(());
    };
    if !host_is_trusted(&client_host, trusted_hosts) {
        return Ok(());
    }

    let headers = scope_headers(py, scope)?;
    if let Some(proto) = get_header(&headers, "x-forwarded-proto") {
        if let Some(rewritten_scheme) = forwarded_scheme(&scope_kind, proto.trim()) {
            scope_dict.set_item("scheme", rewritten_scheme)?;
        }
    }

    if let Some(x_forwarded_for) = get_header(&headers, "x-forwarded-for") {
        if let Some(host) = trusted_client_host(&x_forwarded_for, trusted_hosts) {
            if !host.is_empty() {
                scope_dict.set_item("client", (host, 0))?;
            }
        }
    }

    if let Some(port) =
        get_header(&headers, "x-forwarded-port").and_then(|value| value.trim().parse::<u16>().ok())
    {
        if let Some(server) = scope_dict.get_item("server")? {
            if let Ok((host, _)) = server.extract::<(String, u16)>() {
                scope_dict.set_item("server", (host, port))?;
            }
        }
    }

    Ok(())
}

fn forwarded_scheme<'a>(scope_type: &str, proto: &'a str) -> Option<&'a str> {
    match (scope_type, proto) {
        ("websocket", "http" | "ws") => Some("ws"),
        ("websocket", "https" | "wss") => Some("wss"),
        (_, "http" | "https" | "ws" | "wss") => Some(proto),
        _ => None,
    }
}

fn trusted_client_host(x_forwarded_for: &str, trusted_hosts: &[String]) -> Option<String> {
    let forwarded_hosts = parse_forwarded_hosts(x_forwarded_for);
    if forwarded_hosts.is_empty() {
        return None;
    }

    if trusted_hosts.iter().any(|entry| entry == "*") {
        return forwarded_hosts.first().cloned();
    }

    for host in forwarded_hosts.iter().rev() {
        if !host_is_trusted(host, trusted_hosts) {
            return Some(host.clone());
        }
    }

    forwarded_hosts.first().cloned()
}

fn parse_forwarded_hosts(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn host_is_trusted(host: &str, trusted_hosts: &[String]) -> bool {
    trusted_hosts
        .iter()
        .map(|entry| parse_trusted_entry(entry))
        .any(|entry| entry.contains(host))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TrustedEntry {
    Any,
    Literal(String),
    Network(IpNet),
}

impl TrustedEntry {
    fn contains(&self, host: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Literal(expected) => expected == host,
            Self::Network(network) => host.parse::<IpAddr>().is_ok_and(|ip| network.contains(ip)),
        }
    }
}

fn parse_trusted_entry(value: &str) -> TrustedEntry {
    let value = value.trim();
    if value == "*" {
        TrustedEntry::Any
    } else if let Some(network) = IpNet::parse(value) {
        TrustedEntry::Network(network)
    } else {
        TrustedEntry::Literal(value.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct IpNet {
    network: IpAddr,
    prefix: u8,
}

impl IpNet {
    fn parse(value: &str) -> Option<Self> {
        let (addr, prefix) = value.split_once('/')?;
        let network = addr.parse::<IpAddr>().ok()?;
        let prefix = prefix.parse::<u8>().ok()?;
        let max_prefix = match network {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        if prefix > max_prefix {
            return None;
        }
        Some(Self { network, prefix })
    }

    fn contains(&self, candidate: IpAddr) -> bool {
        match (self.network, candidate) {
            (IpAddr::V4(network), IpAddr::V4(candidate)) => {
                ipv4_in_prefix(network, candidate, self.prefix)
            }
            (IpAddr::V6(network), IpAddr::V6(candidate)) => {
                ipv6_in_prefix(network, candidate, self.prefix)
            }
            _ => false,
        }
    }
}

fn ipv4_in_prefix(network: Ipv4Addr, candidate: Ipv4Addr, prefix: u8) -> bool {
    if prefix == 0 {
        return true;
    }
    let mask = u32::MAX << (32 - u32::from(prefix));
    (u32::from(network) & mask) == (u32::from(candidate) & mask)
}

fn ipv6_in_prefix(network: Ipv6Addr, candidate: Ipv6Addr, prefix: u8) -> bool {
    if prefix == 0 {
        return true;
    }
    let mask = u128::MAX << (128 - u32::from(prefix));
    (u128::from(network) & mask) == (u128::from(candidate) & mask)
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ProxyHeadersMiddleware>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyBytes, PyList, PyTuple};

    fn call_middleware(
        py: Python<'_>,
        middleware: ProxyHeadersMiddleware,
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

    fn noop_receive(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let locals = PyDict::new(py);
        py.import("builtins")?.call_method1(
            "exec",
            (
                r#"
async def receive():
    return {'type': 'http.request', 'body': b'', 'more_body': False}
"#,
                &locals,
            ),
        )?;
        Ok(locals
            .get_item("receive")?
            .expect("receive should exist")
            .unbind())
    }

    fn noop_send(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let locals = PyDict::new(py);
        py.import("builtins")?.call_method1(
            "exec",
            (
                r#"
async def send(message):
    return None
"#,
                &locals,
            ),
        )?;
        Ok(locals
            .get_item("send")?
            .expect("send should exist")
            .unbind())
    }

    fn recording_app(py: Python<'_>) -> PyResult<(Py<PyAny>, Py<PyList>)> {
        let locals = PyDict::new(py);
        let seen = PyList::empty(py);
        locals.set_item("seen", &seen)?;
        py.import("builtins")?.call_method1(
            "exec",
            (
                r#"
async def app(scope, receive, send):
    seen.append(dict(scope))
"#,
                &locals,
            ),
        )?;
        Ok((
            locals.get_item("app")?.expect("app should exist").unbind(),
            seen.unbind(),
        ))
    }

    fn scope(
        py: Python<'_>,
        scope_type: &str,
        scheme: &str,
        client: (&str, u16),
        server: (&str, u16),
        headers: &[(&str, &str)],
    ) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", scope_type)?;
        scope.set_item("scheme", scheme)?;
        scope.set_item("path", "/")?;
        scope.set_item("root_path", "")?;
        scope.set_item("query_string", PyBytes::new(py, b""))?;
        scope.set_item("client", client)?;
        scope.set_item("server", server)?;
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
        Ok(scope.into_any().unbind())
    }

    #[test]
    #[cfg(feature = "testing")]
    fn forwarded_for_rewrites_client() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = ProxyHeadersMiddleware::new(app, vec![String::from("127.0.0.1")]);
            let request_scope = scope(
                py,
                "http",
                "http",
                ("127.0.0.1", 5000),
                ("127.0.0.1", 8000),
                &[("x-forwarded-for", "203.0.113.9, 127.0.0.1")],
            )?;
            let receive = noop_receive(py)?;
            let send = noop_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let seen_scope = seen.bind(py).get_item(0)?;
            let client: (String, u16) = seen_scope
                .cast::<PyDict>()?
                .get_item("client")?
                .expect("client")
                .extract()?;
            assert_eq!(client, (String::from("203.0.113.9"), 0));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn forwarded_proto_rewrites_http_scheme() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = ProxyHeadersMiddleware::new(app, vec![String::from("127.0.0.1")]);
            let request_scope = scope(
                py,
                "http",
                "http",
                ("127.0.0.1", 5000),
                ("127.0.0.1", 8000),
                &[("x-forwarded-proto", "https")],
            )?;
            let receive = noop_receive(py)?;
            let send = noop_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let seen_scope = seen.bind(py).get_item(0)?;
            let scheme: String = seen_scope
                .cast::<PyDict>()?
                .get_item("scheme")?
                .expect("scheme")
                .extract()?;
            assert_eq!(scheme, "https");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn forwarded_proto_rewrites_websocket_scheme() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = ProxyHeadersMiddleware::new(app, vec![String::from("127.0.0.1")]);
            let request_scope = scope(
                py,
                "websocket",
                "ws",
                ("127.0.0.1", 5000),
                ("127.0.0.1", 8000),
                &[("x-forwarded-proto", "https")],
            )?;
            let receive = noop_receive(py)?;
            let send = noop_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let seen_scope = seen.bind(py).get_item(0)?;
            let scheme: String = seen_scope
                .cast::<PyDict>()?
                .get_item("scheme")?
                .expect("scheme")
                .extract()?;
            assert_eq!(scheme, "wss");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn untrusted_client_leaves_scope_unchanged() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = ProxyHeadersMiddleware::new(app, vec![String::from("127.0.0.1")]);
            let request_scope = scope(
                py,
                "http",
                "http",
                ("10.0.0.5", 5000),
                ("127.0.0.1", 8000),
                &[
                    ("x-forwarded-for", "203.0.113.9, 127.0.0.1"),
                    ("x-forwarded-proto", "https"),
                ],
            )?;
            let receive = noop_receive(py)?;
            let send = noop_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let seen_scope = seen.bind(py).get_item(0)?;
            let scope_dict = seen_scope.cast::<PyDict>()?;
            let client: (String, u16) =
                scope_dict.get_item("client")?.expect("client").extract()?;
            let scheme: String = scope_dict.get_item("scheme")?.expect("scheme").extract()?;
            assert_eq!(client, (String::from("10.0.0.5"), 5000));
            assert_eq!(scheme, "http");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn forwarded_port_rewrites_server_port() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (app, seen) = recording_app(py)?;
            let middleware = ProxyHeadersMiddleware::new(app, vec![String::from("127.0.0.1")]);
            let request_scope = scope(
                py,
                "http",
                "http",
                ("127.0.0.1", 5000),
                ("127.0.0.1", 8000),
                &[("x-forwarded-port", "8443")],
            )?;
            let receive = noop_receive(py)?;
            let send = noop_send(py)?;

            call_middleware(py, middleware, request_scope, receive, send)?;

            let seen_scope = seen.bind(py).get_item(0)?;
            let server: (String, u16) = seen_scope
                .cast::<PyDict>()?
                .get_item("server")?
                .expect("server")
                .extract()?;
            assert_eq!(server, (String::from("127.0.0.1"), 8443));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn trusted_cidr_matches_client() {
        assert!(host_is_trusted("10.0.0.5", &[String::from("10.0.0.0/24")]));
        assert!(!host_is_trusted("10.0.1.5", &[String::from("10.0.0.0/24")]));
    }

    #[test]
    fn wildcard_trusted_hosts_use_the_first_forwarded_client() {
        let client =
            trusted_client_host("203.0.113.9, 198.51.100.7, 127.0.0.1", &[String::from("*")]);

        assert_eq!(client.as_deref(), Some("203.0.113.9"));
    }
}
