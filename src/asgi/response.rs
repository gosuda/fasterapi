use std::fs;

use pyo3::exceptions::{PyAttributeError, PyRuntimeError, PyStopAsyncIteration};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyIterator, PyList, PyNone};

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn encode_content(py: Python<'_>, content: Option<Py<PyAny>>) -> PyResult<Vec<u8>> {
    match content {
        None => Ok(Vec::new()),
        Some(content) => {
            let content = content.bind(py);
            if content.is_none() {
                Ok(Vec::new())
            } else if let Ok(bytes) = content.extract::<Vec<u8>>() {
                Ok(bytes)
            } else {
                Ok(content.str()?.to_string_lossy().into_owned().into_bytes())
            }
        }
    }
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
                item.extract::<(String, String)>()
            })
            .collect()
    }
}

fn header_dict(py: Python<'_>, headers: &[(String, String)]) -> PyResult<Py<PyAny>> {
    let dict = PyDict::new(py);
    for (name, value) in headers {
        dict.set_item(name, value)?;
    }
    Ok(dict.into_any().unbind())
}

fn ensure_default_headers(
    mut headers: Vec<(String, String)>,
    body: &[u8],
    status_code: u16,
    media_type: Option<&str>,
) -> Vec<(String, String)> {
    if !(headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        || status_code < 200
        || status_code == 204
        || status_code == 304)
    {
        headers.push((String::from("content-length"), body.len().to_string()));
    }
    if let Some(media_type) = media_type {
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        {
            headers.push((String::from("content-type"), media_type.to_owned()));
        }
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

fn guess_media_type(py: Python<'_>, path: &str) -> PyResult<String> {
    let mimetypes = py.import("mimetypes")?;
    let (guess, _encoding): (Option<String>, Option<String>) =
        mimetypes.call_method1("guess_type", (path,))?.extract()?;
    Ok(guess.unwrap_or_else(|| String::from("text/plain")))
}

fn quote_location(py: Python<'_>, url: &str) -> PyResult<String> {
    let urllib = py.import("urllib.parse")?;
    urllib
        .call_method1("quote", (url, ":/%#?=@[]!$&'()*+,;"))?
        .extract::<String>()
}

fn encode_stream_chunk(chunk: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    if let Ok(bytes) = chunk.extract::<Vec<u8>>() {
        Ok(bytes)
    } else {
        Ok(chunk.str()?.to_string_lossy().into_owned().into_bytes())
    }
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

#[pyclass(subclass)]
pub struct Response {
    body: Vec<u8>,
    status_code: u16,
    media_type: Option<String>,
    background: Option<Py<PyAny>>,
    headers: Vec<(String, String)>,
}

impl Response {
    fn build(
        py: Python<'_>,
        content: Option<Py<PyAny>>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: Option<String>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let body = encode_content(py, content)?;
        let headers = ensure_default_headers(
            extract_headers(py, headers)?,
            &body,
            status_code,
            media_type.as_deref(),
        );
        Ok(Self {
            body,
            status_code,
            media_type,
            background,
            headers,
        })
    }
}

#[pymethods]
impl Response {
    #[new]
    #[pyo3(signature = (content=None, status_code=200, headers=None, media_type=None, background=None))]
    fn new(
        py: Python<'_>,
        content: Option<Py<PyAny>>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: Option<String>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        Self::build(py, content, status_code, headers, media_type, background)
    }

    #[getter]
    fn body<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.body)
    }

    #[getter]
    fn status_code(&self) -> u16 {
        self.status_code
    }

    #[getter]
    fn media_type(&self) -> Option<String> {
        self.media_type.clone()
    }

    #[getter]
    fn background(&self, py: Python<'_>) -> Py<PyAny> {
        self.background
            .as_ref()
            .map_or_else(|| py_none(py), |background| background.clone_ref(py))
    }

    #[getter]
    fn headers(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        py_header_list(py, &self.headers)
    }

    fn raw_headers(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        py_header_list(py, &self.headers)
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
        let body = self.body.clone();
        let background = self
            .background
            .as_ref()
            .map(|background| background.clone_ref(py));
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

            let body_message = Python::attach(|py| {
                build_send_message(py, |message| {
                    message.set_item("type", "http.response.body")?;
                    message.set_item("body", PyBytes::new(py, &body))?;
                    Ok(())
                })
            })?;
            send_python_message(&send, body_message).await?;
            run_background(background).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    fn __repr__(&self) -> String {
        format!("Response(status_code={})", self.status_code)
    }
}

#[pyclass(extends = Response)]
pub struct JSONResponse {}

#[pymethods]
impl JSONResponse {
    #[new]
    #[pyo3(signature = (content, status_code=200, headers=None, media_type=None, background=None))]
    fn new(
        py: Python<'_>,
        content: Py<PyAny>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: Option<String>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<(Self, Response)> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("ensure_ascii", false)?;
        kwargs.set_item("allow_nan", false)?;
        kwargs.set_item("separators", (",", ":"))?;
        let json = py.import("json")?;
        let rendered = json.call_method("dumps", (content.bind(py),), Some(&kwargs))?;
        let parent = Response::build(
            py,
            Some(rendered.unbind()),
            status_code,
            headers,
            Some(media_type.unwrap_or_else(|| String::from("application/json"))),
            background,
        )?;
        Ok((JSONResponse {}, parent))
    }
}

#[pyclass(extends = Response)]
pub struct HTMLResponse {}

#[pymethods]
impl HTMLResponse {
    #[new]
    #[pyo3(signature = (content=None, status_code=200, headers=None, background=None))]
    fn new(
        py: Python<'_>,
        content: Option<Py<PyAny>>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<(Self, Response)> {
        Ok((
            HTMLResponse {},
            Response::build(
                py,
                content,
                status_code,
                headers,
                Some(String::from("text/html; charset=utf-8")),
                background,
            )?,
        ))
    }
}

#[pyclass(extends = Response)]
pub struct PlainTextResponse {}

#[pymethods]
impl PlainTextResponse {
    #[new]
    #[pyo3(signature = (content=None, status_code=200, headers=None, background=None))]
    fn new(
        py: Python<'_>,
        content: Option<Py<PyAny>>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<(Self, Response)> {
        Ok((
            PlainTextResponse {},
            Response::build(
                py,
                content,
                status_code,
                headers,
                Some(String::from("text/plain; charset=utf-8")),
                background,
            )?,
        ))
    }
}

#[pyclass(extends = Response)]
pub struct RedirectResponse {}

#[pymethods]
impl RedirectResponse {
    #[new]
    #[pyo3(signature = (url, status_code=307, headers=None, background=None))]
    fn new(
        py: Python<'_>,
        url: Py<PyAny>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<(Self, Response)> {
        let url_string = url.bind(py).str()?.to_string_lossy().into_owned();
        let mut header_pairs = extract_headers(py, headers)?;
        header_pairs.push((String::from("location"), quote_location(py, &url_string)?));
        let parent = Response::build(
            py,
            None,
            status_code,
            Some(header_dict(py, &header_pairs)?),
            None,
            background,
        )?;
        Ok((RedirectResponse {}, parent))
    }
}

#[pyclass(extends = Response)]
pub struct StreamingResponse {
    content: Py<PyAny>,
}

#[pymethods]
impl StreamingResponse {
    #[new]
    #[pyo3(signature = (content, status_code=200, headers=None, media_type=None, background=None))]
    fn new(
        py: Python<'_>,
        content: Py<PyAny>,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: Option<String>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<PyClassInitializer<Self>> {
        let parent = Response::build(py, None, status_code, headers, media_type, background)?;
        Ok(PyClassInitializer::from(parent).add_subclass(StreamingResponse { content }))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        _scope: Py<PyAny>,
        _receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let parent = self_.as_super();
        let status_code = parent.status_code;
        let headers = parent.headers.clone();
        let background = parent
            .background
            .as_ref()
            .map(|background| background.clone_ref(py));
        let content = self_.content.clone_ref(py);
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
                let content = content.bind(py);
                match content.call_method0("__aiter__") {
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
                    let next_result = Python::attach(|py| -> PyResult<Py<PyAny>> {
                        Ok(async_iter.bind(py).call_method0("__anext__")?.unbind())
                    });
                    let next_result = match next_result {
                        Ok(awaitable) => await_python_awaitable(awaitable).await,
                        Err(err) => Err(err),
                    };
                    match next_result {
                        Ok(chunk) => {
                            let bytes = Python::attach(|py| encode_stream_chunk(chunk.bind(py)))?;
                            let body_message = Python::attach(|py| {
                                build_send_message(py, |message| {
                                    message.set_item("type", "http.response.body")?;
                                    message.set_item("body", PyBytes::new(py, &bytes))?;
                                    message.set_item("more_body", true)?;
                                    Ok(())
                                })
                            })?;
                            send_python_message(&send, body_message).await?;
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
                        .map(|item| item.and_then(|item| encode_stream_chunk(&item)))
                        .collect()
                })?;
                for chunk in chunks {
                    let body_message = Python::attach(|py| {
                        build_send_message(py, |message| {
                            message.set_item("type", "http.response.body")?;
                            message.set_item("body", PyBytes::new(py, &chunk))?;
                            message.set_item("more_body", true)?;
                            Ok(())
                        })
                    })?;
                    send_python_message(&send, body_message).await?;
                }
            }

            let final_message = Python::attach(|py| {
                build_send_message(py, |message| {
                    message.set_item("type", "http.response.body")?;
                    message.set_item("body", PyBytes::new(py, b""))?;
                    message.set_item("more_body", false)?;
                    Ok(())
                })
            })?;
            send_python_message(&send, final_message).await?;
            run_background(background).await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

#[pyclass(extends = Response)]
pub struct FileResponse {
    path: String,
    filename: Option<String>,
}

#[pymethods]
impl FileResponse {
    #[new]
    #[pyo3(signature = (path, status_code=200, headers=None, media_type=None, filename=None, background=None))]
    fn new(
        py: Python<'_>,
        path: String,
        status_code: u16,
        headers: Option<Py<PyAny>>,
        media_type: Option<String>,
        filename: Option<String>,
        background: Option<Py<PyAny>>,
    ) -> PyResult<PyClassInitializer<Self>> {
        let body = fs::read(&path).map_err(|err| PyRuntimeError::new_err(err.to_string()))?;
        let media_type =
            media_type.unwrap_or(guess_media_type(py, filename.as_deref().unwrap_or(&path))?);
        let mut header_pairs = extract_headers(py, headers)?;
        if let Some(filename) = &filename {
            header_pairs.push((
                String::from("content-disposition"),
                format!("attachment; filename=\"{filename}\""),
            ));
        }
        let parent = Response::build(
            py,
            Some(PyBytes::new(py, &body).into_any().unbind()),
            status_code,
            Some(header_dict(py, &header_pairs)?),
            Some(media_type),
            background,
        )?;
        Ok(PyClassInitializer::from(parent).add_subclass(FileResponse { path, filename }))
    }

    #[getter]
    fn path(&self) -> &str {
        &self.path
    }

    #[getter]
    fn filename(&self) -> Option<String> {
        self.filename.clone()
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Response>()?;
    m.add_class::<JSONResponse>()?;
    m.add_class::<HTMLResponse>()?;
    m.add_class::<PlainTextResponse>()?;
    m.add_class::<RedirectResponse>()?;
    m.add_class::<StreamingResponse>()?;
    m.add_class::<FileResponse>()?;
    Ok(())
}
