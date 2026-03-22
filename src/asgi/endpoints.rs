use pyo3::exceptions::{PyAttributeError, PyKeyError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyModule, PyNone};

use super::request::Request;
use super::response::PlainTextResponse;
use crate::exceptions::HTTPException;
use crate::server::await_python_awaitable;

const WS_NORMAL_CLOSURE: u16 = 1000;
const WS_UNSUPPORTED_DATA: u16 = 1003;
const WS_INTERNAL_ERROR: u16 = 1011;

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn scope_type(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<String> {
    scope
        .bind(py)
        .cast::<PyDict>()?
        .get_item("type")?
        .ok_or_else(|| PyKeyError::new_err("type"))?
        .extract()
}

fn scope_method(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<String> {
    scope
        .bind(py)
        .cast::<PyDict>()?
        .get_item("method")?
        .ok_or_else(|| PyKeyError::new_err("method"))?
        .extract::<String>()
        .map(|value| value.to_ascii_uppercase())
}

fn scope_has_app(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<bool> {
    Ok(scope.bind(py).cast::<PyDict>()?.get_item("app")?.is_some())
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
    await_python_awaitable(awaitable).await
}

async fn call_python_callable1(callable: Py<PyAny>, arg: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let (result, awaitable) = Python::attach(|py| -> PyResult<(Py<PyAny>, Option<Py<PyAny>>)> {
        let result = callable.bind(py).call1((arg.bind(py),))?;
        let awaitable = maybe_awaitable(py, result.clone())?;
        Ok((result.unbind(), awaitable))
    })?;
    if let Some(awaitable) = awaitable {
        await_python(awaitable).await
    } else {
        Ok(result)
    }
}

async fn call_python_callable2(
    callable: Py<PyAny>,
    arg1: Py<PyAny>,
    arg2: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let (result, awaitable) = Python::attach(|py| -> PyResult<(Py<PyAny>, Option<Py<PyAny>>)> {
        let result = callable.bind(py).call1((arg1.bind(py), arg2.bind(py)))?;
        let awaitable = maybe_awaitable(py, result.clone())?;
        Ok((result.unbind(), awaitable))
    })?;
    if let Some(awaitable) = awaitable {
        await_python(awaitable).await
    } else {
        Ok(result)
    }
}

async fn call_asgi_response(
    response: Py<PyAny>,
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(response
            .bind(py)
            .call1((scope.bind(py), receive.bind(py), send.bind(py)))?
            .unbind())
    })?;
    let _ = await_python(awaitable).await?;
    Ok(())
}

fn find_handler(
    py: Python<'_>,
    endpoint: &Bound<'_, PyAny>,
    name: &str,
) -> PyResult<Option<Py<PyAny>>> {
    match endpoint.getattr(name) {
        Ok(handler) if !handler.is_none() => Ok(Some(handler.unbind())),
        Ok(_) => Ok(None),
        Err(err) if err.is_instance_of::<PyAttributeError>(py) => Ok(None),
        Err(err) => Err(err),
    }
}

fn allowed_http_methods(py: Python<'_>, endpoint: &Bound<'_, PyAny>) -> PyResult<Vec<String>> {
    let mut allowed = Vec::new();
    for method in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
        if find_handler(py, endpoint, &method.to_ascii_lowercase())?.is_some() {
            allowed.push(method.to_owned());
        }
    }
    Ok(allowed)
}

fn http_handler_name(
    py: Python<'_>,
    endpoint: &Bound<'_, PyAny>,
    method: &str,
) -> PyResult<String> {
    if method == "HEAD" && find_handler(py, endpoint, "head")?.is_none() {
        return Ok(String::from("get"));
    }
    Ok(method.to_ascii_lowercase())
}

fn method_not_allowed_result(
    py: Python<'_>,
    scope: &Py<PyAny>,
    allow: &[String],
) -> PyResult<Py<PyAny>> {
    let headers = PyDict::new(py);
    headers.set_item("Allow", allow.join(", "))?;

    if scope_has_app(py, scope)? {
        let exc = py
            .get_type::<HTTPException>()
            .call1((405, py.None(), headers))?;
        return Err(PyErr::from_value(exc));
    }

    let kwargs = PyDict::new(py);
    kwargs.set_item("status_code", 405)?;
    kwargs.set_item("headers", &headers)?;
    Ok(py
        .get_type::<PlainTextResponse>()
        .call(("Method Not Allowed",), Some(&kwargs))?
        .unbind())
}

async fn send_websocket_message(send: &Py<PyAny>, message: Py<PyAny>) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(send.bind(py).call1((message.bind(py),))?.unbind())
    })?;
    let _ = await_python(awaitable).await?;
    Ok(())
}

fn websocket_accept_message(
    py: Python<'_>,
    subprotocol: Option<&str>,
    headers: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let message = PyDict::new(py);
    message.set_item("type", "websocket.accept")?;
    if let Some(subprotocol) = subprotocol {
        message.set_item("subprotocol", subprotocol)?;
    }
    if let Some(headers) = headers {
        message.set_item("headers", headers)?;
    }
    Ok(message.into_any().unbind())
}

fn websocket_close_message(py: Python<'_>, code: u16, reason: Option<&str>) -> PyResult<Py<PyAny>> {
    let message = PyDict::new(py);
    message.set_item("type", "websocket.close")?;
    message.set_item("code", code)?;
    if let Some(reason) = reason {
        message.set_item("reason", reason)?;
    }
    Ok(message.into_any().unbind())
}

#[pyclass]
struct EndpointWebSocket {
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
}

impl EndpointWebSocket {
    fn new_internal(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Self> {
        if scope_type(py, &scope)? != "websocket" {
            return Err(PyRuntimeError::new_err(
                "WebSocketEndpoint scope must be of type 'websocket'",
            ));
        }
        Ok(Self {
            scope,
            receive,
            send,
        })
    }

    async fn receive_message_internal(&self) -> PyResult<Py<PyAny>> {
        let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(self.receive.bind(py).call0()?.unbind())
        })?;
        await_python(awaitable).await
    }
}

#[pymethods]
impl EndpointWebSocket {
    #[new]
    fn new(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Self> {
        Self::new_internal(py, scope, receive, send)
    }

    #[getter]
    fn scope(&self, py: Python<'_>) -> Py<PyAny> {
        self.scope.clone_ref(py)
    }

    #[getter]
    fn receive(&self, py: Python<'_>) -> Py<PyAny> {
        self.receive.clone_ref(py)
    }

    #[getter]
    fn send(&self, py: Python<'_>) -> Py<PyAny> {
        self.send.clone_ref(py)
    }

    #[pyo3(signature = (subprotocol=None, headers=None))]
    fn accept<'py>(
        &self,
        py: Python<'py>,
        subprotocol: Option<String>,
        headers: Option<Py<PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let send = self.send.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let message = Python::attach(|py| {
                let bound_headers = headers
                    .as_ref()
                    .map(|value| value.bind(py).clone().into_any());
                websocket_accept_message(py, subprotocol.as_deref(), bound_headers.as_ref())
            })?;
            send_websocket_message(&send, message).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn receive_message<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let scope = self.scope.clone_ref(py);
        let receive = self.receive.clone_ref(py);
        let send = self.send.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let websocket =
                Python::attach(|py| EndpointWebSocket::new_internal(py, scope, receive, send))?;
            websocket.receive_message_internal().await
        })
    }

    #[pyo3(signature = (code=WS_NORMAL_CLOSURE, reason=None))]
    fn close<'py>(
        &self,
        py: Python<'py>,
        code: u16,
        reason: Option<String>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let send = self.send.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let message =
                Python::attach(|py| websocket_close_message(py, code, reason.as_deref()))?;
            send_websocket_message(&send, message).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

#[derive(Debug)]
enum DecodeError {
    Unsupported(&'static str),
    MalformedJson,
}

fn decode_websocket_message(
    py: Python<'_>,
    endpoint: &Py<PyAny>,
    message: &Py<PyAny>,
) -> Result<Py<PyAny>, DecodeError> {
    let encoding = match endpoint.getattr(py, "encoding") {
        Ok(value) if !value.is_none(py) => value.extract::<String>(py).ok(),
        Ok(_) | Err(_) => None,
    };
    let message = message
        .bind(py)
        .cast::<PyDict>()
        .map_err(|_| DecodeError::MalformedJson)?;
    let text = message
        .get_item("text")
        .map_err(|_| DecodeError::MalformedJson)?
        .filter(|value| !value.is_none())
        .and_then(|value| value.extract::<String>().ok());
    let bytes = message
        .get_item("bytes")
        .map_err(|_| DecodeError::MalformedJson)?
        .filter(|value| !value.is_none())
        .and_then(|value| value.extract::<Vec<u8>>().ok());

    match encoding.as_deref() {
        Some("text") => match text {
            Some(text) => Ok(text
                .into_pyobject(py)
                .expect("string into pyobject")
                .clone()
                .into_any()
                .unbind()),
            None => Err(DecodeError::Unsupported(
                "Expected text websocket messages, but got bytes",
            )),
        },
        Some("bytes") => match bytes {
            Some(bytes) => Ok(PyBytes::new(py, &bytes).into_any().unbind()),
            None => Err(DecodeError::Unsupported(
                "Expected bytes websocket messages, but got text",
            )),
        },
        Some("json") => {
            let payload = if let Some(text) = text {
                text
            } else if let Some(bytes) = bytes {
                String::from_utf8(bytes).map_err(|_| DecodeError::MalformedJson)?
            } else {
                return Err(DecodeError::MalformedJson);
            };
            py.import("json")
                .and_then(|json| json.call_method1("loads", (payload,)))
                .map(Bound::unbind)
                .map_err(|_| DecodeError::MalformedJson)
        }
        Some(_) => Err(DecodeError::MalformedJson),
        None => {
            if let Some(text) = text {
                Ok(text
                    .into_pyobject(py)
                    .expect("string into pyobject")
                    .clone()
                    .into_any()
                    .unbind())
            } else if let Some(bytes) = bytes {
                Ok(PyBytes::new(py, &bytes).into_any().unbind())
            } else {
                Ok(py_none(py))
            }
        }
    }
}

#[pyclass(subclass)]
pub struct HTTPEndpoint {
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
}

#[pymethods]
impl HTTPEndpoint {
    #[new]
    fn new(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Self> {
        if scope_type(py, &scope)? != "http" {
            return Err(PyRuntimeError::new_err(
                "HTTPEndpoint scope must be of type 'http'",
            ));
        }
        Ok(Self {
            scope,
            receive,
            send,
        })
    }

    fn __await__<'py>(slf: Bound<'py, Self>, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let endpoint = slf.borrow();
        let awaitable = slf.call_method1(
            "__call__",
            (
                endpoint.scope.clone_ref(py),
                endpoint.receive.clone_ref(py),
                endpoint.send.clone_ref(py),
            ),
        )?;
        awaitable.call_method0("__await__")
    }

    fn __call__<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let endpoint = slf.as_any().clone().unbind();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let request = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(py
                    .get_type::<Request>()
                    .call1((scope.bind(py), receive.bind(py), send.bind(py)))?
                    .unbind())
            })?;
            let method = Python::attach(|py| scope_method(py, &scope))?;
            let handler_name =
                Python::attach(|py| http_handler_name(py, endpoint.bind(py), &method))?;
            let handler = Python::attach(|py| find_handler(py, endpoint.bind(py), &handler_name))?;
            let response = if let Some(handler) = handler {
                let request_for_call = Python::attach(|py| request.clone_ref(py));
                call_python_callable1(handler, request_for_call).await?
            } else {
                let allow = Python::attach(|py| allowed_http_methods(py, endpoint.bind(py)))?;
                Python::attach(|py| method_not_allowed_result(py, &scope, &allow))?
            };
            call_asgi_response(response, scope, receive, send).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn method_not_allowed<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let scope = request.bind(py).getattr("scope")?.unbind();
        let allow = allowed_http_methods(py, slf.as_any())?;
        Ok(method_not_allowed_result(py, &scope, &allow)?.into_bound(py))
    }
}

#[pyclass(subclass)]
pub struct WebSocketEndpoint {
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
}

#[pymethods]
impl WebSocketEndpoint {
    #[new]
    fn new(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Self> {
        if scope_type(py, &scope)? != "websocket" {
            return Err(PyRuntimeError::new_err(
                "WebSocketEndpoint scope must be of type 'websocket'",
            ));
        }
        Ok(Self {
            scope,
            receive,
            send,
        })
    }

    fn __await__<'py>(slf: Bound<'py, Self>, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let endpoint = slf.borrow();
        let awaitable = slf.call_method1(
            "__call__",
            (
                endpoint.scope.clone_ref(py),
                endpoint.receive.clone_ref(py),
                endpoint.send.clone_ref(py),
            ),
        )?;
        awaitable.call_method0("__await__")
    }

    fn __call__<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let endpoint = slf.as_any().clone().unbind();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let websocket = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(Py::new(
                    py,
                    EndpointWebSocket::new_internal(
                        py,
                        scope.clone_ref(py),
                        receive.clone_ref(py),
                        send.clone_ref(py),
                    )?,
                )?
                .into_any())
            })?;
            let on_connect = Python::attach(|py| endpoint.getattr(py, "on_connect"))?;
            let on_receive = Python::attach(|py| endpoint.getattr(py, "on_receive"))?;
            let on_disconnect = Python::attach(|py| endpoint.getattr(py, "on_disconnect"))?;

            let websocket_for_connect = Python::attach(|py| websocket.clone_ref(py));
            let _ = call_python_callable1(on_connect, websocket_for_connect).await?;

            let mut close_code = WS_NORMAL_CLOSURE;
            let dispatch_result = async {
                loop {
                    let message = {
                        let receive_fn = Python::attach(|py| -> PyResult<Py<PyAny>> {
                            Ok(websocket.bind(py).call_method0("receive_message")?.unbind())
                        })?;
                        await_python(receive_fn).await?
                    };
                    let message_type = Python::attach(|py| {
                        message
                            .bind(py)
                            .cast::<PyDict>()?
                            .get_item("type")?
                            .ok_or_else(|| PyKeyError::new_err("type"))?
                            .extract::<String>()
                    })?;
                    match message_type.as_str() {
                        "websocket.receive" => match Python::attach(|py| {
                            decode_websocket_message(py, &endpoint, &message)
                        }) {
                            Ok(data) => {
                                let websocket_for_receive =
                                    Python::attach(|py| websocket.clone_ref(py));
                                let on_receive_for_call =
                                    Python::attach(|py| on_receive.clone_ref(py));
                                let _ = call_python_callable2(
                                    on_receive_for_call,
                                    websocket_for_receive,
                                    data,
                                )
                                .await?;
                            }
                            Err(DecodeError::Unsupported(message)) => {
                                let close_awaitable =
                                    Python::attach(|py| -> PyResult<Py<PyAny>> {
                                        Ok(websocket
                                            .bind(py)
                                            .call_method1("close", (WS_UNSUPPORTED_DATA,))?
                                            .unbind())
                                    })?;
                                let _ = await_python(close_awaitable).await?;
                                return Err(PyRuntimeError::new_err(message));
                            }
                            Err(DecodeError::MalformedJson) => {
                                let close_awaitable =
                                    Python::attach(|py| -> PyResult<Py<PyAny>> {
                                        Ok(websocket
                                            .bind(py)
                                            .call_method1("close", (WS_UNSUPPORTED_DATA,))?
                                            .unbind())
                                    })?;
                                let _ = await_python(close_awaitable).await?;
                                return Err(PyRuntimeError::new_err(
                                    "Malformed JSON data received.",
                                ));
                            }
                        },
                        "websocket.disconnect" => {
                            close_code = Python::attach(|py| {
                                Ok::<u16, PyErr>(
                                    message
                                        .bind(py)
                                        .cast::<PyDict>()?
                                        .get_item("code")?
                                        .map(|value| value.extract::<u16>())
                                        .transpose()?
                                        .unwrap_or(WS_NORMAL_CLOSURE),
                                )
                            })?;
                            break;
                        }
                        _ => {}
                    }
                }
                Ok::<(), PyErr>(())
            }
            .await;

            let disconnect_code = if dispatch_result.is_err() {
                WS_INTERNAL_ERROR
            } else {
                close_code
            };
            let websocket_for_disconnect = Python::attach(|py| websocket.clone_ref(py));
            let disconnect_code_obj = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(disconnect_code
                    .into_pyobject(py)?
                    .clone()
                    .into_any()
                    .unbind())
            })?;
            let _ =
                call_python_callable2(on_disconnect, websocket_for_disconnect, disconnect_code_obj)
                    .await?;
            dispatch_result?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn on_connect<'py>(
        &self,
        py: Python<'py>,
        websocket: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let awaitable = websocket.bind(py).call_method0("accept")?.unbind();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let _ = await_python(awaitable).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn on_receive<'py>(
        &self,
        py: Python<'py>,
        _websocket: Py<PyAny>,
        _data: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn on_disconnect<'py>(
        &self,
        py: Python<'py>,
        _websocket: Py<PyAny>,
        _close_code: u16,
    ) -> PyResult<Bound<'py, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<HTTPEndpoint>()?;
    m.add_class::<WebSocketEndpoint>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use std::ffi::CString;

    use super::super::{request, response};
    use super::*;

    fn module_from_code<'py>(
        py: Python<'py>,
        name: &str,
        code: &str,
    ) -> PyResult<Bound<'py, PyModule>> {
        let code = CString::new(code).expect("test code must not contain NUL bytes");
        let filename =
            CString::new(format!("{name}.py")).expect("filename must not contain NUL bytes");
        let name = CString::new(name).expect("module name must not contain NUL bytes");
        PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
    }

    fn register_test_types(py: Python<'_>, module: &Bound<'_, PyModule>) -> PyResult<()> {
        request::register(module)?;
        response::register(module)?;
        register(module)?;
        crate::exceptions::register(module)?;
        module
            .dict()
            .set_item("__builtins__", py.import("builtins")?)?;
        Ok(())
    }

    fn http_scope(py: Python<'_>, method: &str) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http")?;
        scope.set_item("method", method)?;
        scope.set_item("path", "/")?;
        scope.set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())?;
        Ok(scope.into_any().unbind())
    }

    fn websocket_scope(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", "websocket")?;
        scope.set_item("path", "/ws")?;
        scope.set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())?;
        Ok(scope.into_any().unbind())
    }

    async fn await_py(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
        crate::server::await_python_awaitable(awaitable).await
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_endpoint_dispatches_to_matching_method() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "http_get_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "class HelloEndpoint(HTTPEndpoint):\n    async def get(self, request):\n        return PlainTextResponse('hello')\nmessages = []\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    messages.append(dict(message))\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(module
                .bind(py)
                .getattr("HelloEndpoint")?
                .call1((
                    http_scope(py, "GET")?.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let _ = await_py(instance).await?;
        Python::attach(|py| -> PyResult<()> {
            let messages = module.bind(py).getattr("messages")?;
            assert_eq!(
                messages.get_item(0)?.get_item("status")?.extract::<u16>()?,
                200
            );
            assert_eq!(
                messages
                    .get_item(1)?
                    .get_item("body")?
                    .extract::<Vec<u8>>()?,
                b"hello"
            );
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_endpoint_maps_head_to_get_when_head_missing() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "http_head_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "class HelloEndpoint(HTTPEndpoint):\n    async def get(self, request):\n        return PlainTextResponse('head-body')\nmessages = []\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    messages.append(dict(message))\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(module
                .bind(py)
                .getattr("HelloEndpoint")?
                .call1((
                    http_scope(py, "HEAD")?.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let _ = await_py(instance).await?;
        Python::attach(|py| -> PyResult<()> {
            let messages = module.bind(py).getattr("messages")?;
            assert_eq!(
                messages.get_item(0)?.get_item("status")?.extract::<u16>()?,
                200
            );
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_endpoint_returns_405_when_method_missing() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "http_405_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "class HelloEndpoint(HTTPEndpoint):\n    async def get(self, request):\n        return PlainTextResponse('hello')\nmessages = []\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    messages.append(dict(message))\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(module
                .bind(py)
                .getattr("HelloEndpoint")?
                .call1((
                    http_scope(py, "POST")?.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let _ = await_py(instance).await?;
        Python::attach(|py| -> PyResult<()> {
            let messages = module.bind(py).getattr("messages")?;
            assert_eq!(
                messages.get_item(0)?.get_item("status")?.extract::<u16>()?,
                405
            );
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn http_endpoint_raises_http_exception_when_app_present() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "http_exc_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "class HelloEndpoint(HTTPEndpoint):\n    async def get(self, request):\n        return PlainTextResponse('hello')\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    pass\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            let scope = http_scope(py, "POST")?;
            scope
                .bind(py)
                .cast::<PyDict>()?
                .set_item("app", py.None())?;
            Ok(module
                .bind(py)
                .getattr("HelloEndpoint")?
                .call1((
                    scope.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let err = await_py(instance)
            .await
            .expect_err("expected HTTPException");
        Python::attach(|py| {
            assert!(err.is_instance_of::<HTTPException>(py));
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn websocket_endpoint_runs_lifecycle_hooks() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "websocket_lifecycle_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "events = []\nclass ChatEndpoint(WebSocketEndpoint):\n    async def on_connect(self, websocket):\n        await websocket.accept()\n        events.append('connect')\n    async def on_receive(self, websocket, data):\n        events.append(data)\n    async def on_disconnect(self, websocket, code):\n        events.append(code)\nmessages = []\nincoming = [\n    {'type': 'websocket.receive', 'text': 'hello'},\n    {'type': 'websocket.disconnect', 'code': 1001},\n]\nasync def receive():\n    return incoming.pop(0)\nasync def send(message):\n    messages.append(dict(message))\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(module
                .bind(py)
                .getattr("ChatEndpoint")?
                .call1((
                    websocket_scope(py)?.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let _ = await_py(instance).await?;
        Python::attach(|py| -> PyResult<()> {
            let events = module.bind(py).getattr("events")?;
            assert_eq!(events.get_item(0)?.extract::<String>()?, "connect");
            assert_eq!(events.get_item(1)?.extract::<String>()?, "hello");
            assert_eq!(events.get_item(2)?.extract::<u16>()?, 1001);
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn websocket_endpoint_default_connect_accepts() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "websocket_accept_test", "")?;
            register_test_types(py, &module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "messages = []\nincoming = [{'type': 'websocket.disconnect', 'code': 1000}]\nasync def receive():\n    return incoming.pop(0)\nasync def send(message):\n    messages.append(dict(message))\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let instance = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(module
                .bind(py)
                .getattr("WebSocketEndpoint")?
                .call1((
                    websocket_scope(py)?.bind(py),
                    module.bind(py).getattr("receive")?,
                    module.bind(py).getattr("send")?,
                ))?
                .unbind())
        })?;
        let _ = await_py(instance).await?;
        Python::attach(|py| -> PyResult<()> {
            let messages = module.bind(py).getattr("messages")?;
            assert_eq!(
                messages
                    .get_item(0)?
                    .get_item("type")?
                    .extract::<String>()?,
                "websocket.accept"
            );
            Ok(())
        })
    }
}
