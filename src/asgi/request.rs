use std::sync::Arc;

use parking_lot::Mutex;
use percent_encoding::percent_decode;
use pyo3::exceptions::{PyKeyError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyIterator, PyNone, PyString};

const MAX_HEADERS: usize = 100;
const MAX_HEADER_SIZE: usize = 16_384;

pub(crate) fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

pub(crate) fn scope_dict<'py>(scope: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyDict>> {
    Ok(scope.cast_exact::<PyDict>()?.clone())
}

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn normalize_header_key(key: &str) -> Vec<u8> {
    key.as_bytes().iter().map(u8::to_ascii_lowercase).collect()
}

fn extract_header_pairs(obj: &Bound<'_, PyAny>) -> PyResult<Vec<(Vec<u8>, Vec<u8>)>> {
    PyIterator::from_object(obj)?
        .map(|item| {
            let item = item?;
            let mut pair = PyIterator::from_object(&item)?;
            let first = pair
                .next()
                .ok_or_else(|| PyRuntimeError::new_err("header pair must contain two items"))??;
            let second = pair
                .next()
                .ok_or_else(|| PyRuntimeError::new_err("header pair must contain two items"))??;
            Ok((first.extract::<Vec<u8>>()?, second.extract::<Vec<u8>>()?))
        })
        .collect()
}

fn decode_query_component(raw: &[u8]) -> String {
    let replaced = raw
        .iter()
        .map(|&byte| if byte == b'+' { b' ' } else { byte })
        .collect::<Vec<_>>();
    let decoded = percent_decode(&replaced).collect::<Vec<_>>();
    String::from_utf8_lossy(&decoded).into_owned()
}

pub(crate) fn build_url_from_scope(scope: &Bound<'_, PyDict>) -> PyResult<String> {
    let scheme = match scope.get_item("scheme")? {
        Some(value) => value.extract::<String>()?,
        None => String::from("http"),
    };
    let path = match scope.get_item("path")? {
        Some(value) => value.extract::<String>()?,
        None => String::from("/"),
    };
    let root_path = match scope.get_item("root_path")? {
        Some(value) => value.extract::<String>()?,
        None => String::new(),
    };
    let query_string = match scope.get_item("query_string")? {
        Some(value) => value.extract::<Vec<u8>>()?,
        None => Vec::new(),
    };

    let mut host = None;
    if let Some(headers) = scope.get_item("headers")? {
        for (name, value) in extract_header_pairs(&headers)? {
            if name.eq_ignore_ascii_case(b"host") {
                host = Some(decode_latin1(&value));
                break;
            }
        }
    }
    if host.is_none() {
        host = scope
            .get_item("server")?
            .and_then(|value| value.extract::<(String, u16)>().ok())
            .map(|(hostname, port)| {
                if (scheme == "http" && port == 80) || (scheme == "https" && port == 443) {
                    hostname
                } else {
                    format!("{hostname}:{port}")
                }
            });
    }

    let host = host.unwrap_or_else(|| String::from("localhost"));
    let full_path = format!("{root_path}{path}");
    if query_string.is_empty() {
        Ok(format!("{scheme}://{host}{full_path}"))
    } else {
        Ok(format!(
            "{scheme}://{host}{full_path}?{}",
            String::from_utf8_lossy(&query_string)
        ))
    }
}

pub(crate) fn parse_cookies(cookie_header: &str) -> Vec<(String, String)> {
    let mut parsed = Vec::new();
    for chunk in cookie_header.split(';') {
        let (key, value) = match chunk.split_once('=') {
            Some((key, value)) => (key.trim(), value.trim()),
            None => ("", chunk.trim()),
        };
        if !key.is_empty() || !value.is_empty() {
            parsed.push((key.to_owned(), value.trim_matches('"').to_owned()));
        }
    }
    parsed
}

pub(crate) async fn await_python_awaitable(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future =
        Python::attach(|py| pyo3_async_runtimes::tokio::into_future(awaitable.bind(py).clone()))?;
    future.await
}

#[pyclass(skip_from_py_object)]
#[derive(Clone, Default)]
pub struct Headers {
    raw: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Headers {
    fn from_raw(raw: Vec<(Vec<u8>, Vec<u8>)>) -> Self {
        validate_header_limits(&raw);
        Self { raw }
    }

    pub(crate) fn from_scope(scope: &Bound<'_, PyDict>) -> PyResult<Self> {
        let raw = match scope.get_item("headers")? {
            Some(value) => extract_header_pairs(&value)?,
            None => Vec::new(),
        };
        Ok(Self::from_raw(raw))
    }

    pub(crate) fn values_for(&self, key: &str) -> Vec<String> {
        let key = normalize_header_key(key);
        self.raw
            .iter()
            .filter(|(name, _)| *name == key)
            .map(|(_, value)| decode_latin1(value))
            .collect()
    }
}

fn validate_header_limits(raw: &[(Vec<u8>, Vec<u8>)]) {
    if raw.len() > MAX_HEADERS {
        tracing::warn!(
            "Headers: received {} headers, exceeding soft limit of {}. Accepting for backwards compatibility.",
            raw.len(),
            MAX_HEADERS
        );
    }

    if let Some((name, value)) = raw
        .iter()
        .find(|(name, value)| name.len().saturating_add(value.len()) > MAX_HEADER_SIZE)
    {
        tracing::warn!(
            "Headers: received header of {} bytes, exceeding soft limit of {}. Accepting for backwards compatibility.",
            name.len().saturating_add(value.len()),
            MAX_HEADER_SIZE
        );
    }
}

#[pymethods]
impl Headers {
    #[new]
    #[pyo3(signature = (raw=None, scope=None))]
    fn new(py: Python<'_>, raw: Option<Py<PyAny>>, scope: Option<Py<PyAny>>) -> PyResult<Self> {
        if let Some(raw) = raw {
            return Ok(Self::from_raw(extract_header_pairs(raw.bind(py))?));
        }
        if let Some(scope) = scope {
            return Self::from_scope(&scope_dict(scope.bind(py))?);
        }
        Ok(Self::default())
    }

    fn __getitem__(&self, key: &str) -> PyResult<String> {
        self.values_for(key)
            .into_iter()
            .next()
            .ok_or_else(|| PyKeyError::new_err(key.to_owned()))
    }

    #[pyo3(signature = (key, default=None))]
    fn get(&self, py: Python<'_>, key: &str, default: Option<Py<PyAny>>) -> Py<PyAny> {
        match self.values_for(key).into_iter().next() {
            Some(value) => PyString::new(py, &value).into_any().unbind(),
            None => default.unwrap_or_else(|| py_none(py)),
        }
    }

    pub(crate) fn getlist(&self, key: &str) -> Vec<String> {
        self.values_for(key)
    }

    fn keys(&self) -> Vec<String> {
        self.raw
            .iter()
            .map(|(name, _)| decode_latin1(name))
            .collect()
    }

    fn values(&self) -> Vec<String> {
        self.raw
            .iter()
            .map(|(_, value)| decode_latin1(value))
            .collect()
    }

    fn items(&self) -> Vec<(String, String)> {
        self.raw
            .iter()
            .map(|(name, value)| (decode_latin1(name), decode_latin1(value)))
            .collect()
    }

    fn __len__(&self) -> usize {
        self.raw.len()
    }

    fn __contains__(&self, key: &str) -> bool {
        let key = normalize_header_key(key);
        self.raw.iter().any(|(name, _)| *name == key)
    }

    fn __repr__(&self) -> String {
        format!("Headers({:?})", self.items())
    }
}

#[pyclass(skip_from_py_object)]
#[derive(Clone, Default)]
pub struct QueryParams {
    params: Vec<(String, String)>,
}

impl QueryParams {
    pub(crate) fn from_bytes(query_string: &[u8]) -> Self {
        let mut params = Vec::new();
        for segment in query_string.split(|byte| *byte == b'&') {
            if segment.is_empty() {
                continue;
            }
            let (key, value) = match segment.iter().position(|byte| *byte == b'=') {
                Some(index) => (&segment[..index], &segment[index + 1..]),
                None => (segment, &[][..]),
            };
            params.push((decode_query_component(key), decode_query_component(value)));
        }
        Self { params }
    }

    fn first_value(&self, key: &str) -> Option<String> {
        self.params
            .iter()
            .find_map(|(name, value)| (name == key).then(|| value.clone()))
    }
}

#[pymethods]
impl QueryParams {
    #[new]
    #[pyo3(signature = (query_string=None))]
    fn new(py: Python<'_>, query_string: Option<Py<PyAny>>) -> PyResult<Self> {
        match query_string {
            Some(query_string) => {
                let query_string = query_string.bind(py);
                if let Ok(raw) = query_string.extract::<Vec<u8>>() {
                    Ok(Self::from_bytes(&raw))
                } else {
                    Ok(Self::from_bytes(query_string.str()?.to_str()?.as_bytes()))
                }
            }
            None => Ok(Self::default()),
        }
    }

    fn __getitem__(&self, key: &str) -> PyResult<String> {
        self.first_value(key)
            .ok_or_else(|| PyKeyError::new_err(key.to_owned()))
    }

    #[pyo3(signature = (key, default=None))]
    fn get(&self, py: Python<'_>, key: &str, default: Option<Py<PyAny>>) -> Py<PyAny> {
        match self.first_value(key) {
            Some(value) => PyString::new(py, &value).into_any().unbind(),
            None => default.unwrap_or_else(|| py_none(py)),
        }
    }

    pub(crate) fn getlist(&self, key: &str) -> Vec<String> {
        self.params
            .iter()
            .filter(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
            .collect()
    }

    fn multi_items(&self) -> Vec<(String, String)> {
        self.params.clone()
    }

    fn __contains__(&self, key: &str) -> bool {
        self.params.iter().any(|(name, _)| name == key)
    }

    fn __str__(&self) -> String {
        self.params
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("&")
    }

    fn __repr__(&self) -> String {
        format!("QueryParams('{}')", self.__str__())
    }

    fn __len__(&self) -> usize {
        self.params.len()
    }
}

#[pyclass]
pub struct Request {
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Option<Py<PyAny>>,
    headers_cache: Arc<Mutex<Option<Headers>>>,
    query_params_cache: Arc<Mutex<Option<QueryParams>>>,
    body_cache: Arc<Mutex<Option<Vec<u8>>>>,
    json_cache: Arc<Mutex<Option<Py<PyAny>>>>,
    stream_consumed: Arc<Mutex<bool>>,
    disconnected: Arc<Mutex<bool>>,
}

#[pymethods]
impl Request {
    #[new]
    #[pyo3(signature = (scope, receive, send=None))]
    fn new(
        py: Python<'_>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let scope_dict = scope_dict(scope.bind(py))?;
        let scope_type = match scope_dict.get_item("type")? {
            Some(value) => value.extract::<String>()?,
            None => String::new(),
        };
        if scope_type != "http" {
            return Err(PyRuntimeError::new_err(
                "Request scope must be of type 'http'",
            ));
        }
        Ok(Self {
            scope,
            receive,
            send,
            headers_cache: Arc::new(Mutex::new(None)),
            query_params_cache: Arc::new(Mutex::new(None)),
            body_cache: Arc::new(Mutex::new(None)),
            json_cache: Arc::new(Mutex::new(None)),
            stream_consumed: Arc::new(Mutex::new(false)),
            disconnected: Arc::new(Mutex::new(false)),
        })
    }

    #[getter]
    fn method(&self, py: Python<'_>) -> PyResult<String> {
        let scope = scope_dict(self.scope.bind(py))?;
        match scope.get_item("method")? {
            Some(value) => value.extract::<String>(),
            None => Ok(String::new()),
        }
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
        if let Some(headers) = self.headers_cache.lock().as_ref() {
            return Py::new(py, headers.clone());
        }
        let headers = Headers::from_scope(&scope_dict(self.scope.bind(py))?)?;
        *self.headers_cache.lock() = Some(headers.clone());
        Py::new(py, headers)
    }

    #[getter]
    fn query_params(&self, py: Python<'_>) -> PyResult<Py<QueryParams>> {
        if let Some(query_params) = self.query_params_cache.lock().as_ref() {
            return Py::new(py, query_params.clone());
        }
        let scope = scope_dict(self.scope.bind(py))?;
        let query_string = match scope.get_item("query_string")? {
            Some(value) => value.extract::<Vec<u8>>()?,
            None => Vec::new(),
        };
        let query_params = QueryParams::from_bytes(&query_string);
        *self.query_params_cache.lock() = Some(query_params.clone());
        Py::new(py, query_params)
    }

    #[getter]
    fn path_params(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        Ok(match scope.get_item("path_params")? {
            Some(path_params) => path_params.unbind(),
            None => PyDict::new(py).into_any().unbind(),
        })
    }

    #[getter]
    fn cookies(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let result = PyDict::new(py);
        let headers = self.headers(py)?;
        for header in headers.bind(py).borrow().getlist("cookie") {
            for (key, value) in parse_cookies(&header) {
                result.set_item(key, value)?;
            }
        }
        Ok(result.into_any().unbind())
    }

    #[getter]
    fn client(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        Ok(match scope.get_item("client")? {
            Some(value) => value.unbind(),
            None => py_none(py),
        })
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
    fn app(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = scope_dict(self.scope.bind(py))?;
        Ok(match scope.get_item("app")? {
            Some(value) => value.unbind(),
            None => py_none(py),
        })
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
        self.send
            .as_ref()
            .map_or_else(|| py_none(py), |send| send.clone_ref(py))
    }

    fn body<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let receive = self.receive.clone_ref(py);
        let body_cache = Arc::clone(&self.body_cache);
        let stream_consumed = Arc::clone(&self.stream_consumed);
        let disconnected = Arc::clone(&self.disconnected);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if let Some(body) = body_cache.lock().clone() {
                return Python::attach(|py| Ok(PyBytes::new(py, &body).into_any().unbind()));
            }
            if *stream_consumed.lock() {
                let body = body_cache.lock().clone().unwrap_or_default();
                return Python::attach(|py| Ok(PyBytes::new(py, &body).into_any().unbind()));
            }

            let mut body = Vec::new();
            loop {
                let message =
                    await_python_awaitable(Python::attach(|py| -> PyResult<Py<PyAny>> {
                        let awaitable = receive.bind(py).call0()?;
                        Ok(awaitable.unbind())
                    })?)
                    .await?;

                let mut should_stop = false;
                let mut saw_disconnect = false;
                Python::attach(|py| -> PyResult<()> {
                    let message = message.bind(py).cast_exact::<PyDict>()?;
                    let message_type = match message.get_item("type")? {
                        Some(value) => value.extract::<String>()?,
                        None => String::new(),
                    };
                    match message_type.as_str() {
                        "http.request" => {
                            if let Some(chunk) = message.get_item("body")? {
                                let chunk = chunk.extract::<Vec<u8>>()?;
                                body.extend(chunk);
                            }
                            let more_body = match message.get_item("more_body")? {
                                Some(value) => value.extract::<bool>()?,
                                None => false,
                            };
                            should_stop = !more_body;
                        }
                        "http.disconnect" => {
                            should_stop = true;
                            saw_disconnect = true;
                        }
                        _ => {}
                    }
                    Ok(())
                })?;

                if saw_disconnect {
                    *disconnected.lock() = true;
                    *stream_consumed.lock() = true;
                    return Err(PyRuntimeError::new_err("Client disconnected"));
                }
                if should_stop {
                    *stream_consumed.lock() = true;
                    *body_cache.lock() = Some(body.clone());
                    return Python::attach(|py| Ok(PyBytes::new(py, &body).into_any().unbind()));
                }
            }
        })
    }

    fn json<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        if let Some(cached) = self.json_cache.lock().as_ref() {
            let cached = cached.clone_ref(py);
            return pyo3_async_runtimes::tokio::future_into_py(py, async move { Ok(cached) });
        }
        let body_awaitable = self.body(py)?.unbind();
        let json_cache = Arc::clone(&self.json_cache);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let body = await_python_awaitable(body_awaitable).await?;
            let parsed = Python::attach(|py| -> PyResult<Py<PyAny>> {
                let json = py.import("json")?;
                Ok(json.call_method1("loads", (body.bind(py),))?.unbind())
            })?;
            Python::attach(|py| -> PyResult<()> {
                *json_cache.lock() = Some(parsed.clone_ref(py));
                Ok(())
            })?;
            Ok(parsed)
        })
    }

    fn form<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let body_awaitable = self.body(py)?.unbind();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let body = await_python_awaitable(body_awaitable).await?;
            Python::attach(|py| {
                let body = body.bind(py).cast_exact::<PyBytes>()?.as_bytes();
                Ok(Py::new(py, QueryParams::from_bytes(body))?.into_any())
            })
        })
    }

    fn stream<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let body_future = self.body(py)?.unbind();
        let locals = PyDict::new(py);
        locals.set_item("body_future", body_future)?;
        py.run(
            c"async def _request_stream(body_future):\n    body = await body_future\n    if body:\n        yield body\n    yield b''",
            None,
            Some(&locals),
        )?;
        let stream_fn = locals
            .get_item("_request_stream")?
            .ok_or_else(|| PyRuntimeError::new_err("Failed to construct request stream"))?;
        stream_fn.call1((locals
            .get_item("body_future")?
            .ok_or_else(|| PyRuntimeError::new_err("Missing request body future"))?,))
    }

    fn close<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn is_disconnected<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let disconnected = Arc::clone(&self.disconnected);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let value = *disconnected.lock();
            Python::attach(|py| Ok(value.into_pyobject(py)?.to_owned().into_any().unbind()))
        })
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!("Request(method='{}')", self.method(py)?))
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Headers>()?;
    m.add_class::<QueryParams>()?;
    m.add_class::<Request>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── decode_latin1 ─────────────────────────────────────────────────────

    #[test]
    fn test_decode_latin1_ascii() {
        assert_eq!(decode_latin1(b"hello"), "hello");
    }

    #[test]
    fn test_decode_latin1_empty() {
        assert_eq!(decode_latin1(b""), "");
    }

    #[test]
    fn test_decode_latin1_high_bytes() {
        // 0xe9 is Latin-1 for é
        assert_eq!(decode_latin1(&[0xe9]), "\u{00e9}");
    }

    #[test]
    fn test_decode_latin1_mixed() {
        assert_eq!(decode_latin1(b"caf\xe9"), "caf\u{00e9}");
    }

    #[test]
    fn test_decode_latin1_all_ascii_printable() {
        let bytes: Vec<u8> = (0x20..=0x7e).collect();
        let result = decode_latin1(&bytes);
        assert_eq!(result.len(), bytes.len());
        for (i, ch) in result.chars().enumerate() {
            assert_eq!(ch as u32, u32::from(bytes[i]));
        }
    }

    // ── normalize_header_key ───────────────────────────────────────────────

    #[test]
    fn test_normalize_header_key_lowercase() {
        assert_eq!(normalize_header_key("content-type"), b"content-type");
    }

    #[test]
    fn test_normalize_header_key_mixed_case() {
        assert_eq!(normalize_header_key("Content-Type"), b"content-type");
    }

    #[test]
    fn test_normalize_header_key_uppercase() {
        assert_eq!(normalize_header_key("HOST"), b"host");
    }

    // ── decode_query_component ─────────────────────────────────────────────

    #[test]
    fn test_decode_query_component_plain() {
        assert_eq!(decode_query_component(b"hello"), "hello");
    }

    #[test]
    fn test_decode_query_component_plus_to_space() {
        assert_eq!(decode_query_component(b"hello+world"), "hello world");
    }

    #[test]
    fn test_decode_query_component_percent_encoded_space() {
        assert_eq!(decode_query_component(b"hello%20world"), "hello world");
    }

    #[test]
    fn test_decode_query_component_empty() {
        assert_eq!(decode_query_component(b""), "");
    }

    #[test]
    fn test_decode_query_component_special_chars() {
        assert_eq!(decode_query_component(b"%26%3D"), "&=");
    }

    #[test]
    fn test_decode_query_component_utf8() {
        // %C3%A9 is UTF-8 encoding of é
        assert_eq!(decode_query_component(b"%C3%A9"), "\u{00e9}");
    }

    #[test]
    fn test_decode_query_component_mixed_plus_and_percent() {
        assert_eq!(decode_query_component(b"a+b%20c"), "a b c");
    }

    // ── parse_cookies ──────────────────────────────────────────────────────

    #[test]
    fn test_parse_cookies_single() {
        let result = parse_cookies("name=value");
        assert_eq!(result, vec![(String::from("name"), String::from("value"))]);
    }

    #[test]
    fn test_parse_cookies_multiple() {
        let result = parse_cookies("a=1; b=2");
        assert_eq!(
            result,
            vec![
                (String::from("a"), String::from("1")),
                (String::from("b"), String::from("2")),
            ]
        );
    }

    #[test]
    fn test_parse_cookies_quoted_value() {
        // Quotes around value are stripped by trim_matches('"')
        let result = parse_cookies("a=\"quoted\"");
        assert_eq!(result, vec![(String::from("a"), String::from("quoted"))]);
    }

    #[test]
    fn test_parse_cookies_empty() {
        let result = parse_cookies("");
        assert!(result.is_empty());
    }

    #[test]
    fn test_parse_cookies_whitespace() {
        let result = parse_cookies(" a = 1 ; b = 2 ");
        assert_eq!(
            result,
            vec![
                (String::from("a"), String::from("1")),
                (String::from("b"), String::from("2")),
            ]
        );
    }

    #[test]
    fn test_parse_cookies_no_equals() {
        // When there's no '=', split_once returns None => key="", value=chunk
        let result = parse_cookies("name");
        assert_eq!(result, vec![(String::from(""), String::from("name"))]);
    }

    #[test]
    fn test_parse_cookies_empty_value() {
        let result = parse_cookies("a=");
        assert_eq!(result, vec![(String::from("a"), String::from(""))]);
    }

    #[test]
    fn test_parse_cookies_empty_segments() {
        // "; ; " splits into ["", " ", " "] which all trim to empty
        let result = parse_cookies("; ; ");
        assert!(result.is_empty());
    }

    // ── QueryParams ───────────────────────────────────────────────────────

    #[test]
    fn test_query_params_simple() {
        let qp = QueryParams::from_bytes(b"key=value");
        assert_eq!(qp.first_value("key"), Some(String::from("value")));
    }

    #[test]
    fn test_query_params_multiple() {
        let qp = QueryParams::from_bytes(b"a=1&b=2");
        assert_eq!(qp.first_value("a"), Some(String::from("1")));
        assert_eq!(qp.first_value("b"), Some(String::from("2")));
    }

    #[test]
    fn test_query_params_empty() {
        let qp = QueryParams::from_bytes(b"");
        assert!(qp.params.is_empty());
        assert_eq!(qp.first_value("any"), None);
    }

    #[test]
    fn test_query_params_no_value() {
        let qp = QueryParams::from_bytes(b"key");
        assert_eq!(qp.first_value("key"), Some(String::from("")));
    }

    #[test]
    fn test_query_params_duplicate_keys() {
        let qp = QueryParams::from_bytes(b"k=1&k=2");
        // first_value returns the first occurrence
        assert_eq!(qp.first_value("k"), Some(String::from("1")));
    }

    #[test]
    fn test_query_params_percent_encoded() {
        let qp = QueryParams::from_bytes(b"name=hello%20world");
        assert_eq!(qp.first_value("name"), Some(String::from("hello world")));
    }

    #[test]
    fn test_query_params_plus_as_space() {
        let qp = QueryParams::from_bytes(b"q=hello+world");
        assert_eq!(qp.first_value("q"), Some(String::from("hello world")));
    }

    #[test]
    fn test_query_params_empty_segments_skipped() {
        let qp = QueryParams::from_bytes(b"a=1&&b=2");
        assert_eq!(qp.first_value("a"), Some(String::from("1")));
        assert_eq!(qp.first_value("b"), Some(String::from("2")));
        assert_eq!(qp.params.len(), 2);
    }

    #[test]
    fn test_query_params_getlist() {
        let qp = QueryParams::from_bytes(b"k=1&k=2&k=3");
        assert_eq!(qp.getlist("k"), vec!["1", "2", "3"]);
    }

    #[test]
    fn test_query_params_getlist_missing() {
        let qp = QueryParams::from_bytes(b"a=1");
        let empty: Vec<String> = vec![];
        assert_eq!(qp.getlist("b"), empty);
    }

    #[test]
    fn test_query_params_multi_items() {
        let qp = QueryParams::from_bytes(b"a=1&b=2");
        assert_eq!(
            qp.multi_items(),
            vec![
                (String::from("a"), String::from("1")),
                (String::from("b"), String::from("2")),
            ]
        );
    }

    #[test]
    fn test_query_params_contains() {
        let qp = QueryParams::from_bytes(b"a=1");
        assert!(qp.__contains__("a"));
        assert!(!qp.__contains__("b"));
    }

    #[test]
    fn test_query_params_str() {
        let qp = QueryParams::from_bytes(b"a=1&b=2");
        assert_eq!(qp.__str__(), "a=1&b=2");
    }

    #[test]
    fn test_query_params_len() {
        let qp = QueryParams::from_bytes(b"a=1&b=2");
        assert_eq!(qp.__len__(), 2);
    }

    #[test]
    fn test_query_params_repr() {
        let qp = QueryParams::from_bytes(b"q=test");
        assert_eq!(qp.__repr__(), "QueryParams('q=test')");
    }

    #[test]
    fn test_query_params_getitem_found() {
        let qp = QueryParams::from_bytes(b"key=value");
        assert_eq!(qp.__getitem__("key").unwrap(), "value");
    }

    #[test]
    fn test_query_params_getitem_missing() {
        let qp = QueryParams::from_bytes(b"key=value");
        assert!(qp.__getitem__("missing").is_err());
    }

    #[test]
    fn test_query_params_empty_value() {
        let qp = QueryParams::from_bytes(b"key=");
        assert_eq!(qp.first_value("key"), Some(String::from("")));
    }

    // ── Headers ───────────────────────────────────────────────────────────

    #[test]
    fn test_headers_values_for_single() {
        let h = Headers {
            raw: vec![(b"content-type".to_vec(), b"text/html".to_vec())],
        };
        assert_eq!(h.values_for("content-type"), vec!["text/html"]);
    }

    #[test]
    fn test_headers_values_for_case_insensitive_lookup() {
        // Raw names are lowercase (ASGI convention); search key is normalized
        let h = Headers {
            raw: vec![(b"content-type".to_vec(), b"text/html".to_vec())],
        };
        // Lookup with mixed case still matches because search key is lowered
        assert_eq!(h.values_for("Content-Type"), vec!["text/html"]);
        assert_eq!(h.values_for("CONTENT-TYPE"), vec!["text/html"]);
    }

    #[test]
    fn test_headers_values_for_multiple() {
        let h = Headers {
            raw: vec![
                (b"set-cookie".to_vec(), b"a=1".to_vec()),
                (b"set-cookie".to_vec(), b"b=2".to_vec()),
            ],
        };
        assert_eq!(h.values_for("set-cookie"), vec!["a=1", "b=2"]);
    }

    #[test]
    fn test_headers_values_for_no_match() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        let empty: Vec<String> = vec![];
        assert_eq!(h.values_for("content-type"), empty);
    }

    #[test]
    fn test_headers_contains() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        assert!(h.__contains__("host"));
        assert!(h.__contains__("HOST")); // search key is normalized to lowercase
        assert!(!h.__contains__("other"));
    }

    #[test]
    fn test_headers_len() {
        let h = Headers {
            raw: vec![
                (b"a".to_vec(), b"1".to_vec()),
                (b"b".to_vec(), b"2".to_vec()),
                (b"c".to_vec(), b"3".to_vec()),
            ],
        };
        assert_eq!(h.__len__(), 3);
    }

    #[test]
    fn test_headers_items() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        assert_eq!(
            h.items(),
            vec![(String::from("host"), String::from("example.com"))]
        );
    }

    #[test]
    fn test_headers_keys_values() {
        let h = Headers {
            raw: vec![
                (b"a".to_vec(), b"1".to_vec()),
                (b"b".to_vec(), b"2".to_vec()),
            ],
        };
        assert_eq!(h.keys(), vec!["a", "b"]);
        assert_eq!(h.values(), vec!["1", "2"]);
    }

    #[test]
    fn test_headers_getitem_found() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        assert_eq!(h.__getitem__("host").unwrap(), "example.com");
    }

    #[test]
    fn test_headers_getitem_case_insensitive() {
        // Raw name is lowercase; lookup with mixed case works
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        assert_eq!(h.__getitem__("Host").unwrap(), "example.com");
        assert_eq!(h.__getitem__("HOST").unwrap(), "example.com");
    }

    #[test]
    fn test_headers_getitem_missing() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        assert!(h.__getitem__("missing").is_err());
    }

    #[test]
    fn test_headers_getlist_alias() {
        let h = Headers {
            raw: vec![
                (b"accept".to_vec(), b"text/html".to_vec()),
                (b"accept".to_vec(), b"application/json".to_vec()),
            ],
        };
        // getlist calls values_for
        assert_eq!(h.getlist("accept"), vec!["text/html", "application/json"]);
    }

    #[test]
    fn test_headers_empty() {
        let h = Headers::default();
        assert_eq!(h.__len__(), 0);
        assert!(h.keys().is_empty());
        assert!(h.values().is_empty());
        assert!(h.items().is_empty());
    }

    #[test]
    fn test_headers_repr() {
        let h = Headers {
            raw: vec![(b"host".to_vec(), b"example.com".to_vec())],
        };
        let repr = h.__repr__();
        assert!(repr.starts_with("Headers("));
        assert!(repr.contains("host"));
        assert!(repr.contains("example.com"));
    }

    // ── Additional edge-case tests ────────────────────────────────────

    #[test]
    fn test_decode_latin1_full_high_range() {
        // Every byte 0x80..=0xFF should produce the corresponding Unicode code point
        for byte in 0x80u8..=0xFF {
            let result = decode_latin1(&[byte]);
            assert_eq!(result.chars().next().unwrap() as u32, u32::from(byte));
        }
    }

    #[test]
    fn test_decode_query_component_already_decoded() {
        assert_eq!(
            decode_query_component(b"no encoding here"),
            "no encoding here"
        );
    }

    #[test]
    fn test_parse_cookies_value_with_equals() {
        // split_once('=') should only split at the first '='
        let result = parse_cookies("token=abc=def");
        assert_eq!(
            result,
            vec![(String::from("token"), String::from("abc=def"))]
        );
    }

    #[test]
    fn test_parse_cookies_duplicate_keys() {
        let result = parse_cookies("a=1; a=2");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], (String::from("a"), String::from("1")));
        assert_eq!(result[1], (String::from("a"), String::from("2")));
    }

    #[test]
    fn test_parse_cookies_semicolon_no_space() {
        let result = parse_cookies("a=1;b=2");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].0, "a");
        assert_eq!(result[1].0, "b");
    }

    #[test]
    fn test_query_params_encoded_key() {
        let qp = QueryParams::from_bytes(b"hello%20world=value");
        assert_eq!(qp.first_value("hello world"), Some(String::from("value")));
    }

    #[test]
    fn test_query_params_equals_in_value() {
        let qp = QueryParams::from_bytes(b"key=a=b");
        assert_eq!(qp.first_value("key"), Some(String::from("a=b")));
    }

    #[test]
    fn test_query_params_many_params() {
        let qp = QueryParams::from_bytes(b"a=1&b=2&c=3&d=4&e=5");
        assert_eq!(qp.__len__(), 5);
        assert_eq!(qp.first_value("c"), Some(String::from("3")));
        assert_eq!(qp.first_value("e"), Some(String::from("5")));
    }

    #[test]
    fn test_query_params_multi_items_preserves_order() {
        let qp = QueryParams::from_bytes(b"z=3&a=1&m=2");
        let items = qp.multi_items();
        assert_eq!(items[0].0, "z");
        assert_eq!(items[1].0, "a");
        assert_eq!(items[2].0, "m");
    }

    #[test]
    fn test_headers_duplicate_keys_getitem_returns_first() {
        let h = Headers {
            raw: vec![
                (b"x-val".to_vec(), b"first".to_vec()),
                (b"x-val".to_vec(), b"second".to_vec()),
            ],
        };
        assert_eq!(h.__getitem__("x-val").unwrap(), "first");
    }

    #[test]
    fn test_headers_empty_value() {
        let h = Headers {
            raw: vec![(b"x-empty".to_vec(), b"".to_vec())],
        };
        assert_eq!(h.values_for("x-empty"), vec![""]);
    }

    #[test]
    fn test_headers_latin1_value_decoding() {
        let h = Headers {
            raw: vec![(b"x-val".to_vec(), vec![0xe9])],
        };
        assert_eq!(h.values_for("x-val"), vec!["\u{00e9}"]);
    }

    #[test]
    fn test_headers_constructor_accepts_more_than_soft_limit() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let raw = pyo3::types::PyList::empty(py);
            for index in 0..=MAX_HEADERS {
                raw.append((
                    PyBytes::new(py, format!("x-{index}").as_bytes()),
                    PyBytes::new(py, b"1"),
                ))?;
            }

            let headers = Headers::new(py, Some(raw.into_any().unbind()), None)?;
            assert_eq!(headers.__len__(), MAX_HEADERS + 1);
            assert_eq!(headers.__getitem__("x-100")?, "1");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn test_headers_constructor_accepts_oversized_header() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let raw = pyo3::types::PyList::empty(py);
            raw.append((
                PyBytes::new(py, b"x-large"),
                PyBytes::new(py, &vec![b'a'; MAX_HEADER_SIZE + 1]),
            ))?;

            let headers = Headers::new(py, Some(raw.into_any().unbind()), None)?;
            assert_eq!(headers.__len__(), 1);
            assert_eq!(headers.getlist("x-large")[0].len(), MAX_HEADER_SIZE + 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn test_query_params_keys_via_multi_items() {
        let qp = QueryParams::from_bytes(b"x=1&y=2&z=3");
        let keys: Vec<String> = qp.multi_items().into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, vec!["x", "y", "z"]);
    }
}
