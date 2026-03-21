pub mod config;
pub mod lifespan;
pub mod serve;
pub mod tls;
pub mod ws;

use pyo3::exceptions::PyKeyError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyNone, PyTuple};

pub(crate) type HeaderPair = (Vec<u8>, Vec<u8>);

const ASYNC_QUEUE_ENDPOINTS_SOURCE: &str = r"
import asyncio
receive_queue = asyncio.Queue()
send_queue = asyncio.Queue()

async def receive():
    return await receive_queue.get()

async def send(message):
    copied = dict(message)
    if 'headers' in copied:
        copied['headers'] = list(copied['headers'])
    await send_queue.put(copied)
";

pub(crate) fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

pub(crate) async fn await_python_awaitable(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future =
        Python::attach(|py| pyo3_async_runtimes::tokio::into_future(awaitable.bind(py).clone()))?;
    future.await
}

pub(crate) async fn call_asgi_app(
    app: &Py<PyAny>,
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
) -> PyResult<()> {
    let app = Python::attach(|py| app.clone_ref(py));
    let future = Python::attach(|py| {
        let awaitable = app
            .bind(py)
            .call1((scope.bind(py), receive.bind(py), send.bind(py)))?;
        pyo3_async_runtimes::tokio::into_future(awaitable)
    })?;
    future.await.map(|_| ())
}

pub(crate) fn make_async_queue_endpoints(
    py: Python<'_>,
) -> PyResult<(Py<PyAny>, Py<PyAny>, Py<PyAny>, Py<PyAny>)> {
    let locals = PyDict::new(py);
    py.import("builtins")?
        .call_method1("exec", (ASYNC_QUEUE_ENDPOINTS_SOURCE, &locals))?;

    let receive_queue = locals
        .get_item("receive_queue")?
        .ok_or_else(|| PyKeyError::new_err("receive_queue"))?;
    let send_queue = locals
        .get_item("send_queue")?
        .ok_or_else(|| PyKeyError::new_err("send_queue"))?;
    let receive = locals
        .get_item("receive")?
        .ok_or_else(|| PyKeyError::new_err("receive"))?;
    let send = locals
        .get_item("send")?
        .ok_or_else(|| PyKeyError::new_err("send"))?;

    Ok((
        receive_queue.unbind(),
        send_queue.unbind(),
        receive.unbind(),
        send.unbind(),
    ))
}

pub(crate) fn queue_put_nowait(queue: &Py<PyAny>, value: Py<PyAny>) -> PyResult<()> {
    Python::attach(|py| {
        queue
            .bind(py)
            .call_method1("put_nowait", (value.bind(py),))
            .map(|_| ())
    })
}

pub(crate) async fn queue_get(queue: &Py<PyAny>) -> PyResult<Py<PyAny>> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(queue.bind(py).call_method0("get")?.unbind())
    })?;
    await_python_awaitable(awaitable).await
}

#[allow(dead_code)]
pub(crate) fn header_pairs_to_pylist<'py>(
    py: Python<'py>,
    headers: &[HeaderPair],
) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for (name, value) in headers {
        let tuple = PyTuple::new(
            py,
            [
                PyBytes::new(py, name).into_any(),
                PyBytes::new(py, value).into_any(),
            ],
        )?;
        list.append(tuple)?;
    }
    Ok(list)
}

pub(crate) fn message_type(py: Python<'_>, message: &Py<PyAny>) -> PyResult<String> {
    message
        .bind(py)
        .cast::<PyDict>()?
        .get_item("type")?
        .ok_or_else(|| PyKeyError::new_err("type"))?
        .extract()
}

pub(crate) fn message_status(py: Python<'_>, message: &Py<PyAny>) -> PyResult<u16> {
    message
        .bind(py)
        .cast::<PyDict>()?
        .get_item("status")?
        .ok_or_else(|| PyKeyError::new_err("status"))?
        .extract()
}

pub(crate) fn message_headers(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Vec<HeaderPair>> {
    match message.bind(py).cast::<PyDict>()?.get_item("headers")? {
        Some(headers) => headers.extract(),
        None => Ok(Vec::new()),
    }
}

pub(crate) fn message_body(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Vec<u8>> {
    match message.bind(py).cast::<PyDict>()?.get_item("body")? {
        Some(body) => body.extract(),
        None => Ok(Vec::new()),
    }
}

pub(crate) fn message_more_body(py: Python<'_>, message: &Py<PyAny>) -> PyResult<bool> {
    match message.bind(py).cast::<PyDict>()?.get_item("more_body")? {
        Some(value) => value.extract(),
        None => Ok(false),
    }
}

pub(crate) fn message_text(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Option<String>> {
    match message.bind(py).cast::<PyDict>()?.get_item("text")? {
        Some(text) if !text.is_none() => text.extract().map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn message_bytes(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Option<Vec<u8>>> {
    match message.bind(py).cast::<PyDict>()?.get_item("bytes")? {
        Some(bytes) if !bytes.is_none() => bytes.extract().map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn message_subprotocol(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Option<String>> {
    match message.bind(py).cast::<PyDict>()?.get_item("subprotocol")? {
        Some(subprotocol) if !subprotocol.is_none() => subprotocol.extract().map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn websocket_close_code(py: Python<'_>, message: &Py<PyAny>) -> PyResult<u16> {
    match message.bind(py).cast::<PyDict>()?.get_item("code")? {
        Some(code) => code.extract(),
        None => Ok(1000),
    }
}

pub(crate) fn message_reason(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Option<String>> {
    match message.bind(py).cast::<PyDict>()?.get_item("reason")? {
        Some(reason) if !reason.is_none() => reason.extract().map(Some),
        _ => Ok(None),
    }
}

#[allow(dead_code)]
pub(crate) fn py_message(
    py: Python<'_>,
    type_: &str,
    headers: Option<&[HeaderPair]>,
    body: Option<&[u8]>,
    more_body: Option<bool>,
) -> PyResult<Py<PyAny>> {
    let dict = PyDict::new(py);
    dict.set_item("type", type_)?;
    if let Some(headers) = headers {
        dict.set_item("headers", header_pairs_to_pylist(py, headers)?)?;
    }
    if let Some(body) = body {
        dict.set_item("body", PyBytes::new(py, body))?;
    }
    if let Some(more_body) = more_body {
        dict.set_item("more_body", more_body)?;
    }
    Ok(dict.into_any().unbind())
}

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "server")?;
    m.add_class::<config::ServerConfig>()?;
    m.add_class::<serve::Server>()?;
    m.add_class::<lifespan::Lifespan>()?;
    m.add_function(wrap_pyfunction!(serve::run, &m)?)?;
    parent.add_submodule(&m)?;
    Ok(())
}
