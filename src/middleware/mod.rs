pub mod authentication;
pub mod base;
pub mod cors;
pub mod errors;
pub mod gzip;
pub mod httpsredirect;
pub mod proxyheaders;
pub mod sessions;
pub mod trustedhost;

use pyo3::exceptions::{PyKeyError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyIterator, PyList, PyTuple};

pub(super) type HeaderPair = (Vec<u8>, Vec<u8>);

const CAPTURE_SEND_SOURCE: &str = r"
async def capture_send(message):
    copied = dict(message)
    if 'headers' in copied:
        copied['headers'] = list(copied['headers'])
    messages.append(copied)
";

#[pyclass(from_py_object)]
pub struct Middleware {
    #[pyo3(get)]
    pub cls: Py<PyAny>,
    pub kwargs: Vec<(String, Py<PyAny>)>,
}

impl Clone for Middleware {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            cls: self.cls.clone_ref(py),
            kwargs: self
                .kwargs
                .iter()
                .map(|(key, value)| (key.clone(), value.clone_ref(py)))
                .collect(),
        })
    }
}

#[pymethods]
impl Middleware {
    #[new]
    #[pyo3(signature = (cls, **kwargs))]
    fn new(cls: Py<PyAny>, kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Self> {
        let kwargs = match kwargs {
            Some(kwargs) => kwargs
                .iter()
                .map(|(key, value)| Ok((key.extract::<String>()?, value.unbind())))
                .collect::<PyResult<Vec<_>>>()?,
            None => Vec::new(),
        };
        Ok(Self { cls, kwargs })
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let cls_name = match self.cls.bind(py).getattr("__name__") {
            Ok(name) => name.extract::<String>()?,
            Err(_) => self.cls.bind(py).repr()?.to_str()?.to_owned(),
        };
        let kwargs_repr = kwargs_dict(py, &self.kwargs)?.repr()?.to_str()?.to_owned();
        Ok(format!("Middleware({cls_name}, {kwargs_repr})"))
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let cls = self.cls.clone_ref(py);
        let kwargs = kwargs_dict(py, &self.kwargs)?;
        let args = PyTuple::empty(py);
        let tuple = PyTuple::new(
            py,
            [
                cls.bind(py).clone().into_any(),
                args.into_any(),
                kwargs.into_any(),
            ],
        )?;
        py.import("builtins")?.call_method1("iter", (tuple,))
    }
}

fn kwargs_dict<'py>(
    py: Python<'py>,
    kwargs: &[(String, Py<PyAny>)],
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (key, value) in kwargs {
        dict.set_item(key, value.bind(py))?;
    }
    Ok(dict)
}

pub(super) fn scope_type(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<String> {
    scope
        .bind(py)
        .cast::<PyDict>()?
        .get_item("type")?
        .ok_or_else(|| PyKeyError::new_err("type"))?
        .extract()
}

pub(super) fn scope_method(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<String> {
    scope
        .bind(py)
        .cast::<PyDict>()?
        .get_item("method")?
        .ok_or_else(|| PyKeyError::new_err("method"))?
        .extract()
}

pub(super) fn scope_headers(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<Vec<HeaderPair>> {
    match scope.bind(py).cast::<PyDict>()?.get_item("headers")? {
        Some(headers) => {
            let iterator = PyIterator::from_object(&headers)?;
            iterator
                .map(|item| {
                    let item = item?;
                    let mut pair = PyIterator::from_object(&item)?;
                    let name = pair.next().ok_or_else(|| {
                        PyRuntimeError::new_err("header pair must contain two items")
                    })??;
                    let value = pair.next().ok_or_else(|| {
                        PyRuntimeError::new_err("header pair must contain two items")
                    })??;
                    Ok((name.extract::<Vec<u8>>()?, value.extract::<Vec<u8>>()?))
                })
                .collect()
        }
        None => Ok(Vec::new()),
    }
}

pub(super) fn message_type(py: Python<'_>, message: &Py<PyAny>) -> PyResult<String> {
    message
        .bind(py)
        .cast::<PyDict>()?
        .get_item("type")?
        .ok_or_else(|| PyKeyError::new_err("type"))?
        .extract()
}

pub(super) fn message_status(py: Python<'_>, message: &Py<PyAny>) -> PyResult<u16> {
    message
        .bind(py)
        .cast::<PyDict>()?
        .get_item("status")?
        .ok_or_else(|| PyKeyError::new_err("status"))?
        .extract()
}

pub(super) fn message_headers(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Vec<HeaderPair>> {
    match message.bind(py).cast::<PyDict>()?.get_item("headers")? {
        Some(headers) => {
            let iterator = PyIterator::from_object(&headers)?;
            iterator
                .map(|item| {
                    let item = item?;
                    let mut pair = PyIterator::from_object(&item)?;
                    let name = pair.next().ok_or_else(|| {
                        PyRuntimeError::new_err("header pair must contain two items")
                    })??;
                    let value = pair.next().ok_or_else(|| {
                        PyRuntimeError::new_err("header pair must contain two items")
                    })??;
                    Ok((name.extract::<Vec<u8>>()?, value.extract::<Vec<u8>>()?))
                })
                .collect()
        }
        None => Ok(Vec::new()),
    }
}

pub(super) fn message_body(py: Python<'_>, message: &Py<PyAny>) -> PyResult<Vec<u8>> {
    match message.bind(py).cast::<PyDict>()?.get_item("body")? {
        Some(body) => body.extract(),
        None => Ok(Vec::new()),
    }
}

pub(super) fn get_header(headers: &[HeaderPair], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(header_name, _)| header_name.eq_ignore_ascii_case(name.as_bytes()))
        .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
}

pub(super) fn has_header(headers: &[HeaderPair], name: &str) -> bool {
    headers
        .iter()
        .any(|(header_name, _)| header_name.eq_ignore_ascii_case(name.as_bytes()))
}

pub(super) fn upsert_header(headers: &mut Vec<HeaderPair>, name: &str, value: &str) {
    remove_header(headers, name);
    headers.push((name.as_bytes().to_vec(), value.as_bytes().to_vec()));
}

pub(super) fn remove_header(headers: &mut Vec<HeaderPair>, name: &str) {
    headers.retain(|(header_name, _)| !header_name.eq_ignore_ascii_case(name.as_bytes()));
}

pub(super) fn add_vary_header(headers: &mut Vec<HeaderPair>, value: &str) {
    if let Some((_, current)) = headers
        .iter_mut()
        .find(|(header_name, _)| header_name.eq_ignore_ascii_case(b"vary"))
    {
        let current_text = String::from_utf8_lossy(current);
        if current_text
            .split(',')
            .map(str::trim)
            .any(|existing| existing.eq_ignore_ascii_case(value))
        {
            return;
        }
        let new_value = if current_text.trim().is_empty() {
            value.to_owned()
        } else {
            format!("{current_text}, {value}")
        };
        *current = new_value.into_bytes();
        return;
    }

    headers.push((b"vary".to_vec(), value.as_bytes().to_vec()));
}

pub(super) fn mapping_to_headers(
    _py: Python<'_>,
    mapping: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<HeaderPair>> {
    let Some(mapping) = mapping else {
        return Ok(Vec::new());
    };
    if mapping.is_none() {
        return Ok(Vec::new());
    }

    let items = mapping.call_method0("items")?;
    let mut headers = Vec::new();
    for item in items.try_iter()? {
        let item = item?;
        let (name, value): (String, String) = item.extract()?;
        headers.push((name.into_bytes(), value.into_bytes()));
    }
    Ok(headers)
}

pub(super) fn messages_to_vec(py: Python<'_>, messages: &Py<PyList>) -> PyResult<Vec<Py<PyAny>>> {
    messages
        .bind(py)
        .iter()
        .map(|item| Ok(item.unbind()))
        .collect()
}

fn header_list<'py>(py: Python<'py>, headers: &[HeaderPair]) -> PyResult<Bound<'py, PyList>> {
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

fn message_dict(
    py: Python<'_>,
    type_: &str,
    status: Option<u16>,
    headers: Option<&[HeaderPair]>,
    body: Option<&[u8]>,
    more_body: Option<bool>,
) -> PyResult<Py<PyAny>> {
    let dict = PyDict::new(py);
    dict.set_item("type", type_)?;
    if let Some(status) = status {
        dict.set_item("status", status)?;
    }
    if let Some(headers) = headers {
        dict.set_item("headers", header_list(py, headers)?)?;
    }
    if let Some(body) = body {
        dict.set_item("body", PyBytes::new(py, body))?;
    }
    if let Some(more_body) = more_body {
        dict.set_item("more_body", more_body)?;
    }
    Ok(dict.into_any().unbind())
}

pub(super) fn make_message_collector(py: Python<'_>) -> PyResult<(Py<PyAny>, Py<PyList>)> {
    let locals = PyDict::new(py);
    let messages = PyList::empty(py);
    locals.set_item("messages", &messages)?;
    py.import("builtins")?
        .call_method1("exec", (CAPTURE_SEND_SOURCE, &locals))?;
    let capture_send = locals
        .get_item("capture_send")?
        .ok_or_else(|| PyRuntimeError::new_err("capture_send not defined"))?;
    Ok((capture_send.unbind(), messages.unbind()))
}

pub(super) async fn call_asgi_app(
    app: &Py<PyAny>,
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
) -> PyResult<()> {
    let app = Python::attach(|py| app.clone_ref(py));
    let awaitable = Python::attach(|py| {
        Ok::<Py<PyAny>, PyErr>(
            app.bind(py)
                .call1((scope.bind(py), receive.bind(py), send.bind(py)))?
                .unbind(),
        )
    })?;
    let _ = crate::server::await_python_awaitable(awaitable).await?;
    Ok(())
}

pub(super) async fn call_async_callable(callable: &Py<PyAny>, arg: Py<PyAny>) -> PyResult<()> {
    let callable = Python::attach(|py| callable.clone_ref(py));
    let awaitable = Python::attach(|py| {
        Ok::<Py<PyAny>, PyErr>(callable.bind(py).call1((arg.bind(py),))?.unbind())
    })?;
    let _ = crate::server::await_python_awaitable(awaitable).await?;
    Ok(())
}

pub(super) async fn send_start(
    send: &Py<PyAny>,
    status: u16,
    headers: &[HeaderPair],
) -> PyResult<()> {
    let message = Python::attach(|py| {
        message_dict(
            py,
            "http.response.start",
            Some(status),
            Some(headers),
            None,
            None,
        )
    })?;
    call_async_callable(send, message).await
}

pub(super) async fn send_body(send: &Py<PyAny>, body: &[u8], more_body: bool) -> PyResult<()> {
    let message = Python::attach(|py| {
        message_dict(
            py,
            "http.response.body",
            None,
            None,
            Some(body),
            Some(more_body),
        )
    })?;
    call_async_callable(send, message).await
}

pub(super) async fn replay_messages(send: &Py<PyAny>, messages: &[Py<PyAny>]) -> PyResult<()> {
    for message in messages {
        let cloned = Python::attach(|py| message.clone_ref(py));
        call_async_callable(send, cloned).await?;
    }
    Ok(())
}

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "middleware")?;
    m.add_class::<Middleware>()?;
    authentication::register(&m)?;
    base::register(&m)?;
    cors::register(&m)?;
    errors::register(&m)?;
    gzip::register(&m)?;
    httpsredirect::register(&m)?;
    proxyheaders::register(&m)?;
    sessions::register(&m)?;
    trustedhost::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_header_finds_case_insensitive() {
        let headers: Vec<HeaderPair> = vec![(b"Content-Type".to_vec(), b"text/html".to_vec())];
        assert_eq!(
            get_header(&headers, "content-type").as_deref(),
            Some("text/html")
        );
        assert_eq!(
            get_header(&headers, "Content-Type").as_deref(),
            Some("text/html")
        );
        assert_eq!(
            get_header(&headers, "CONTENT-TYPE").as_deref(),
            Some("text/html")
        );
    }

    #[test]
    fn get_header_returns_none_when_missing() {
        let headers: Vec<HeaderPair> = vec![];
        assert!(get_header(&headers, "x-missing").is_none());
    }

    #[test]
    fn has_header_case_insensitive() {
        let headers: Vec<HeaderPair> = vec![(b"Accept-Encoding".to_vec(), b"gzip".to_vec())];
        assert!(has_header(&headers, "accept-encoding"));
        assert!(has_header(&headers, "Accept-Encoding"));
        assert!(!has_header(&headers, "x-other"));
    }

    #[test]
    fn upsert_header_replaces_existing() {
        let mut headers: Vec<HeaderPair> = vec![(b"content-type".to_vec(), b"text/html".to_vec())];
        upsert_header(&mut headers, "content-type", "application/json");
        assert_eq!(headers.len(), 1);
        assert_eq!(
            get_header(&headers, "content-type").as_deref(),
            Some("application/json")
        );
    }

    #[test]
    fn upsert_header_adds_when_missing() {
        let mut headers: Vec<HeaderPair> = vec![];
        upsert_header(&mut headers, "x-new", "value");
        assert_eq!(headers.len(), 1);
        assert_eq!(get_header(&headers, "x-new").as_deref(), Some("value"));
    }

    #[test]
    fn remove_header_removes_case_insensitive() {
        let mut headers: Vec<HeaderPair> = vec![
            (b"X-Token".to_vec(), b"abc".to_vec()),
            (b"Content-Type".to_vec(), b"text/html".to_vec()),
        ];
        remove_header(&mut headers, "x-token");
        assert_eq!(headers.len(), 1);
        assert!(!has_header(&headers, "x-token"));
    }

    #[test]
    fn remove_header_noop_when_absent() {
        let mut headers: Vec<HeaderPair> = vec![(b"Content-Type".to_vec(), b"text/html".to_vec())];
        remove_header(&mut headers, "x-missing");
        assert_eq!(headers.len(), 1);
    }

    #[test]
    fn add_vary_header_creates_when_absent() {
        let mut headers: Vec<HeaderPair> = vec![];
        add_vary_header(&mut headers, "Origin");
        assert_eq!(get_header(&headers, "vary").as_deref(), Some("Origin"));
    }

    #[test]
    fn add_vary_header_appends_to_existing() {
        let mut headers: Vec<HeaderPair> = vec![(b"vary".to_vec(), b"Accept-Encoding".to_vec())];
        add_vary_header(&mut headers, "Origin");
        assert_eq!(
            get_header(&headers, "vary").as_deref(),
            Some("Accept-Encoding, Origin")
        );
    }

    #[test]
    fn add_vary_header_does_not_duplicate() {
        let mut headers: Vec<HeaderPair> = vec![(b"vary".to_vec(), b"Origin".to_vec())];
        add_vary_header(&mut headers, "Origin");
        assert_eq!(get_header(&headers, "vary").as_deref(), Some("Origin"));
    }

    #[test]
    fn add_vary_header_dedup_is_case_insensitive() {
        let mut headers: Vec<HeaderPair> = vec![(b"vary".to_vec(), b"origin".to_vec())];
        add_vary_header(&mut headers, "Origin");
        // Should not duplicate because case-insensitive match
        assert_eq!(get_header(&headers, "vary").as_deref(), Some("origin"));
    }
}
