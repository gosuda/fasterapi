use std::time::Duration;

use pyo3::exceptions::{PyAttributeError, PyRuntimeError, PyStopAsyncIteration};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyIterator, PyList, PyNone};

const MAX_SSE_EVENT_SIZE: usize = 1_048_576; // 1 MB

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn extract_headers(py: Python<'_>, headers: Option<Py<PyAny>>) -> PyResult<Vec<(String, String)>> {
    let Some(headers) = headers else {
        return Ok(Vec::new());
    };
    let headers = headers.bind(py);
    if let Ok(dict) = headers.cast_exact::<PyDict>() {
        dict.iter()
            .map(|(key, value)| Ok((key.extract::<String>()?, value.extract::<String>()?)))
            .collect()
    } else {
        let iterator = PyIterator::from_object(headers)?;
        iterator
            .map(|item| {
                let item = item?;
                let mut pair = PyIterator::from_object(&item)?;
                let key = pair
                    .next()
                    .ok_or_else(|| PyRuntimeError::new_err("header pair must contain two items"))??;
                let value = pair
                    .next()
                    .ok_or_else(|| PyRuntimeError::new_err("header pair must contain two items"))??;
                Ok((key.extract::<String>()?, value.extract::<String>()?))
            })
            .collect()
    }
}

fn ensure_sse_headers(mut headers: Vec<(String, String)>, media_type: &str) -> Vec<(String, String)> {
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        headers.push((String::from("content-type"), media_type.to_owned()));
    }

    if let Some((_, value)) = headers
        .iter_mut()
        .find(|(name, _)| name.eq_ignore_ascii_case("cache-control"))
    {
        let mut parts: Vec<String> = value
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if !parts.iter().any(|part| part.eq_ignore_ascii_case("no-cache")) {
            parts.push(String::from("no-cache"));
        }
        if !parts
            .iter()
            .any(|part| part.eq_ignore_ascii_case("no-transform"))
        {
            parts.push(String::from("no-transform"));
        }
        *value = parts.join(", ");
    } else {
        headers.push((
            String::from("cache-control"),
            String::from("no-cache, no-transform"),
        ));
    }

    headers
}

fn py_header_list(py: Python<'_>, headers: &[(String, String)]) -> PyResult<Py<PyAny>> {
    let outer = PyList::empty(py);
    for (name, value) in headers {
        let row = PyList::empty(py);
        row.append(PyBytes::new(py, name.as_bytes()))?;
        row.append(PyBytes::new(py, value.as_bytes()))?;
        outer.append(row)?;
    }
    Ok(outer.into_any().unbind())
}

fn build_send_message<F>(py: Python<'_>, builder: F) -> PyResult<Py<PyAny>>
where
    F: FnOnce(&Bound<'_, PyDict>) -> PyResult<()>,
{
    let message = PyDict::new(py);
    builder(&message)?;
    Ok(message.into_any().unbind())
}

async fn await_python_awaitable(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future =
        Python::attach(|py| pyo3_async_runtimes::tokio::into_future(awaitable.bind(py).clone()))?;
    future.await
}

async fn send_python_message(send: &Py<PyAny>, message: Py<PyAny>) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(send.bind(py).call1((message.bind(py),))?.unbind())
    })?;
    await_python_awaitable(awaitable).await?;
    Ok(())
}

async fn send_sse_body(send: &Py<PyAny>, chunk: &[u8], more_body: bool) -> PyResult<()> {
    let body_message = Python::attach(|py| {
        build_send_message(py, |message| {
            message.set_item("type", "http.response.body")?;
            message.set_item("body", PyBytes::new(py, chunk))?;
            message.set_item("more_body", more_body)?;
            Ok(())
        })
    })?;
    send_python_message(send, body_message).await
}

async fn run_background(background: Option<Py<PyAny>>) -> PyResult<()> {
    let Some(background) = background else {
        return Ok(());
    };
    let (result, is_awaitable) = Python::attach(|py| -> PyResult<(Py<PyAny>, bool)> {
        let result = background.bind(py).call0()?;
        let inspect = py.import("inspect")?;
        let is_awaitable = inspect
            .call_method1("isawaitable", (&result,))?
            .extract::<bool>()?;
        Ok((result.unbind(), is_awaitable))
    })?;
    if is_awaitable {
        await_python_awaitable(result).await?;
    }
    Ok(())
}

fn validate_id(id: Option<&str>) -> PyResult<()> {
    if let Some(id) = id && id.contains('\0') {
        return Err(PyRuntimeError::new_err(
            "SSE 'id' must not contain null characters",
        ));
    }
    Ok(())
}

fn sse_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

fn encode_sse_event(
    data: Option<&str>,
    event: Option<&str>,
    id: Option<&str>,
    retry: Option<u64>,
    comment: Option<&str>,
    sep: &str,
) -> PyResult<String> {
    validate_id(id)?;

    let mut lines = Vec::new();
    if let Some(comment) = comment {
        for line in sse_lines(comment) {
            lines.push(format!(": {line}"));
        }
    }
    if let Some(event) = event {
        lines.push(format!("event: {event}"));
    }
    if let Some(id) = id {
        lines.push(format!("id: {id}"));
    }
    if let Some(retry) = retry {
        lines.push(format!("retry: {retry}"));
    }
    if let Some(data) = data {
        for line in sse_lines(data) {
            lines.push(format!("data: {line}"));
        }
    }
    lines.push(String::new());
    lines.push(String::new());
    let encoded = lines.join(sep);
    if encoded.len() > MAX_SSE_EVENT_SIZE {
        return Err(PyRuntimeError::new_err(format!(
            "SSE event exceeds maximum size of {MAX_SSE_EVENT_SIZE} bytes."
        )));
    }
    Ok(encoded)
}

fn json_dumps_string(py: Python<'_>, value: &Bound<'_, PyAny>) -> PyResult<String> {
    let kwargs = PyDict::new(py);
    kwargs.set_item("ensure_ascii", false)?;
    kwargs.set_item("allow_nan", false)?;
    kwargs.set_item("separators", (",", ":"))?;
    py.import("json")?
        .call_method("dumps", (value,), Some(&kwargs))?
        .extract()
}

fn dict_string_value(dict: &Bound<'_, PyDict>, key: &str) -> PyResult<Option<String>> {
    match dict.get_item(key)? {
        Some(value) if !value.is_none() => Ok(Some(value.extract::<String>()?)),
        _ => Ok(None),
    }
}

fn dict_retry_value(dict: &Bound<'_, PyDict>) -> PyResult<Option<u64>> {
    match dict.get_item("retry")? {
        Some(value) if !value.is_none() => Ok(Some(value.extract::<u64>()?)),
        _ => Ok(None),
    }
}

fn dict_data_value(py: Python<'_>, dict: &Bound<'_, PyDict>) -> PyResult<Option<String>> {
    match dict.get_item("data")? {
        Some(value) if !value.is_none() => {
            if let Ok(text) = value.extract::<String>() {
                Ok(Some(text))
            } else {
                Ok(Some(json_dumps_string(py, &value)?))
            }
        }
        _ => Ok(None),
    }
}

fn encode_content_item(item: &Bound<'_, PyAny>, default_sep: &str) -> PyResult<Vec<u8>> {
    if let Ok(event) = item.extract::<PyRef<'_, ServerSentEvent>>() {
        return Ok(event.encode()?.into_bytes());
    }

    if let Ok(text) = item.extract::<String>() {
        return Ok(encode_sse_event(Some(&text), None, None, None, None, default_sep)?.into_bytes());
    }

    if let Ok(bytes) = item.extract::<Vec<u8>>() {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        return Ok(encode_sse_event(Some(&text), None, None, None, None, default_sep)?.into_bytes());
    }

    if let Ok(dict) = item.cast::<PyDict>() {
        let sep = dict_string_value(dict, "sep")?.unwrap_or_else(|| default_sep.to_owned());
        let data = dict_data_value(item.py(), dict)?;
        let event = dict_string_value(dict, "event")?;
        let id = dict_string_value(dict, "id")?;
        let retry = dict_retry_value(dict)?;
        let comment = dict_string_value(dict, "comment")?;
        return Ok(encode_sse_event(
            data.as_deref(),
            event.as_deref(),
            id.as_deref(),
            retry,
            comment.as_deref(),
            &sep,
        )?
        .into_bytes());
    }

    let data = json_dumps_string(item.py(), item)?;
    Ok(encode_sse_event(Some(&data), None, None, None, None, default_sep)?.into_bytes())
}

async fn await_with_ping(
    awaitable: Py<PyAny>,
    send: &Py<PyAny>,
    ping_interval: Option<Duration>,
    sep: &str,
) -> PyResult<Py<PyAny>> {
    if let Some(interval) = ping_interval {
        let future = await_python_awaitable(awaitable);
        tokio::pin!(future);

        loop {
            tokio::select! {
                result = &mut future => return result,
                _ = tokio::time::sleep(interval) => {
                    let ping = encode_sse_event(None, None, None, None, Some("ping"), sep)?;
                    send_sse_body(send, ping.as_bytes(), true).await?;
                }
            }
        }
    }

    await_python_awaitable(awaitable).await
}

#[pyclass]
pub struct ServerSentEvent {
    #[pyo3(get)]
    pub data: Option<String>,
    #[pyo3(get)]
    pub event: Option<String>,
    #[pyo3(get)]
    pub id: Option<String>,
    #[pyo3(get)]
    pub retry: Option<u64>,
    #[pyo3(get)]
    pub comment: Option<String>,
    #[pyo3(get)]
    pub sep: String,
}

#[pymethods]
impl ServerSentEvent {
    #[new]
    #[pyo3(signature = (data=None, event=None, id=None, retry=None, comment=None, sep="\r\n"))]
    fn new(
        data: Option<String>,
        event: Option<String>,
        id: Option<String>,
        retry: Option<u64>,
        comment: Option<String>,
        sep: &str,
    ) -> PyResult<Self> {
        validate_id(id.as_deref())?;
        Ok(Self {
            data,
            event,
            id,
            retry,
            comment,
            sep: sep.to_owned(),
        })
    }

    fn encode(&self) -> PyResult<String> {
        encode_sse_event(
            self.data.as_deref(),
            self.event.as_deref(),
            self.id.as_deref(),
            self.retry,
            self.comment.as_deref(),
            &self.sep,
        )
    }
}

#[pyclass]
pub struct EventSourceResponse {
    content: Py<PyAny>,
    status_code: u16,
    headers: Vec<(String, String)>,
    media_type: String,
    ping_interval: Option<f64>,
    sep: String,
    background: Option<Py<PyAny>>,
}

#[pymethods]
impl EventSourceResponse {
    #[new]
    #[pyo3(signature = (content, status_code=200, headers=None, media_type="text/event-stream", background=None, ping=0.0, sep="\r\n"))]
    fn new(
        py: Python<'_>,
        content: Py<PyAny>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: &str,
        background: Option<Py<PyAny>>,
        ping: f64,
        sep: &str,
    ) -> PyResult<Self> {
        Ok(Self {
            content,
            status_code,
            headers: ensure_sse_headers(extract_headers(py, headers)?, media_type),
            media_type: media_type.to_owned(),
            ping_interval: (ping > 0.0).then_some(ping),
            sep: sep.to_owned(),
            background,
        })
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        _scope: Py<PyAny>,
        _receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let status_code = self.status_code;
        let headers = self.headers.clone();
        let content = self.content.clone_ref(py);
        let ping_interval = self.ping_interval.map(Duration::from_secs_f64);
        let sep = self.sep.clone();
        let background = self.background.as_ref().map(|background| background.clone_ref(py));

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let start_message = Python::attach(|py| {
                let header_list = py_header_list(py, &headers)?;
                build_send_message(py, |message| {
                    message.set_item("type", "http.response.start")?;
                    message.set_item("status", status_code)?;
                    message.set_item("headers", header_list.bind(py))?;
                    Ok(())
                })
            })?;
            send_python_message(&send, start_message).await?;

            let async_iter = Python::attach(|py| -> PyResult<Option<Py<PyAny>>> {
                match content.bind(py).call_method0("__aiter__") {
                    Ok(iter) => Ok(Some(iter.unbind())),
                    Err(err) => {
                        if err.is_instance_of::<PyAttributeError>(py) {
                            Ok(None)
                        } else {
                            Err(err)
                        }
                    }
                }
            })?;

            if let Some(async_iter) = async_iter {
                loop {
                    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
                        Ok(async_iter.bind(py).call_method0("__anext__")?.unbind())
                    });
                    let next_item = match awaitable {
                        Ok(awaitable) => await_with_ping(awaitable, &send, ping_interval, &sep).await,
                        Err(err) => Err(err),
                    };

                    match next_item {
                        Ok(item) => {
                            let chunk = Python::attach(|py| encode_content_item(item.bind(py), &sep))?;
                            send_sse_body(&send, &chunk, true).await?;
                        }
                        Err(err) => {
                            let is_stop =
                                Python::attach(|py| err.is_instance_of::<PyStopAsyncIteration>(py));
                            if is_stop {
                                break;
                            }
                            return Err(err);
                        }
                    }
                }
            } else {
                let chunks = Python::attach(|py| -> PyResult<Vec<Vec<u8>>> {
                    let iterator = PyIterator::from_object(content.bind(py))?;
                    iterator
                        .map(|item| item.and_then(|item| encode_content_item(&item, &sep)))
                        .collect()
                })?;
                for chunk in chunks {
                    send_sse_body(&send, &chunk, true).await?;
                }
            }

            send_sse_body(&send, b"", false).await?;
            run_background(background).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    #[getter]
    fn media_type(&self) -> String {
        self.media_type.clone()
    }
}

#[pyfunction]
#[pyo3(signature = (data, event=None, id=None, retry=None, comment=None, sep=None))]
fn format_sse_event(
    data: &str,
    event: Option<&str>,
    id: Option<&str>,
    retry: Option<u64>,
    comment: Option<&str>,
    sep: Option<&str>,
) -> PyResult<String> {
    encode_sse_event(data.into(), event, id, retry, comment, sep.unwrap_or("\r\n"))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ServerSentEvent>()?;
    m.add_class::<EventSourceResponse>()?;
    m.add_function(wrap_pyfunction!(format_sse_event, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awaitable_result(py: Python<'_>, awaitable: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        Ok(py
            .import("asyncio")?
            .call_method1("run", (&awaitable,))?
            .unbind())
    }

    #[test]
    fn server_sent_event_encodes_data_only() {
        let event = ServerSentEvent::new(Some(String::from("hello")), None, None, None, None, "\r\n")
            .unwrap();
        assert_eq!(event.encode().unwrap(), "data: hello\r\n\r\n");
    }

    #[test]
    fn server_sent_event_encodes_all_fields() {
        let event = ServerSentEvent::new(
            Some(String::from("payload")),
            Some(String::from("update")),
            Some(String::from("abc")),
            Some(5000),
            Some(String::from("keepalive")),
            "\n",
        )
        .unwrap();
        assert_eq!(
            event.encode().unwrap(),
            ": keepalive\nevent: update\nid: abc\nretry: 5000\ndata: payload\n\n"
        );
    }

    #[test]
    fn server_sent_event_encodes_multiline_data() {
        let event =
            ServerSentEvent::new(Some(String::from("line1\nline2")), None, None, None, None, "\n")
                .unwrap();
        assert_eq!(event.encode().unwrap(), "data: line1\ndata: line2\n\n");
    }

    #[test]
    fn format_sse_event_uses_default_separator() {
        assert_eq!(
            format_sse_event(
                "hello",
                Some("message"),
                Some("id-1"),
                Some(1000),
                Some("note"),
                None,
            )
            .unwrap(),
            ": note\r\nevent: message\r\nid: id-1\r\nretry: 1000\r\ndata: hello\r\n\r\n"
        );
    }

    #[test]
    fn format_sse_event_respects_custom_separator() {
        assert_eq!(
            format_sse_event("line1\nline2", None, None, None, None, Some("\n")).unwrap(),
            "data: line1\ndata: line2\n\n"
        );
    }

    #[test]
    fn server_sent_event_rejects_null_id() {
        let err = ServerSentEvent::new(
            Some(String::from("payload")),
            None,
            Some(String::from("bad\0id")),
            None,
            None,
            "\n",
        )
        .unwrap_err();
        assert!(err.to_string().contains("must not contain null characters"));
    }

    #[test]
    fn server_sent_event_rejects_oversized_payload() {
        let event =
            ServerSentEvent::new(Some("a".repeat(MAX_SSE_EVENT_SIZE)), None, None, None, None, "\n")
                .unwrap();
        let err = event.encode().unwrap_err();
        assert!(err
            .to_string()
            .contains(&MAX_SSE_EVENT_SIZE.to_string()));
    }

    #[test]
    #[cfg(feature = "testing")]
    fn event_source_response_sets_default_headers() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let content = py.eval(c"['hello']", None, None)?.unbind();
            let response = EventSourceResponse::new(
                py,
                content,
                200,
                None,
                "text/event-stream",
                None,
                0.0,
                "\r\n",
            )?;
            assert!(response
                .headers
                .iter()
                .any(|(name, value)| name == "content-type" && value == "text/event-stream"));
            assert!(response.headers.iter().any(|(name, value)| {
                name == "cache-control"
                    && value.contains("no-cache")
                    && value.contains("no-transform")
            }));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn event_source_response_streams_sync_content() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let locals = PyDict::new(py);
            py.run(c"messages = []\nasync def send(message):\n    messages.append(message)\nasync def receive():\n    return {'type': 'http.request'}", None, Some(&locals))?;
            let content = py.eval(c"['hello']", None, None)?.unbind();
            let response = EventSourceResponse::new(
                py,
                content,
                200,
                None,
                "text/event-stream",
                None,
                0.0,
                "\r\n",
            )?;
            let awaitable = response.__call__(
                py,
                PyDict::new(py).into_any().unbind(),
                locals.get_item("receive")?.unwrap().unbind(),
                locals.get_item("send")?.unwrap().unbind(),
            )?;
            awaitable_result(py, awaitable)?;

            let messages = locals.get_item("messages")?.unwrap().cast::<PyList>()?;
            assert_eq!(messages.len(), 3);
            let first = messages.get_item(0)?.cast::<PyDict>()?;
            assert_eq!(first.get_item("type")?.unwrap().extract::<String>()?, "http.response.start");
            let second = messages.get_item(1)?.cast::<PyDict>()?;
            let body = second.get_item("body")?.unwrap().extract::<Vec<u8>>()?;
            assert_eq!(String::from_utf8(body).unwrap(), "data: hello\r\n\r\n");
            let third = messages.get_item(2)?.cast::<PyDict>()?;
            assert!(!third.get_item("more_body")?.unwrap().extract::<bool>()?);
            Ok(())
        })
        .unwrap();
    }
}
