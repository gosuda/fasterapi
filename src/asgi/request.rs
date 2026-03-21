use std::sync::Arc;

use parking_lot::Mutex;
use percent_encoding::percent_decode;
use pyo3::exceptions::{PyKeyError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyNone, PyString};

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn scope_dict<'py>(scope: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyDict>> {
    Ok(scope.cast_exact::<PyDict>()?.clone())
}

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn normalize_header_key(key: &str) -> Vec<u8> {
    key.as_bytes().iter().map(u8::to_ascii_lowercase).collect()
}

fn extract_header_pairs(obj: &Bound<'_, PyAny>) -> PyResult<Vec<(Vec<u8>, Vec<u8>)>> {
    obj.extract::<Vec<(Vec<u8>, Vec<u8>)>>()
}

fn decode_query_component(raw: &[u8]) -> String {
    let replaced = raw
        .iter()
        .map(|&byte| if byte == b'+' { b' ' } else { byte })
        .collect::<Vec<_>>();
    let decoded = percent_decode(&replaced).collect::<Vec<_>>();
    String::from_utf8_lossy(&decoded).into_owned()
}

fn build_url_from_scope(scope: &Bound<'_, PyDict>) -> PyResult<String> {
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

fn parse_cookies(cookie_header: &str) -> Vec<(String, String)> {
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

async fn await_python_awaitable(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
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
    fn from_scope(scope: &Bound<'_, PyDict>) -> PyResult<Self> {
        let raw = match scope.get_item("headers")? {
            Some(value) => extract_header_pairs(&value)?,
            None => Vec::new(),
        };
        Ok(Self { raw })
    }

    fn values_for(&self, key: &str) -> Vec<String> {
        let key = normalize_header_key(key);
        self.raw
            .iter()
            .filter(|(name, _)| *name == key)
            .map(|(_, value)| decode_latin1(value))
            .collect()
    }
}

#[pymethods]
impl Headers {
    #[new]
    #[pyo3(signature = (raw=None, scope=None))]
    fn new(py: Python<'_>, raw: Option<Py<PyAny>>, scope: Option<Py<PyAny>>) -> PyResult<Self> {
        if let Some(raw) = raw {
            return Ok(Self {
                raw: extract_header_pairs(raw.bind(py))?,
            });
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

    fn getlist(&self, key: &str) -> Vec<String> {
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
    fn from_bytes(query_string: &[u8]) -> Self {
        let mut params = Vec::new();
        for segment in query_string.split(|byte| *byte == b'&') {
            if segment.is_empty() {
                continue;
            }
            if let Some(index) = segment.iter().position(|byte| *byte == b'=') {
                params.push((
                    decode_query_component(&segment[..index]),
                    decode_query_component(&segment[index + 1..]),
                ));
            } else {
                params.push((decode_query_component(segment), String::new()));
            }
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
                if let Ok(bytes) = query_string.extract::<Vec<u8>>() {
                    Ok(Self::from_bytes(&bytes))
                } else {
                    Ok(Self::from_bytes(
                        query_string.extract::<String>()?.as_bytes(),
                    ))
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

    fn getlist(&self, key: &str) -> Vec<String> {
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
