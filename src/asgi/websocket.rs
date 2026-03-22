use crate::asgi::request::{Headers, QueryParams, build_url_from_scope, parse_cookies, scope_dict};
use crate::server::{
    await_python_awaitable, header_pairs_to_pylist, message_bytes, message_reason, message_type,
    py_none, websocket_close_code,
};
use pyo3::exceptions::{PyOSError, PyRuntimeError, PyStopAsyncIteration};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

const MAX_WS_MESSAGE_SIZE: usize = 16_777_216; // 16 MB

#[derive(Debug)]
#[pyclass]
pub struct WebSocket {
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
    client_state: WebSocketState,
    application_state: WebSocketState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WebSocketState {
    Connecting,
    Connected,
    Disconnected,
}

#[derive(Clone, Copy)]
enum IteratorMode {
    Text,
    Bytes,
    Json,
}

#[pyclass]
struct WebSocketIterator {
    websocket: Py<WebSocket>,
    mode: IteratorMode,
}

#[pyclass(extends = pyo3::exceptions::PyException, subclass)]
pub struct WebSocketDisconnect {
    #[pyo3(get)]
    pub code: u16,
    #[pyo3(get)]
    pub reason: String,
}

#[pyclass]
pub struct WebSocketClose {
    #[pyo3(get)]
    code: u16,
    #[pyo3(get)]
    reason: String,
}

fn runtime_error(message: impl Into<String>) -> PyErr {
    PyRuntimeError::new_err(message.into())
}

fn invalid_mode(mode: &str) -> PyErr {
    runtime_error(format!(
        "The \"mode\" argument should be \"text\" or \"binary\", got {mode:?}."
    ))
}

fn disconnect_error(code: u16, reason: Option<String>) -> PyErr {
    PyErr::new::<WebSocketDisconnect, _>((code, reason))
}

fn ensure_ws_message_size(size: usize) -> PyResult<()> {
    if size > MAX_WS_MESSAGE_SIZE {
        return Err(runtime_error(format!(
            "WebSocket message exceeds maximum size of {MAX_WS_MESSAGE_SIZE} bytes."
        )));
    }
    Ok(())
}

fn validate_receive_message_size(py: Python<'_>, message: &Py<PyAny>, kind: &str) -> PyResult<()> {
    if kind != "websocket.receive" {
        return Ok(());
    }
    if let Some(text) = crate::server::message_text(py, message)? {
        ensure_ws_message_size(text.len())?;
    }
    if let Some(bytes) = message_bytes(py, message)? {
        ensure_ws_message_size(bytes.len())?;
    }
    Ok(())
}

fn build_message<F>(py: Python<'_>, builder: F) -> PyResult<Py<PyAny>>
where
    F: FnOnce(&Bound<'_, PyDict>) -> PyResult<()>,
{
    let message = PyDict::new(py);
    builder(&message)?;
    Ok(message.into_any().unbind())
}

fn json_dumps(py: Python<'_>, value: &Py<PyAny>) -> PyResult<String> {
    let kwargs = PyDict::new(py);
    kwargs.set_item("separators", (",", ":"))?;
    kwargs.set_item("ensure_ascii", false)?;
    py.import("json")?
        .call_method("dumps", (value.bind(py),), Some(&kwargs))?
        .extract()
}

fn json_loads(py: Python<'_>, text: &str) -> PyResult<Py<PyAny>> {
    Ok(py.import("json")?.call_method1("loads", (text,))?.unbind())
}

async fn call_receive(receive: &Py<PyAny>) -> PyResult<Py<PyAny>> {
    let awaitable =
        Python::attach(|py| -> PyResult<Py<PyAny>> { Ok(receive.bind(py).call0()?.unbind()) })?;
    await_python_awaitable(awaitable).await
}

async fn call_send(send: &Py<PyAny>, message: Py<PyAny>) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(send.bind(py).call1((message.bind(py),))?.unbind())
    })?;
    await_python_awaitable(awaitable).await?;
    Ok(())
}

async fn receive_message(websocket: &Py<WebSocket>) -> PyResult<Py<PyAny>> {
    let (receive, state) = Python::attach(|py| -> PyResult<(Py<PyAny>, WebSocketState)> {
        let websocket = websocket.borrow(py);
        Ok((websocket.receive.clone_ref(py), websocket.client_state))
    })?;

    let message = call_receive(&receive).await?;

    Python::attach(|py| {
        let kind = message_type(py, &message)?;
        match state {
            WebSocketState::Connecting => {
                if kind != "websocket.connect" {
                    return Err(runtime_error(format!(
                        "Expected ASGI message \"websocket.connect\", but got {kind:?}"
                    )));
                }
                websocket.borrow_mut(py).client_state = WebSocketState::Connected;
            }
            WebSocketState::Connected => {
                if kind != "websocket.receive" && kind != "websocket.disconnect" {
                    return Err(runtime_error(format!(
                        "Expected ASGI message \"websocket.receive\" or \"websocket.disconnect\", but got {kind:?}"
                    )));
                }
                if kind == "websocket.disconnect" {
                    websocket.borrow_mut(py).client_state = WebSocketState::Disconnected;
                }
            }
            WebSocketState::Disconnected => {
                return Err(runtime_error(
                    "Cannot call \"receive\" once a disconnect message has been received.",
                ));
            }
        }
        validate_receive_message_size(py, &message, &kind)?;
        Ok(())
    })?;

    Ok(message)
}

async fn send_message(websocket: &Py<WebSocket>, message: Py<PyAny>) -> PyResult<()> {
    let (send, state, next_state) = Python::attach(|py| {
        let websocket_ref = websocket.borrow(py);
        let kind = message_type(py, &message)?;
        let next_state = match websocket_ref.application_state {
            WebSocketState::Connecting => match kind.as_str() {
                "websocket.accept" => WebSocketState::Connected,
                "websocket.close" => WebSocketState::Disconnected,
                _ => {
                    return Err(runtime_error(format!(
                        "Expected ASGI message \"websocket.accept\" or \"websocket.close\", but got {kind:?}",
                    )));
                }
            },
            WebSocketState::Connected => match kind.as_str() {
                "websocket.send" => WebSocketState::Connected,
                "websocket.close" => WebSocketState::Disconnected,
                _ => {
                    return Err(runtime_error(format!(
                        "Expected ASGI message \"websocket.send\" or \"websocket.close\", but got {kind:?}",
                    )));
                }
            },
            WebSocketState::Disconnected => {
                return Err(runtime_error(
                    "Cannot call \"send\" once a close message has been sent.",
                ));
            }
        };

        Ok((
            websocket_ref.send.clone_ref(py),
            websocket_ref.application_state,
            next_state,
        ))
    })?;

    match call_send(&send, message).await {
        Ok(()) => Python::attach(|py| {
            websocket.borrow_mut(py).application_state = next_state;
            Ok(())
        }),
        Err(err) => {
            let is_os_error = Python::attach(|py| err.is_instance_of::<PyOSError>(py));
            if is_os_error && state == WebSocketState::Connected {
                Python::attach(|py| {
                    websocket.borrow_mut(py).application_state = WebSocketState::Disconnected;
                });
                Err(disconnect_error(1006, None))
            } else {
                Err(err)
            }
        }
    }
}

fn ensure_application_connected(websocket: &Py<WebSocket>) -> PyResult<()> {
    Python::attach(|py| {
        if websocket.borrow(py).application_state == WebSocketState::Connected {
            Ok(())
        } else {
            Err(runtime_error(
                "WebSocket is not connected. Need to call \"accept\" first.",
            ))
        }
    })
}

fn raise_on_disconnect(py: Python<'_>, message: &Py<PyAny>) -> PyResult<()> {
    if message_type(py, message)? == "websocket.disconnect" {
        return Err(disconnect_error(
            websocket_close_code(py, message)?,
            message_reason(py, message)?,
        ));
    }
    Ok(())
}

async fn receive_text_impl(websocket: &Py<WebSocket>) -> PyResult<Py<PyAny>> {
    ensure_application_connected(websocket)?;
    let message = receive_message(websocket).await?;
    Python::attach(|py| {
        raise_on_disconnect(py, &message)?;
        let text = crate::server::message_text(py, &message)?
            .ok_or_else(|| runtime_error("Expected ASGI websocket text message."))?;
        Ok(text.into_pyobject(py)?.into_any().unbind())
    })
}

async fn receive_bytes_impl(websocket: &Py<WebSocket>) -> PyResult<Py<PyAny>> {
    ensure_application_connected(websocket)?;
    let message = receive_message(websocket).await?;
    Python::attach(|py| {
        raise_on_disconnect(py, &message)?;
        let bytes = message_bytes(py, &message)?
            .ok_or_else(|| runtime_error("Expected ASGI websocket binary message."))?;
        Ok(PyBytes::new(py, &bytes).into_any().unbind())
    })
}

async fn receive_json_impl(websocket: &Py<WebSocket>, mode: String) -> PyResult<Py<PyAny>> {
    if mode != "text" && mode != "binary" {
        return Err(invalid_mode(&mode));
    }
    ensure_application_connected(websocket)?;
    let message = receive_message(websocket).await?;
    Python::attach(|py| {
        raise_on_disconnect(py, &message)?;
        let text = match mode.as_str() {
            "text" => crate::server::message_text(py, &message)?
                .ok_or_else(|| runtime_error("Expected ASGI websocket text message."))?,
            "binary" => {
                let bytes = message_bytes(py, &message)?
                    .ok_or_else(|| runtime_error("Expected ASGI websocket binary message."))?;
                String::from_utf8(bytes).map_err(|err| runtime_error(err.to_string()))?
            }
            _ => unreachable!(),
        };
        json_loads(py, &text)
    })
}

async fn send_text_impl(websocket: &Py<WebSocket>, data: String) -> PyResult<()> {
    let message = Python::attach(|py| {
        build_message(py, |message| {
            message.set_item("type", "websocket.send")?;
            message.set_item("text", data)?;
            Ok(())
        })
    })?;
    send_message(websocket, message).await
}

async fn send_bytes_impl(websocket: &Py<WebSocket>, data: Vec<u8>) -> PyResult<()> {
    let message = Python::attach(|py| {
        build_message(py, |message| {
            message.set_item("type", "websocket.send")?;
            message.set_item("bytes", PyBytes::new(py, &data))?;
            Ok(())
        })
    })?;
    send_message(websocket, message).await
}

async fn send_json_impl(websocket: &Py<WebSocket>, data: Py<PyAny>, mode: String) -> PyResult<()> {
    if mode != "text" && mode != "binary" {
        return Err(invalid_mode(&mode));
    }
    let encoded = Python::attach(|py| json_dumps(py, &data))?;
    if mode == "text" {
        send_text_impl(websocket, encoded).await
    } else {
        send_bytes_impl(websocket, encoded.into_bytes()).await
    }
}

async fn close_impl(websocket: &Py<WebSocket>, code: u16, reason: String) -> PyResult<()> {
    let message = Python::attach(|py| {
        build_message(py, |message| {
            message.set_item("type", "websocket.close")?;
            message.set_item("code", code)?;
            message.set_item("reason", reason)?;
            Ok(())
        })
    })?;
    send_message(websocket, message).await
}

fn iterator_result(
    websocket: Py<WebSocket>,
    mode: IteratorMode,
    py: Python<'_>,
) -> PyResult<Py<PyAny>> {
    Ok(Py::new(py, WebSocketIterator { websocket, mode })?.into_any())
}

#[pymethods]
impl WebSocket {
    #[new]
    fn new(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Self> {
        let scope_dict = scope_dict(scope.bind(py))?;
        let scope_type = scope_dict
            .get_item("type")?
            .ok_or_else(|| runtime_error("WebSocket scope missing type"))?
            .extract::<String>()?;
        if scope_type != "websocket" {
            return Err(runtime_error("WebSocket scope must be of type 'websocket'"));
        }

        Ok(Self {
            scope,
            receive,
            send,
            client_state: WebSocketState::Connecting,
            application_state: WebSocketState::Connecting,
        })
    }

    #[getter]
    fn url(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        let url = build_url_from_scope(&scope)?;
        let module = py.import("_fasterapi")?;
        Ok(module.getattr("URL")?.call1((url,))?.unbind())
    }

    #[getter]
    fn headers(&self, py: Python<'_>) -> PyResult<Py<Headers>> {
        Py::new(py, Headers::from_scope(&scope_dict(self.scope.bind(py))?)?)
    }

    #[getter]
    fn query_params(&self, py: Python<'_>) -> PyResult<Py<QueryParams>> {
        let scope = scope_dict(self.scope.bind(py))?;
        let query_string = if let Some(value) = scope.get_item("query_string")? {
            value.extract::<Vec<u8>>()?
        } else {
            Vec::new()
        };
        Py::new(py, QueryParams::from_bytes(&query_string))
    }

    #[getter]
    fn path_params(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        if let Some(path_params) = scope.get_item("path_params")? {
            Ok(path_params.unbind())
        } else {
            Ok(PyDict::new(py).into_any().unbind())
        }
    }

    #[getter]
    fn cookies(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let result = PyDict::new(py);
        let headers = self.headers(py)?;
        for header in headers.bind(py).borrow().values_for("cookie") {
            for (key, value) in parse_cookies(&header) {
                result.set_item(key, value)?;
            }
        }
        Ok(result.into_any().unbind())
    }

    #[getter]
    fn client(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        if let Some(value) = scope.get_item("client")? {
            Ok(value.unbind())
        } else {
            Ok(py_none(py))
        }
    }

    #[getter]
    fn state(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        let state = if let Some(value) = scope.get_item("state")? {
            value
        } else {
            let state = PyDict::new(py);
            scope.set_item("state", &state)?;
            state.into_any()
        };
        if state.get_type().name()? == "State" {
            Ok(state.unbind())
        } else {
            let module = py.import("_fasterapi")?;
            Ok(module.getattr("State")?.call1((state,))?.unbind())
        }
    }

    #[getter]
    fn scope(&self, py: Python<'_>) -> Py<PyAny> {
        self.scope.clone_ref(py)
    }

    #[pyo3(signature = (subprotocol=None, headers=None))]
    fn accept(
        slf: Py<Self>,
        py: Python<'_>,
        subprotocol: Option<String>,
        headers: Option<Py<PyAny>>,
    ) -> PyResult<Bound<'_, PyAny>> {
        let headers = match headers {
            Some(headers) => {
                Python::attach(|py| headers.bind(py).extract::<Vec<(Vec<u8>, Vec<u8>)>>())?
            }
            None => Vec::new(),
        };

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let should_receive =
                Python::attach(|py| slf.borrow(py).client_state == WebSocketState::Connecting);
            if should_receive {
                receive_message(&slf).await?;
            }

            let message = Python::attach(|py| {
                let header_list = header_pairs_to_pylist(py, &headers)?;
                build_message(py, |message| {
                    message.set_item("type", "websocket.accept")?;
                    message.set_item("subprotocol", subprotocol)?;
                    message.set_item("headers", header_list)?;
                    Ok(())
                })
            })?;
            send_message(&slf, message).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn send_text(slf: Py<Self>, py: Python<'_>, data: String) -> PyResult<Bound<'_, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            send_text_impl(&slf, data).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn send_bytes(slf: Py<Self>, py: Python<'_>, data: Vec<u8>) -> PyResult<Bound<'_, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            send_bytes_impl(&slf, data).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    #[pyo3(signature = (data, mode="text"))]
    fn send_json<'py>(
        slf: Py<Self>,
        py: Python<'py>,
        data: Py<PyAny>,
        mode: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        let mode = mode.to_owned();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            send_json_impl(&slf, data, mode).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn receive_text(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move { receive_text_impl(&slf).await })
    }

    fn receive_bytes(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(
            py,
            async move { receive_bytes_impl(&slf).await },
        )
    }

    #[pyo3(signature = (mode="text"))]
    fn receive_json<'py>(
        slf: Py<Self>,
        py: Python<'py>,
        mode: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        let mode = mode.to_owned();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            receive_json_impl(&slf, mode).await
        })
    }

    #[pyo3(signature = (code=1000, reason=None))]
    fn close(
        slf: Py<Self>,
        py: Python<'_>,
        code: u16,
        reason: Option<String>,
    ) -> PyResult<Bound<'_, PyAny>> {
        let reason = reason.unwrap_or_default();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            close_impl(&slf, code, reason).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn iter_text(slf: Py<Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        iterator_result(slf, IteratorMode::Text, py)
    }

    fn iter_bytes(slf: Py<Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        iterator_result(slf, IteratorMode::Bytes, py)
    }

    fn iter_json(slf: Py<Self>, py: Python<'_>) -> PyResult<Py<PyAny>> {
        iterator_result(slf, IteratorMode::Json, py)
    }
}

#[pymethods]
impl WebSocketIterator {
    fn __aiter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    fn __anext__(slf: Py<Self>, py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
        let (websocket, mode) = Python::attach(|py| -> PyResult<(Py<WebSocket>, IteratorMode)> {
            let iterator = slf.borrow(py);
            Ok((iterator.websocket.clone_ref(py), iterator.mode))
        })?;

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let next_item = match mode {
                IteratorMode::Text => receive_text_impl(&websocket).await,
                IteratorMode::Bytes => receive_bytes_impl(&websocket).await,
                IteratorMode::Json => receive_json_impl(&websocket, String::from("text")).await,
            };

            match next_item {
                Ok(value) => Ok(value),
                Err(err) => {
                    let is_disconnect =
                        Python::attach(|py| err.matches(py, py.get_type::<WebSocketDisconnect>()))?;
                    if is_disconnect {
                        Err(PyStopAsyncIteration::new_err(()))
                    } else {
                        Err(err)
                    }
                }
            }
        })
    }
}

#[pymethods]
impl WebSocketDisconnect {
    #[new]
    #[pyo3(signature = (code=1000, reason=None))]
    fn new(code: u16, reason: Option<String>) -> Self {
        Self {
            code,
            reason: reason.unwrap_or_default(),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "WebSocketDisconnect(code={}, reason={:?})",
            self.code, self.reason
        )
    }

    fn __str__(&self) -> String {
        format!("{}: {}", self.code, self.reason)
    }
}

#[pymethods]
impl WebSocketClose {
    #[new]
    #[pyo3(signature = (code=1000, reason=None))]
    fn new(code: u16, reason: Option<String>) -> Self {
        Self {
            code,
            reason: reason.unwrap_or_default(),
        }
    }

    fn __call__(
        slf: Py<Self>,
        py: Python<'_>,
        _scope: Py<PyAny>,
        _receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'_, PyAny>> {
        let (code, reason) = Python::attach(|py| -> PyResult<(u16, String)> {
            let response = slf.borrow(py);
            Ok::<(u16, String), PyErr>((response.code, response.reason.clone()))
        })?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let message = Python::attach(|py| {
                build_message(py, |message| {
                    message.set_item("type", "websocket.close")?;
                    message.set_item("code", code)?;
                    message.set_item("reason", &reason)?;
                    Ok(())
                })
            })?;
            call_send(&send, message).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<WebSocket>()?;
    m.add_class::<WebSocketDisconnect>()?;
    m.add_class::<WebSocketClose>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{make_async_queue_endpoints, queue_put_nowait};
    use pyo3::types::{PyDict, PyList, PyTuple};

    fn make_scope(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        let path_params = PyDict::new(py);
        path_params.set_item("room", "lobby")?;
        let state = PyDict::new(py);
        state.set_item("visits", 3)?;

        scope.set_item("type", "websocket")?;
        scope.set_item("scheme", "ws")?;
        scope.set_item("root_path", "/root")?;
        scope.set_item("path", "/ws/chat")?;
        scope.set_item("query_string", b"token=abc&token=def")?;
        scope.set_item(
            "headers",
            vec![
                (b"host".to_vec(), b"example.com".to_vec()),
                (b"cookie".to_vec(), b"session=abc; theme=dark".to_vec()),
            ],
        )?;
        scope.set_item("client", ("127.0.0.1", 50000))?;
        scope.set_item("path_params", path_params)?;
        scope.set_item("state", state)?;
        Ok(scope.into_any().unbind())
    }

    fn make_message(
        py: Python<'_>,
        type_: &str,
        text: Option<&str>,
        bytes: Option<&[u8]>,
        code: Option<u16>,
        reason: Option<&str>,
    ) -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", type_)?;
        if let Some(text) = text {
            message.set_item("text", text)?;
        }
        if let Some(bytes) = bytes {
            message.set_item("bytes", PyBytes::new(py, bytes))?;
        }
        if let Some(code) = code {
            message.set_item("code", code)?;
        }
        if let Some(reason) = reason {
            message.set_item("reason", reason)?;
        }
        Ok(message.into_any().unbind())
    }

    fn websocket_with_messages(
        py: Python<'_>,
        inbound: Vec<Py<PyAny>>,
    ) -> PyResult<(Py<WebSocket>, Py<PyAny>, Py<PyAny>)> {
        let (receive_queue, send_queue, receive, send) = make_async_queue_endpoints(py)?;
        for message in inbound {
            queue_put_nowait(&receive_queue, message)?;
        }
        let websocket = Py::new(py, WebSocket::new(py, make_scope(py)?, receive, send)?)?;
        Ok((websocket, receive_queue, send_queue))
    }

    fn pop_sent<'py>(py: Python<'py>, send_queue: &Py<PyAny>) -> PyResult<Bound<'py, PyDict>> {
        let message = send_queue.bind(py).call_method0("get_nowait")?;
        Ok(message.cast::<PyDict>()?.clone())
    }

    #[test]
    #[cfg(feature = "testing")]
    fn websocket_requires_websocket_scope() {
        Python::initialize();
        Python::attach(|py| {
            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            let (_, _, receive, send) = make_async_queue_endpoints(py).unwrap();
            let result = WebSocket::new(py, scope.into_any().unbind(), receive, send);
            let err = match result {
                Ok(_) => panic!("non-websocket scope must fail"),
                Err(err) => err,
            };
            assert!(err.is_instance_of::<PyRuntimeError>(py));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn properties_expose_scope_derived_values() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (websocket, _, _) = websocket_with_messages(py, vec![])?;
            let websocket_ref = websocket.borrow(py);

            assert_eq!(
                websocket_ref.url(py)?.bind(py).str()?.to_str()?,
                "ws://example.com/root/ws/chat?token=abc&token=def"
            );
            assert_eq!(
                websocket_ref.headers(py)?.bind(py).borrow().getlist("host"),
                vec![String::from("example.com")]
            );
            let query_params = websocket_ref.query_params(py)?;
            let query_items: Vec<(String, String)> = query_params
                .bind(py)
                .call_method0("multi_items")?
                .extract()?;
            assert_eq!(
                query_items,
                vec![
                    (String::from("token"), String::from("abc")),
                    (String::from("token"), String::from("def"))
                ]
            );
            assert_eq!(
                websocket_ref
                    .path_params(py)?
                    .bind(py)
                    .get_item("room")?
                    .extract::<String>()?,
                "lobby"
            );
            assert_eq!(
                websocket_ref
                    .cookies(py)?
                    .bind(py)
                    .get_item("session")?
                    .extract::<String>()?,
                "abc"
            );
            assert_eq!(
                websocket_ref
                    .cookies(py)?
                    .bind(py)
                    .get_item("theme")?
                    .extract::<String>()?,
                "dark"
            );
            assert_eq!(
                websocket_ref
                    .client(py)?
                    .bind(py)
                    .extract::<(String, u16)>()?,
                (String::from("127.0.0.1"), 50000)
            );
            assert_eq!(
                websocket_ref
                    .state(py)?
                    .bind(py)
                    .getattr("visits")?
                    .extract::<i32>()?,
                3
            );
            assert_eq!(
                websocket_ref
                    .scope(py)
                    .bind(py)
                    .get_item("type")?
                    .extract::<String>()?,
                "websocket"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn accept_sends_expected_message_and_connects() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let (websocket, _, send_queue) = websocket_with_messages(py, vec![connect])?;
            let headers = PyList::empty(py);
            headers.append((PyBytes::new(py, b"x-test"), PyBytes::new(py, b"1")))?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("subprotocol", "chat")?;
            kwargs.set_item("headers", headers.into_any())?;

            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                kwargs,
            )?;

            let sent = pop_sent(py, &send_queue)?;
            assert_eq!(
                sent.get_item("type")?.unwrap().extract::<String>()?,
                "websocket.accept"
            );
            assert_eq!(
                sent.get_item("subprotocol")?.unwrap().extract::<String>()?,
                "chat"
            );
            assert_eq!(
                sent.get_item("headers")?
                    .unwrap()
                    .extract::<Vec<(Vec<u8>, Vec<u8>)>>()?,
                vec![(b"x-test".to_vec(), b"1".to_vec())]
            );

            let websocket_ref = websocket.borrow(py);
            assert_eq!(websocket_ref.client_state, WebSocketState::Connected);
            assert_eq!(websocket_ref.application_state, WebSocketState::Connected);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn send_text_sends_websocket_text_message() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let (websocket, _, send_queue) = websocket_with_messages(py, vec![connect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("send_text")?,
                PyTuple::new(py, ["hello"])?,
                PyDict::new(py),
            )?;

            let _accept = pop_sent(py, &send_queue)?;
            let sent = pop_sent(py, &send_queue)?;
            assert_eq!(
                sent.get_item("type")?.unwrap().extract::<String>()?,
                "websocket.send"
            );
            assert_eq!(
                sent.get_item("text")?.unwrap().extract::<String>()?,
                "hello"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn send_bytes_sends_websocket_binary_message() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let (websocket, _, send_queue) = websocket_with_messages(py, vec![connect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("send_bytes")?,
                PyTuple::new(py, [PyBytes::new(py, b"hello")])?,
                PyDict::new(py),
            )?;

            let _accept = pop_sent(py, &send_queue)?;
            let sent = pop_sent(py, &send_queue)?;
            assert_eq!(
                sent.get_item("type")?.unwrap().extract::<String>()?,
                "websocket.send"
            );
            assert_eq!(
                sent.get_item("bytes")?.unwrap().extract::<Vec<u8>>()?,
                b"hello".to_vec()
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn receive_text_updates_disconnect_state_and_raises() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let disconnect = make_message(
                py,
                "websocket.disconnect",
                None,
                None,
                Some(1001),
                Some("bye"),
            )?;
            let (websocket, _, _) = websocket_with_messages(py, vec![connect, disconnect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;

            let err = crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("receive_text")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )
            .unwrap_err();
            assert!(err.matches(py, py.get_type::<WebSocketDisconnect>())?);
            assert_eq!(
                websocket.borrow(py).client_state,
                WebSocketState::Disconnected
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn receive_bytes_returns_payload() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let receive = make_message(py, "websocket.receive", None, Some(b"bytes"), None, None)?;
            let (websocket, _, _) = websocket_with_messages(py, vec![connect, receive])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            let result = crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("receive_bytes")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            assert_eq!(result.bind(py).extract::<Vec<u8>>()?, b"bytes".to_vec());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn receive_bytes_rejects_oversized_payload() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let oversized = vec![b'a'; MAX_WS_MESSAGE_SIZE + 1];
            let receive =
                make_message(py, "websocket.receive", None, Some(&oversized), None, None)?;
            let (websocket, _, _) = websocket_with_messages(py, vec![connect, receive])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;

            let err = crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("receive_bytes")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )
            .unwrap_err();
            assert!(err.is_instance_of::<PyRuntimeError>(py));
            assert!(err.to_string().contains(&MAX_WS_MESSAGE_SIZE.to_string()));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn send_json_supports_text_and_binary_modes() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let (websocket, _, send_queue) = websocket_with_messages(py, vec![connect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            let payload = PyDict::new(py);
            payload.set_item("hello", "world")?;

            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("send_json")?,
                PyTuple::new(py, [payload.clone()])?,
                PyDict::new(py),
            )?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("mode", "binary")?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("send_json")?,
                PyTuple::new(py, [payload])?,
                kwargs,
            )?;

            let _accept = pop_sent(py, &send_queue)?;
            let text = pop_sent(py, &send_queue)?;
            let binary = pop_sent(py, &send_queue)?;
            assert_eq!(
                text.get_item("text")?.unwrap().extract::<String>()?,
                "{\"hello\":\"world\"}"
            );
            assert_eq!(
                binary.get_item("bytes")?.unwrap().extract::<Vec<u8>>()?,
                br#"{"hello":"world"}"#.to_vec()
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn receive_json_supports_text_and_binary_modes() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let text = make_message(
                py,
                "websocket.receive",
                Some(r#"{"hello":"world"}"#),
                None,
                None,
                None,
            )?;
            let binary = make_message(
                py,
                "websocket.receive",
                None,
                Some(br#"{"answer":42}"#),
                None,
                None,
            )?;
            let (websocket, _, _) = websocket_with_messages(py, vec![connect, text, binary])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;

            let text_result = crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("receive_json")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            assert_eq!(
                text_result
                    .bind(py)
                    .get_item("hello")?
                    .extract::<String>()?,
                "world"
            );
            let binary_result = crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("receive_json")?,
                PyTuple::new(py, ["binary"])?,
                PyDict::new(py),
            )?;
            assert_eq!(
                binary_result
                    .bind(py)
                    .get_item("answer")?
                    .extract::<i32>()?,
                42
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn close_sends_code_and_reason_and_disconnects() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let (websocket, _, send_queue) = websocket_with_messages(py, vec![connect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("code", 1001u16)?;
            kwargs.set_item("reason", "bye")?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("close")?,
                PyTuple::empty(py),
                kwargs,
            )?;

            let _accept = pop_sent(py, &send_queue)?;
            let close = pop_sent(py, &send_queue)?;
            assert_eq!(
                close.get_item("type")?.unwrap().extract::<String>()?,
                "websocket.close"
            );
            assert_eq!(close.get_item("code")?.unwrap().extract::<u16>()?, 1001);
            assert_eq!(
                close.get_item("reason")?.unwrap().extract::<String>()?,
                "bye"
            );
            assert_eq!(
                websocket.borrow(py).application_state,
                WebSocketState::Disconnected
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn iter_text_stops_on_disconnect() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let connect = make_message(py, "websocket.connect", None, None, None, None)?;
            let first = make_message(py, "websocket.receive", Some("hello"), None, None, None)?;
            let disconnect =
                make_message(py, "websocket.disconnect", None, None, Some(1000), None)?;
            let (websocket, _, _) = websocket_with_messages(py, vec![connect, first, disconnect])?;
            crate::server::run_in_event_loop(
                py,
                websocket.bind(py).getattr("accept")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;

            let iterator = websocket.bind(py).call_method0("iter_text")?;
            let first_item = crate::server::run_in_event_loop(
                py,
                iterator.getattr("__anext__")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )?;
            assert_eq!(first_item.bind(py).extract::<String>()?, "hello");
            let err = crate::server::run_in_event_loop(
                py,
                iterator.getattr("__anext__")?,
                PyTuple::empty(py),
                PyDict::new(py),
            )
            .unwrap_err();
            assert!(err.is_instance_of::<PyStopAsyncIteration>(py));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn websocket_disconnect_exception_fields() {
        let exc = WebSocketDisconnect::new(1003, Some(String::from("unsupported")));
        assert_eq!(exc.code, 1003);
        assert_eq!(exc.reason, "unsupported");
        assert_eq!(exc.__str__(), "1003: unsupported");
        assert_eq!(
            exc.__repr__(),
            "WebSocketDisconnect(code=1003, reason=\"unsupported\")"
        );
    }

    #[test]
    #[cfg(feature = "testing")]
    fn websocket_close_callable_sends_close_message() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let (_, send_queue, receive, send) = make_async_queue_endpoints(py)?;
            let response = Py::new(py, WebSocketClose::new(1008, Some(String::from("denied"))))?;
            crate::server::run_in_event_loop(
                py,
                response.bind(py).getattr("__call__")?,
                PyTuple::new(py, [make_scope(py)?, receive, send])?,
                PyDict::new(py),
            )?;
            let sent = pop_sent(py, &send_queue)?;
            assert_eq!(
                sent.get_item("type")?.unwrap().extract::<String>()?,
                "websocket.close"
            );
            assert_eq!(sent.get_item("code")?.unwrap().extract::<u16>()?, 1008);
            assert_eq!(
                sent.get_item("reason")?.unwrap().extract::<String>()?,
                "denied"
            );
            Ok(())
        })
        .unwrap();
    }
}
