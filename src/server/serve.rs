use std::convert::Infallible;
use std::mem::MaybeUninit;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, anyhow};
use bytes::Bytes;
use http::header::{CONTENT_TYPE, HeaderValue};
use http::{Request, Response, StatusCode, Version};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use percent_encoding::percent_decode_str;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpSocket, lookup_host};
use tokio::sync::Semaphore;

use super::config::ServerConfig;
use super::lifespan::Lifespan;
use super::tls::tls_acceptor;
use super::ws;
use super::{
    HeaderPair, call_asgi_app, message_body, message_headers, message_more_body, message_status,
    message_type, py_none,
};

#[derive(Clone, Copy)]
pub(crate) struct ConnectionInfo {
    pub(crate) scheme: &'static str,
    pub(crate) client: Option<SocketAddr>,
    pub(crate) server: SocketAddr,
}

fn header_pairs_contain(headers: &[HeaderPair], needle: &str) -> bool {
    headers
        .iter()
        .any(|(name, _)| name.as_slice().eq_ignore_ascii_case(needle.as_bytes()))
}

fn string_headers_contain(headers: &[(String, String)], needle: &str) -> bool {
    headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(needle))
}

fn sanitize_header_value(value: &str) -> String {
    value.chars().filter(|c| *c != '\r' && *c != '\n').collect()
}

fn sanitize_header_bytes(value: &[u8]) -> Vec<u8> {
    value
        .iter()
        .copied()
        .filter(|byte| *byte != b'\r' && *byte != b'\n')
        .collect()
}

fn http_date_header() -> anyhow::Result<String> {
    let unix_seconds: nix::libc::time_t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("system clock is before the unix epoch")?
        .as_secs()
        .cast_signed();
    let mut broken_down = MaybeUninit::<nix::libc::tm>::zeroed();
    let result = unsafe { nix::libc::gmtime_r(&raw const unix_seconds, broken_down.as_mut_ptr()) };
    if result.is_null() {
        return Err(anyhow!("gmtime_r failed while formatting the date header"));
    }
    let broken_down = unsafe { broken_down.assume_init() };
    let mut buffer = [0u8; 64];
    let written = unsafe {
        nix::libc::strftime(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            c"%a, %d %b %Y %H:%M:%S GMT".as_ptr(),
            &raw const broken_down,
        )
    };
    if written == 0 {
        return Err(anyhow!("strftime could not format an RFC 7231 date"));
    }
    std::str::from_utf8(&buffer[..written])
        .map(str::to_owned)
        .context("date header was not valid UTF-8")
}

fn default_response_headers(
    config: &ServerConfig,
    response_headers: &[HeaderPair],
) -> anyhow::Result<Vec<(String, String)>> {
    let mut headers = config.headers.clone();
    if config.server_header
        && !string_headers_contain(&headers, "server")
        && !header_pairs_contain(response_headers, "server")
    {
        headers.push((String::from("server"), String::from("fasterapi")));
    }
    if config.date_header
        && !string_headers_contain(&headers, "date")
        && !header_pairs_contain(response_headers, "date")
    {
        headers.push((String::from("date"), http_date_header()?));
    }
    Ok(headers)
}

#[pyclass]
pub struct Server {
    config: ServerConfig,
    app: Py<PyAny>,
}

impl Server {
    pub(crate) fn new_internal(app: Py<PyAny>, config: ServerConfig) -> Self {
        Self { config, app }
    }
}

#[pymethods]
impl Server {
    #[new]
    fn new(py: Python<'_>, app: Py<PyAny>, config: Option<Py<ServerConfig>>) -> Self {
        let config = config
            .map(|value| value.borrow(py).clone())
            .unwrap_or_default();
        Self::new_internal(app, config)
    }

    fn run<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let config = self.config.clone();
        let app = self.app.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            serve_until_stopped(app, config).await.map_err(|err| {
                pyo3::exceptions::PyRuntimeError::new_err(format!("server failed: {err:#}"))
            })?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

async fn serve_until_stopped(app: Py<PyAny>, config: ServerConfig) -> anyhow::Result<()> {
    let listener = bind_listener(&config).await?;
    let tls_acceptor = tls_acceptor(&config)?;
    let concurrency_limit = config
        .limit_concurrency
        .map(|limit| Arc::new(Semaphore::new(limit)));

    let lifespan = Lifespan::new_internal(Python::attach(|py| app.clone_ref(py)));
    let state = lifespan
        .startup_inner()
        .await
        .context("lifespan startup failed")?;

    loop {
        tokio::select! {
            accept_result = listener.accept() => {
                let (stream, client_addr) = accept_result.context("failed to accept TCP connection")?;
                let server_addr = stream.local_addr().context("failed to read local socket address")?;
                let info = ConnectionInfo {
                    scheme: if tls_acceptor.is_some() { "https" } else { "http" },
                    client: Some(client_addr),
                    server: server_addr,
                };
                let app = Python::attach(|py| app.clone_ref(py));
                let state = Python::attach(|py| state.clone_ref(py));
                let tls_acceptor = tls_acceptor.clone();
                let concurrency_limit = concurrency_limit.clone();
                let config = config.clone();

                tokio::spawn(async move {
                    let _permit = match concurrency_limit {
                        Some(limit) => match limit.acquire_owned().await {
                            Ok(permit) => Some(permit),
                            Err(_) => return,
                        },
                        None => None,
                    };

                    let result = async {
                        if let Some(acceptor) = tls_acceptor {
                            let tls_stream = acceptor.accept(stream).await.context("TLS handshake failed")?;
                            serve_connection(tls_stream, app, state, info, config).await
                        } else {
                            serve_connection(stream, app, state, info, config).await
                        }
                    }
                    .await;

                    if let Err(error) = result {
                        eprintln!("connection error: {error:#}");
                    }
                });
            }
            ctrl_c = tokio::signal::ctrl_c() => {
                ctrl_c.context("failed to install Ctrl+C handler")?;
                break;
            }
        }
    }

    lifespan
        .shutdown_inner()
        .await
        .map_err(|err| anyhow!(err.to_string()))
        .context("lifespan shutdown failed")?;
    Ok(())
}

async fn bind_listener(config: &ServerConfig) -> anyhow::Result<TcpListener> {
    let mut addrs = lookup_host((config.host.as_str(), config.port))
        .await
        .with_context(|| format!("failed to resolve {}:{}", config.host, config.port))?;
    let addr = addrs.next().ok_or_else(|| {
        anyhow!(
            "no socket address resolved for {}:{}",
            config.host,
            config.port
        )
    })?;

    let socket = if addr.is_ipv4() {
        TcpSocket::new_v4().context("failed to create IPv4 socket")?
    } else {
        TcpSocket::new_v6().context("failed to create IPv6 socket")?
    };
    socket
        .set_reuseaddr(true)
        .context("failed to configure SO_REUSEADDR")?;
    socket
        .bind(addr)
        .with_context(|| format!("failed to bind {}:{}", config.host, config.port))?;
    socket
        .listen(config.backlog)
        .with_context(|| format!("failed to listen on {}:{}", config.host, config.port))
}

async fn serve_connection<IO>(
    io: IO,
    app: Py<PyAny>,
    state: Py<PyAny>,
    info: ConnectionInfo,
    config: ServerConfig,
) -> anyhow::Result<()>
where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let keep_alive = config.timeout_keep_alive > 0;
    let service_config = config.clone();
    let service = service_fn(move |req| {
        let app = Python::attach(|py| app.clone_ref(py));
        let state = Python::attach(|py| state.clone_ref(py));
        let config = service_config.clone();
        async move {
            let response = match handle_request(app, req, state, info, &config).await {
                Ok(response) => response,
                Err(error) => internal_server_error_response(&error, &config),
            };
            Ok::<_, Infallible>(response)
        }
    });

    http1::Builder::new()
        .keep_alive(keep_alive)
        .serve_connection(TokioIo::new(io), service)
        .with_upgrades()
        .await
        .context("hyper HTTP/1 connection failed")
}

async fn handle_request(
    app: Py<PyAny>,
    mut req: Request<Incoming>,
    state: Py<PyAny>,
    info: ConnectionInfo,
    config: &ServerConfig,
) -> anyhow::Result<Response<Full<Bytes>>> {
    if ws::is_upgrade_request(&req) {
        return ws::handle_upgrade(app, &mut req, state, info, &config.root_path).await;
    }

    let scope = build_http_scope(&req, &state, info, &config.root_path)?;
    let body = req
        .body_mut()
        .collect()
        .await
        .context("failed to read HTTP request body")?
        .to_bytes();
    let messages = run_http_asgi_app(app, scope, body).await?;
    response_from_http_messages(&messages, config)
}

pub(crate) fn build_http_scope<B>(
    req: &Request<B>,
    state: &Py<PyAny>,
    info: ConnectionInfo,
    root_path: &str,
) -> anyhow::Result<Py<PyAny>> {
    Python::attach(|py| -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        let asgi = PyDict::new(py);
        asgi.set_item("version", "3.0")?;
        asgi.set_item("spec_version", "2.3")?;

        scope.set_item("type", "http")?;
        scope.set_item("asgi", asgi)?;
        scope.set_item("http_version", http_version_string(req.version()))?;
        scope.set_item("method", req.method().as_str())?;
        scope.set_item("scheme", info.scheme)?;
        scope.set_item("path", decoded_path(req.uri().path()))?;
        scope.set_item("raw_path", PyBytes::new(py, req.uri().path().as_bytes()))?;
        scope.set_item(
            "query_string",
            PyBytes::new(py, req.uri().query().unwrap_or_default().as_bytes()),
        )?;
        scope.set_item("headers", py_headers(py, req.headers())?)?;
        scope.set_item("root_path", root_path)?;
        scope.set_item("server", (info.server.ip().to_string(), info.server.port()))?;
        if let Some(client) = info.client {
            scope.set_item("client", (client.ip().to_string(), client.port()))?;
        }
        scope.set_item("state", state.bind(py).call_method0("copy")?)?;
        Ok(scope.into_any().unbind())
    })
    .map_err(Into::into)
}

pub(crate) fn py_headers<'py>(
    py: Python<'py>,
    headers: &http::HeaderMap,
) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for (name, value) in headers {
        let row = PyList::empty(py);
        row.append(PyBytes::new(py, name.as_str().as_bytes()))?;
        row.append(PyBytes::new(py, value.as_bytes()))?;
        list.append(row)?;
    }
    Ok(list)
}

fn http_version_string(version: Version) -> &'static str {
    match version {
        Version::HTTP_09 => "0.9",
        Version::HTTP_10 => "1.0",
        Version::HTTP_2 => "2",
        Version::HTTP_3 => "3",
        _ => "1.1",
    }
}

fn decoded_path(raw_path: &str) -> String {
    percent_decode_str(raw_path)
        .decode_utf8_lossy()
        .into_owned()
}

async fn run_http_asgi_app(
    app: Py<PyAny>,
    scope: Py<PyAny>,
    body: Bytes,
) -> anyhow::Result<Vec<Py<PyAny>>> {
    let (receive, send, messages) = make_http_endpoints(body)?;
    call_asgi_app(&app, scope, receive, send)
        .await
        .map_err(|err| anyhow!(err.to_string()))?;
    Python::attach(|py| {
        let list = messages.bind(py).cast::<PyList>()?;
        list.iter()
            .map(|item| Ok(item.unbind()))
            .collect::<PyResult<Vec<_>>>()
    })
    .map_err(Into::into)
}

fn make_http_endpoints(body: Bytes) -> anyhow::Result<(Py<PyAny>, Py<PyAny>, Py<PyAny>)> {
    Python::attach(|py| -> PyResult<(Py<PyAny>, Py<PyAny>, Py<PyAny>)> {
        let locals = PyDict::new(py);
        locals.set_item("body", PyBytes::new(py, body.as_ref()))?;
        locals.set_item("messages", PyList::empty(py))?;
        py.import("builtins")?.call_method1(
            "exec",
            (
                "receive_state = {'done': False}\nasync def receive():\n    if receive_state['done']:\n        return {'type': 'http.disconnect'}\n    receive_state['done'] = True\n    return {'type': 'http.request', 'body': body, 'more_body': False}\nasync def send(message):\n    copied = dict(message)\n    if 'headers' in copied:\n        copied['headers'] = list(copied['headers'])\n    messages.append(copied)",
                &locals,
            ),
        )?;
        let receive = locals
            .get_item("receive")?
            .ok_or_else(|| pyo3::exceptions::PyKeyError::new_err("receive"))?;
        let send = locals
            .get_item("send")?
            .ok_or_else(|| pyo3::exceptions::PyKeyError::new_err("send"))?;
        let messages = locals
            .get_item("messages")?
            .ok_or_else(|| pyo3::exceptions::PyKeyError::new_err("messages"))?;
        Ok((receive.unbind(), send.unbind(), messages.unbind()))
    })
    .map_err(Into::into)
}

fn response_from_http_messages(
    messages: &[Py<PyAny>],
    config: &ServerConfig,
) -> anyhow::Result<Response<Full<Bytes>>> {
    let Some(first) = messages.first() else {
        return Err(anyhow!(
            "ASGI app did not send an http.response.start message"
        ));
    };
    let first_type = Python::attach(|py| message_type(py, first))?;
    if first_type != "http.response.start" {
        return Err(anyhow!(
            "ASGI app sent {first_type} before http.response.start"
        ));
    }

    let status = Python::attach(|py| message_status(py, first))?;
    let headers = Python::attach(|py| message_headers(py, first))?;
    let mut body = Vec::new();

    for message in &messages[1..] {
        let kind = Python::attach(|py| message_type(py, message))?;
        if kind != "http.response.body" {
            return Err(anyhow!("unsupported ASGI HTTP message type: {kind}"));
        }
        body.extend(Python::attach(|py| message_body(py, message))?);
        if !Python::attach(|py| message_more_body(py, message))? {
            break;
        }
    }

    build_response(status, &headers, body, config)
}

fn build_response(
    status: u16,
    headers: &[HeaderPair],
    body: Vec<u8>,
    config: &ServerConfig,
) -> anyhow::Result<Response<Full<Bytes>>> {
    let mut builder = Response::builder().status(status);
    for (name, value) in default_response_headers(config, headers)? {
        builder = builder.header(name, sanitize_header_value(&value));
    }
    for (name, value) in headers {
        let sanitized_value = sanitize_header_bytes(value);
        builder = builder.header(name.as_slice(), sanitized_value.as_slice());
    }
    builder
        .body(Full::from(Bytes::from(body)))
        .context("failed to build HTTP response")
}

fn internal_server_error_response(
    error: &anyhow::Error,
    config: &ServerConfig,
) -> Response<Full<Bytes>> {
    tracing::error!("Internal server error: {error:#}");
    let body = Bytes::from_static(b"Internal Server Error");
    let headers = vec![(
        b"content-type".to_vec(),
        b"text/plain; charset=utf-8".to_vec(),
    )];
    match build_response(
        StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
        &headers,
        body.to_vec(),
        config,
    ) {
        Ok(response) => response,
        Err(build_error) => {
            tracing::error!("Failed to build internal server error response: {build_error:#}");
            let mut response = Response::new(Full::from(body));
            *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            response.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("text/plain; charset=utf-8"),
            );
            response
        }
    }
}

#[pyfunction]
#[pyo3(signature = (
    app,
    *,
    host="127.0.0.1",
    port=8000,
    workers=1,
    log_level="info",
    reload=false,
    ssl_keyfile=None,
    ssl_certfile=None,
    timeout_keep_alive=5,
    timeout_notify=30,
    limit_concurrency=None,
    limit_max_requests=None,
    backlog=2048,
    access_log=true,
    interface="auto",
    http="auto",
    ws="auto",
    proxy_headers=true,
    forwarded_allow_ips=None,
    root_path="",
    server_header=true,
    date_header=true,
    headers=None,
))]
pub fn run(
    py: Python<'_>,
    app: Py<PyAny>,
    host: &str,
    port: u16,
    workers: usize,
    log_level: &str,
    reload: bool,
    ssl_keyfile: Option<String>,
    ssl_certfile: Option<String>,
    timeout_keep_alive: u64,
    timeout_notify: u64,
    limit_concurrency: Option<usize>,
    limit_max_requests: Option<usize>,
    backlog: u32,
    access_log: bool,
    interface: &str,
    http: &str,
    ws: &str,
    proxy_headers: bool,
    forwarded_allow_ips: Option<Vec<String>>,
    root_path: &str,
    server_header: bool,
    date_header: bool,
    headers: Option<Vec<(String, String)>>,
) -> PyResult<()> {
    let config = ServerConfig {
        host: host.to_owned(),
        port,
        workers,
        log_level: log_level.to_owned(),
        reload,
        ssl_keyfile,
        ssl_certfile,
        timeout_keep_alive,
        timeout_notify,
        limit_concurrency,
        limit_max_requests,
        backlog,
        access_log,
        interface: interface.to_owned(),
        http: http.to_owned(),
        ws: ws.to_owned(),
        proxy_headers,
        forwarded_allow_ips,
        root_path: root_path.to_owned(),
        server_header,
        date_header,
        headers: headers.unwrap_or_default(),
    };
    let awaitable = Server::new_internal(app, config).run(py)?;
    py.import("asyncio")?.call_method1("run", (awaitable,))?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    #[test]
    fn build_http_scope_carries_root_path() {
        Python::initialize();
        Python::attach(|py| {
            let state = PyDict::new(py).into_any().unbind();
            let request = Request::builder()
                .uri("http://example.test/tenant/items?x=1")
                .body(())
                .unwrap();
            let scope = build_http_scope(
                &request,
                &state,
                ConnectionInfo {
                    scheme: "http",
                    client: Some("127.0.0.1:12345".parse().unwrap()),
                    server: "127.0.0.1:8000".parse().unwrap(),
                },
                "/tenant",
            )
            .unwrap();
            let scope = scope.bind(py).cast::<PyDict>().unwrap();
            let root_path: String = scope
                .get_item("root_path")
                .unwrap()
                .unwrap()
                .extract()
                .unwrap();
            assert_eq!(root_path, "/tenant");
        });
    }

    #[test]
    fn default_response_headers_add_server_and_date() {
        let config = ServerConfig::default();
        let headers = default_response_headers(&config, &[]).unwrap();
        assert!(
            headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("server"))
        );
        assert!(
            headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("date"))
        );
    }

    #[test]
    fn build_response_preserves_app_server_header_override() {
        let config = ServerConfig {
            headers: vec![(String::from("x-default"), String::from("on"))],
            ..ServerConfig::default()
        };
        let response = build_response(
            200,
            &[(b"server".to_vec(), b"custom-app".to_vec())],
            b"ok".to_vec(),
            &config,
        )
        .unwrap();
        let headers = response.headers();
        assert_eq!(headers.get("server").unwrap(), "custom-app");
        assert_eq!(headers.get("x-default").unwrap(), "on");
    }

    #[test]
    fn internal_server_error_response_hides_error_details() {
        let error = anyhow::Error::msg("database connection refused").context("request failed");
        let response = internal_server_error_response(&error, &ServerConfig::default());
        let body = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(response.into_body().collect())
            .unwrap()
            .to_bytes();
        let body = std::str::from_utf8(body.as_ref()).unwrap();

        assert_eq!(body, "Internal Server Error");
        assert!(!body.contains("database connection refused"));
        assert!(!body.contains("request failed"));
    }

    #[test]
    fn build_response_strips_crlf_from_header_values() {
        let config = ServerConfig {
            headers: vec![(String::from("x-default"), String::from("line\r\nbreak"))],
            ..ServerConfig::default()
        };
        let response = build_response(
            200,
            &[(b"x-app".to_vec(), b"before\r\nafter\nend".to_vec())],
            b"ok".to_vec(),
            &config,
        )
        .unwrap();
        let headers = response.headers();

        assert_eq!(headers.get("x-default").unwrap(), "linebreak");
        assert_eq!(headers.get("x-app").unwrap(), "beforeafterend");
    }

    #[test]
    #[ignore = "requires a Python asyncio integration harness"]
    fn http_asgi_bridge_collects_response_messages() {
        Python::initialize();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.import("builtins")
                .unwrap()
                .call_method1(
                    "exec",
                    (
                        "async def app(scope, receive, send):\n    message = await receive()\n    assert scope['type'] == 'http'\n    assert scope['path'] == '/hello world'\n    assert scope['root_path'] == '/edge'\n    assert message['body'] == b'payload'\n    await send({'type': 'http.response.start', 'status': 201, 'headers': [(b'content-type', b'text/plain')]})\n    await send({'type': 'http.response.body', 'body': b'accepted', 'more_body': False})",
                        &locals,
                    ),
                )
                .unwrap();
            let app = locals.get_item("app").unwrap().unwrap().unbind();
            let state = PyDict::new(py).into_any().unbind();
            let request = Request::builder()
                .uri("http://example.test/hello%20world?x=1")
                .header("host", "example.test")
                .body(())
                .unwrap();
            let scope = build_http_scope(
                &request,
                &state,
                ConnectionInfo {
                    scheme: "http",
                    client: Some("127.0.0.1:12345".parse().unwrap()),
                    server: "127.0.0.1:8000".parse().unwrap(),
                },
                "/edge",
            )
            .unwrap();
            let messages = runtime
                .block_on(run_http_asgi_app(
                    app,
                    scope,
                    Bytes::from_static(b"payload"),
                ))
                .unwrap();
            let response =
                response_from_http_messages(&messages, &ServerConfig::default()).unwrap();
            assert_eq!(response.status(), StatusCode::CREATED);
            let body = runtime
                .block_on(response.into_body().collect())
                .unwrap()
                .to_bytes();
            assert_eq!(body.as_ref(), b"accepted");
        });
    }
}
