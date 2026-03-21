use anyhow::{Context, anyhow};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http::header::{
    CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL,
    SEC_WEBSOCKET_VERSION, UPGRADE,
};
use http::{Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::{Message, Role};

use super::serve::{ConnectionInfo, py_headers};
use super::{
    HeaderPair, call_asgi_app, make_async_queue_endpoints, message_body, message_bytes,
    message_headers, message_more_body, message_reason, message_status, message_subprotocol,
    message_text, message_type, queue_get, queue_put_nowait, websocket_close_code,
};

pub(crate) fn is_upgrade_request<B>(req: &Request<B>) -> bool {
    req.method() == http::Method::GET
        && header_contains(req, CONNECTION, "upgrade")
        && header_eq(req, UPGRADE, "websocket")
        && header_eq(req, SEC_WEBSOCKET_VERSION, "13")
        && req.headers().contains_key(SEC_WEBSOCKET_KEY)
}

fn header_eq<B>(req: &Request<B>, name: http::header::HeaderName, expected: &str) -> bool {
    req.headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case(expected))
}

fn header_contains<B>(req: &Request<B>, name: http::header::HeaderName, needle: &str) -> bool {
    req.headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|entry| entry.trim().eq_ignore_ascii_case(needle))
        })
}

pub(crate) async fn handle_upgrade(
    app: Py<PyAny>,
    req: &mut Request<Incoming>,
    state: Py<PyAny>,
    info: ConnectionInfo,
    root_path: &str,
) -> anyhow::Result<Response<Full<Bytes>>> {
    let websocket_key = req
        .headers()
        .get(SEC_WEBSOCKET_KEY)
        .ok_or_else(|| anyhow!("missing Sec-WebSocket-Key header"))?
        .to_str()
        .context("invalid Sec-WebSocket-Key header")?
        .to_owned();
    let scope = build_websocket_scope(req, &state, info, root_path)?;
    let (receive_queue, send_queue, receive, send) = Python::attach(make_async_queue_endpoints)?;
    let connect = Python::attach(|py| -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", "websocket.connect")?;
        Ok(message.into_any().unbind())
    })?;
    queue_put_nowait(&receive_queue, connect)?;

    let app_clone = Python::attach(|py| app.clone_ref(py));
    let mut task =
        tokio::spawn(async move { call_asgi_app(&app_clone, scope, receive, send).await });
    let first_message = tokio::select! {
        result = queue_get(&send_queue) => result?,
        result = &mut task => {
            match result {
                Ok(Ok(())) => return simple_response(StatusCode::BAD_REQUEST, b"WebSocket app exited before accepting"),
                Ok(Err(err)) => return Err(anyhow!(err.to_string())),
                Err(err) => return Err(anyhow!(err.to_string())),
            }
        }
    };

    match Python::attach(|py| message_type(py, &first_message))?.as_str() {
        "websocket.accept" => {
            let accept_response = build_switching_protocols_response(
                &websocket_key,
                &Python::attach(|py| message_headers(py, &first_message))?,
                Python::attach(|py| message_subprotocol(py, &first_message))?,
            )?;
            let on_upgrade = hyper::upgrade::on(req);
            tokio::spawn(async move {
                if let Err(error) =
                    run_websocket_session(on_upgrade, receive_queue, send_queue, task).await
                {
                    eprintln!("websocket session error: {error:#}");
                }
            });
            Ok(accept_response)
        }
        "websocket.close" => simple_response(StatusCode::FORBIDDEN, b"WebSocket upgrade rejected"),
        "websocket.http.response.start" => {
            collect_http_denial_response(first_message, send_queue, task).await
        }
        other => Err(anyhow!(
            "unexpected websocket message before handshake: {other}"
        )),
    }
}

fn build_websocket_scope<B>(
    req: &Request<B>,
    state: &Py<PyAny>,
    info: ConnectionInfo,
    root_path: &str,
) -> anyhow::Result<Py<PyAny>> {
    Python::attach(|py| -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        let asgi = PyDict::new(py);
        let extensions = PyDict::new(py);
        let subextensions = PyDict::new(py);
        asgi.set_item("version", "3.0")?;
        asgi.set_item("spec_version", "2.4")?;
        extensions.set_item("websocket.http.response", subextensions)?;

        scope.set_item("type", "websocket")?;
        scope.set_item("asgi", asgi)?;
        scope.set_item("http_version", "1.1")?;
        scope.set_item("scheme", if info.scheme == "https" { "wss" } else { "ws" })?;
        scope.set_item(
            "path",
            percent_encoding::percent_decode_str(req.uri().path())
                .decode_utf8_lossy()
                .into_owned(),
        )?;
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
        if let Some(subprotocols) = req
            .headers()
            .get(SEC_WEBSOCKET_PROTOCOL)
            .and_then(|value| value.to_str().ok())
        {
            let values: Vec<String> = subprotocols
                .split(',')
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .collect();
            scope.set_item("subprotocols", values)?;
        } else {
            scope.set_item("subprotocols", Vec::<String>::new())?;
        }
        scope.set_item("state", state.bind(py).call_method0("copy")?)?;
        scope.set_item("extensions", extensions)?;
        Ok(scope.into_any().unbind())
    })
    .map_err(Into::into)
}

fn build_switching_protocols_response(
    websocket_key: &str,
    headers: &[HeaderPair],
    subprotocol: Option<String>,
) -> anyhow::Result<Response<Full<Bytes>>> {
    let mut builder = Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(CONNECTION, "upgrade")
        .header(UPGRADE, "websocket")
        .header(
            SEC_WEBSOCKET_ACCEPT,
            derive_accept_key(websocket_key.as_bytes()),
        );
    if let Some(subprotocol) = subprotocol {
        builder = builder.header(SEC_WEBSOCKET_PROTOCOL, subprotocol);
    }
    for (name, value) in headers {
        builder = builder.header(name.as_slice(), value.as_slice());
    }
    builder
        .body(Full::from(Bytes::new()))
        .context("failed to build websocket upgrade response")
}

async fn collect_http_denial_response(
    first_message: Py<PyAny>,
    send_queue: Py<PyAny>,
    mut task: tokio::task::JoinHandle<PyResult<()>>,
) -> anyhow::Result<Response<Full<Bytes>>> {
    let status = Python::attach(|py| message_status(py, &first_message))?;
    let headers = Python::attach(|py| message_headers(py, &first_message))?;
    let mut body = Vec::new();
    let mut task_completed = false;

    loop {
        let message = tokio::select! {
            result = queue_get(&send_queue) => result?,
            result = &mut task => {
                task_completed = true;
                match result {
                    Ok(Ok(())) => break,
                    Ok(Err(err)) => return Err(anyhow!(err.to_string())),
                    Err(err) => return Err(anyhow!(err.to_string())),
                }
            }
        };
        let kind = Python::attach(|py| message_type(py, &message))?;
        if kind != "websocket.http.response.body" {
            return Err(anyhow!("unexpected websocket denial message: {kind}"));
        }
        body.extend(Python::attach(|py| message_body(py, &message))?);
        if !Python::attach(|py| message_more_body(py, &message))? {
            break;
        }
    }

    if !task_completed {
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => return Err(anyhow!(err.to_string())),
            Err(err) => return Err(anyhow!(err.to_string())),
        }
    }

    let mut builder = Response::builder().status(status);
    for (name, value) in headers {
        builder = builder.header(name.as_slice(), value.as_slice());
    }
    builder
        .body(Full::from(Bytes::from(body)))
        .context("failed to build websocket denial response")
}

async fn run_websocket_session(
    on_upgrade: hyper::upgrade::OnUpgrade,
    receive_queue: Py<PyAny>,
    send_queue: Py<PyAny>,
    mut task: tokio::task::JoinHandle<PyResult<()>>,
) -> anyhow::Result<()> {
    let upgraded = on_upgrade.await.context("HTTP upgrade failed")?;
    let io = hyper_util::rt::TokioIo::new(upgraded);
    let mut websocket = WebSocketStream::from_raw_socket(io, Role::Server, None).await;

    loop {
        tokio::select! {
            inbound = websocket.next() => {
                let Some(frame) = inbound else {
                    queue_put_nowait(&receive_queue, disconnect_message(1000, None)?)?;
                    break;
                };
                let frame = frame.context("websocket read failed")?;
                if !queue_inbound_frame(&receive_queue, frame)? {
                    break;
                }
            }
            outbound = queue_get(&send_queue) => {
                let outbound = outbound?;
                if !send_outbound_message(&mut websocket, &outbound).await? {
                    break;
                }
            }
            result = &mut task => {
                return match result {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(err)) => Err(anyhow!(err.to_string())),
                    Err(err) => Err(anyhow!(err.to_string())),
                };
            }
        }
    }

    match task.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(err)) => Err(anyhow!(err.to_string())),
        Err(err) => Err(anyhow!(err.to_string())),
    }
}

fn queue_inbound_frame(receive_queue: &Py<PyAny>, frame: Message) -> anyhow::Result<bool> {
    match frame {
        Message::Text(text) => {
            let message = Python::attach(|py| -> PyResult<Py<PyAny>> {
                let message = PyDict::new(py);
                message.set_item("type", "websocket.receive")?;
                message.set_item("text", text.to_string())?;
                Ok(message.into_any().unbind())
            })?;
            queue_put_nowait(receive_queue, message)?;
            Ok(true)
        }
        Message::Binary(bytes) => {
            let message = Python::attach(|py| -> PyResult<Py<PyAny>> {
                let message = PyDict::new(py);
                message.set_item("type", "websocket.receive")?;
                message.set_item("bytes", PyBytes::new(py, bytes.as_ref()))?;
                Ok(message.into_any().unbind())
            })?;
            queue_put_nowait(receive_queue, message)?;
            Ok(true)
        }
        Message::Close(frame) => {
            let (code, reason) = match frame {
                Some(frame) => (u16::from(frame.code), Some(frame.reason.to_string())),
                None => (1000, None),
            };
            queue_put_nowait(receive_queue, disconnect_message(code, reason.as_deref())?)?;
            Ok(false)
        }
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => Ok(true),
    }
}

fn disconnect_message(code: u16, reason: Option<&str>) -> anyhow::Result<Py<PyAny>> {
    Python::attach(|py| -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", "websocket.disconnect")?;
        message.set_item("code", code)?;
        if let Some(reason) = reason {
            message.set_item("reason", reason)?;
        }
        Ok(message.into_any().unbind())
    })
    .map_err(Into::into)
}

async fn send_outbound_message(
    websocket: &mut WebSocketStream<hyper_util::rt::TokioIo<hyper::upgrade::Upgraded>>,
    message: &Py<PyAny>,
) -> anyhow::Result<bool> {
    match Python::attach(|py| message_type(py, message))?.as_str() {
        "websocket.send" => {
            let text = Python::attach(|py| message_text(py, message))?;
            let bytes = Python::attach(|py| message_bytes(py, message))?;
            if let Some(text) = text {
                websocket
                    .send(Message::Text(text.into()))
                    .await
                    .context("failed to send websocket text frame")?;
            } else if let Some(bytes) = bytes {
                websocket
                    .send(Message::Binary(bytes.into()))
                    .await
                    .context("failed to send websocket binary frame")?;
            } else {
                return Err(anyhow!("websocket.send requires text or bytes"));
            }
            Ok(true)
        }
        "websocket.close" => {
            let code = Python::attach(|py| websocket_close_code(py, message))?;
            let reason = Python::attach(|py| message_reason(py, message))?.unwrap_or_default();
            websocket
                .close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
                    code: tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::from(
                        code,
                    ),
                    reason: reason.into(),
                }))
                .await
                .context("failed to close websocket connection")?;
            Ok(false)
        }
        other => Err(anyhow!("unexpected outbound websocket message: {other}")),
    }
}

fn simple_response(
    status: StatusCode,
    body: &'static [u8],
) -> anyhow::Result<Response<Full<Bytes>>> {
    Response::builder()
        .status(status)
        .body(Full::from(Bytes::from_static(body)))
        .context("failed to build websocket HTTP response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_websocket_upgrade_request() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "keep-alive, Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(is_upgrade_request(&request));
    }

    #[test]
    fn rejects_post_upgrade_request() {
        let request = Request::builder()
            .method(http::Method::POST)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(!is_upgrade_request(&request));
    }

    #[test]
    fn rejects_missing_websocket_key() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .body(())
            .unwrap();
        assert!(!is_upgrade_request(&request));
    }

    #[test]
    fn rejects_wrong_version() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "Upgrade")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "8")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(!is_upgrade_request(&request));
    }

    #[test]
    fn rejects_missing_upgrade_header() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "Upgrade")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(!is_upgrade_request(&request));
    }

    #[test]
    fn rejects_missing_connection_upgrade() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "keep-alive")
            .header(UPGRADE, "websocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(!is_upgrade_request(&request));
    }

    #[test]
    fn upgrade_header_is_case_insensitive() {
        let request = Request::builder()
            .method(http::Method::GET)
            .header(CONNECTION, "UPGRADE")
            .header(UPGRADE, "WebSocket")
            .header(SEC_WEBSOCKET_VERSION, "13")
            .header(SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
            .body(())
            .unwrap();
        assert!(is_upgrade_request(&request));
    }
}
