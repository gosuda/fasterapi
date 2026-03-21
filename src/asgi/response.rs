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

#[cfg(test)]
mod tests {
    use super::*;

    // ── Helper ──────────────────────────────────────────────────────────

    fn find_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn has_header(headers: &[(String, String)], name: &str) -> bool {
        headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    // ── ensure_default_headers: content-length logic ────────────────────

    #[test]
    fn test_default_headers_adds_content_length() {
        let headers = ensure_default_headers(vec![], b"hello", 200, None);
        assert_eq!(find_header(&headers, "content-length"), Some("5"));
    }

    #[test]
    fn test_default_headers_empty_body_content_length_zero() {
        let headers = ensure_default_headers(vec![], b"", 200, None);
        assert_eq!(find_header(&headers, "content-length"), Some("0"));
    }

    #[test]
    fn test_default_headers_no_content_length_for_204() {
        let headers = ensure_default_headers(vec![], b"", 204, None);
        assert!(!has_header(&headers, "content-length"));
    }

    #[test]
    fn test_default_headers_no_content_length_for_304() {
        let headers = ensure_default_headers(vec![], b"", 304, None);
        assert!(!has_header(&headers, "content-length"));
    }

    #[test]
    fn test_default_headers_no_content_length_for_1xx() {
        let headers = ensure_default_headers(vec![], b"", 100, None);
        assert!(!has_header(&headers, "content-length"));
    }

    #[test]
    fn test_default_headers_no_content_length_for_199() {
        let headers = ensure_default_headers(vec![], b"", 199, None);
        assert!(!has_header(&headers, "content-length"));
    }

    #[test]
    fn test_default_headers_preserves_existing_content_length() {
        let input = vec![(String::from("content-length"), String::from("999"))];
        let headers = ensure_default_headers(input, b"hello", 200, None);
        assert_eq!(find_header(&headers, "content-length"), Some("999"));
        // Should not have duplicated the header
        let count = headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn test_default_headers_case_insensitive_content_length() {
        let input = vec![(String::from("Content-Length"), String::from("10"))];
        let headers = ensure_default_headers(input, b"hello", 200, None);
        // Original preserved, no duplicate added
        let count = headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("content-length"))
            .count();
        assert_eq!(count, 1);
        assert_eq!(find_header(&headers, "Content-Length"), Some("10"));
    }

    // ── ensure_default_headers: content-type logic ──────────────────────

    #[test]
    fn test_default_headers_adds_content_type() {
        let headers = ensure_default_headers(vec![], b"", 200, Some("application/json"));
        assert_eq!(
            find_header(&headers, "content-type"),
            Some("application/json")
        );
    }

    #[test]
    fn test_default_headers_no_media_type_no_content_type() {
        let headers = ensure_default_headers(vec![], b"", 200, None);
        assert!(!has_header(&headers, "content-type"));
    }

    #[test]
    fn test_default_headers_preserves_existing_content_type() {
        let input = vec![(String::from("content-type"), String::from("text/xml"))];
        let headers = ensure_default_headers(input, b"", 200, Some("application/json"));
        assert_eq!(find_header(&headers, "content-type"), Some("text/xml"));
    }

    #[test]
    fn test_default_headers_case_insensitive_content_type() {
        let input = vec![(String::from("Content-Type"), String::from("text/xml"))];
        let headers = ensure_default_headers(input, b"", 200, Some("application/json"));
        let count = headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .count();
        assert_eq!(count, 1);
        assert_eq!(find_header(&headers, "Content-Type"), Some("text/xml"));
    }

    // ── ensure_default_headers: combined behavior ───────────────────────

    #[test]
    fn test_default_headers_adds_both() {
        let headers = ensure_default_headers(vec![], b"hi", 200, Some("text/html"));
        assert_eq!(find_header(&headers, "content-length"), Some("2"));
        assert_eq!(find_header(&headers, "content-type"), Some("text/html"));
    }

    #[test]
    fn test_default_headers_preserves_custom_headers() {
        let input = vec![(String::from("x-custom"), String::from("foo"))];
        let headers = ensure_default_headers(input, b"body", 200, Some("text/plain"));
        assert_eq!(find_header(&headers, "x-custom"), Some("foo"));
        assert_eq!(find_header(&headers, "content-length"), Some("4"));
        assert_eq!(find_header(&headers, "content-type"), Some("text/plain"));
    }

    #[test]
    fn test_default_headers_204_still_adds_content_type() {
        // 204 skips content-length but NOT content-type
        let headers = ensure_default_headers(vec![], b"", 204, Some("application/json"));
        assert!(!has_header(&headers, "content-length"));
        assert_eq!(
            find_header(&headers, "content-type"),
            Some("application/json")
        );
    }

    #[test]
    fn test_default_headers_large_body_length() {
        let body = vec![0u8; 100_000];
        let headers = ensure_default_headers(vec![], &body, 200, None);
        assert_eq!(find_header(&headers, "content-length"), Some("100000"));
    }

    #[test]
    fn test_default_headers_status_101_no_content_length() {
        let headers = ensure_default_headers(vec![], b"", 101, None);
        assert!(!has_header(&headers, "content-length"));
    }

    #[test]
    fn test_default_headers_status_200_empty_body_zero() {
        let headers = ensure_default_headers(vec![], b"", 200, None);
        assert_eq!(find_header(&headers, "content-length"), Some("0"));
    }

    #[test]
    fn test_default_headers_status_301_adds_content_length() {
        let headers = ensure_default_headers(vec![], b"moved", 301, None);
        assert_eq!(find_header(&headers, "content-length"), Some("5"));
    }

    #[test]
    fn test_default_headers_multiple_custom_preserved() {
        let input = vec![
            (String::from("x-a"), String::from("1")),
            (String::from("x-b"), String::from("2")),
            (String::from("x-c"), String::from("3")),
        ];
        let headers = ensure_default_headers(input, b"hi", 200, Some("text/plain"));
        assert_eq!(find_header(&headers, "x-a"), Some("1"));
        assert_eq!(find_header(&headers, "x-b"), Some("2"));
        assert_eq!(find_header(&headers, "x-c"), Some("3"));
        assert_eq!(find_header(&headers, "content-length"), Some("2"));
        assert_eq!(find_header(&headers, "content-type"), Some("text/plain"));
    }

    #[test]
    fn test_default_headers_status_304_no_content_length() {
        let headers = ensure_default_headers(vec![], b"body", 304, None);
        assert!(!has_header(&headers, "content-length"));
    }

    // ── Response construction (Python-backed) ───────────────────────────

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_default_status_code() {
        Python::attach(|py| {
            let resp = Response::new(py, None, 200, None, None, None)?;
            assert_eq!(resp.status_code, 200);
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_custom_status_code() {
        Python::attach(|py| {
            let resp = Response::new(py, None, 404, None, None, None)?;
            assert_eq!(resp.status_code, 404);
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_string_content() {
        Python::attach(|py| {
            let content = "hello".into_pyobject(py)?.into_any().unbind();
            let resp = Response::new(py, Some(content), 200, None, None, None)?;
            assert_eq!(resp.body, b"hello");
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_bytes_content() {
        Python::attach(|py| {
            let content = PyBytes::new(py, b"binary").into_any().unbind();
            let resp = Response::new(py, Some(content), 200, None, None, None)?;
            assert_eq!(resp.body, b"binary");
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_none_content_empty_body() {
        Python::attach(|py| {
            let resp = Response::new(py, None, 200, None, None, None)?;
            assert!(resp.body.is_empty());
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_with_media_type() {
        Python::attach(|py| {
            let resp = Response::new(py, None, 200, None, Some(String::from("text/plain")), None)?;
            assert_eq!(resp.media_type.as_deref(), Some("text/plain"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_with_custom_headers() {
        Python::attach(|py| {
            let dict = PyDict::new(py);
            dict.set_item("x-custom", "value")?;
            let resp = Response::new(py, None, 200, Some(dict.into_any().unbind()), None, None)?;
            assert!(
                resp.headers
                    .iter()
                    .any(|(k, v)| k == "x-custom" && v == "value")
            );
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_content_length_in_headers() {
        Python::attach(|py| {
            let content = "hello".into_pyobject(py)?.into_any().unbind();
            let resp = Response::new(py, Some(content), 200, None, None, None)?;
            let cl = resp
                .headers
                .iter()
                .find(|(k, _)| k == "content-length")
                .map(|(_, v)| v.as_str());
            assert_eq!(cl, Some("5"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_response_repr() {
        Python::attach(|py| {
            let resp = Response::new(py, None, 200, None, None, None)?;
            assert_eq!(resp.__repr__(), "Response(status_code=200)");
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_json_response_default_media_type() {
        Python::attach(|py| {
            let content = PyDict::new(py);
            content.set_item("key", "value")?;
            let (_json_resp, base) =
                JSONResponse::new(py, content.into_any().unbind(), 200, None, None, None)?;
            assert_eq!(base.media_type.as_deref(), Some("application/json"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_json_response_custom_media_type() {
        Python::attach(|py| {
            let content = PyDict::new(py);
            let (_json_resp, base) = JSONResponse::new(
                py,
                content.into_any().unbind(),
                200,
                None,
                Some(String::from("application/vnd.api+json")),
                None,
            )?;
            assert_eq!(base.media_type.as_deref(), Some("application/vnd.api+json"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_json_response_serializes_content() {
        Python::attach(|py| {
            let content = PyDict::new(py);
            content.set_item("msg", "hello")?;
            let (_json_resp, base) =
                JSONResponse::new(py, content.into_any().unbind(), 200, None, None, None)?;
            // Body should be compact JSON: {"msg":"hello"}
            let body_str = String::from_utf8_lossy(&base.body);
            assert!(body_str.contains("\"msg\""));
            assert!(body_str.contains("\"hello\""));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_html_response_media_type() {
        Python::attach(|py| {
            let (_html, base) = HTMLResponse::new(py, None, 200, None, None)?;
            assert_eq!(base.media_type.as_deref(), Some("text/html; charset=utf-8"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_plain_text_response_media_type() {
        Python::attach(|py| {
            let (_plain, base) = PlainTextResponse::new(py, None, 200, None, None)?;
            assert_eq!(
                base.media_type.as_deref(),
                Some("text/plain; charset=utf-8")
            );
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_redirect_response_default_status_307() {
        Python::attach(|py| {
            let url = "/new".into_pyobject(py)?.into_any().unbind();
            let (_redir, base) = RedirectResponse::new(py, url, 307, None, None)?;
            assert_eq!(base.status_code, 307);
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_redirect_response_location_header() {
        Python::attach(|py| {
            let url = "/new-path".into_pyobject(py)?.into_any().unbind();
            let (_redir, base) = RedirectResponse::new(py, url, 307, None, None)?;
            let location = base
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                .map(|(_, v)| v.as_str());
            assert_eq!(location, Some("/new-path"));
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_redirect_response_custom_status_301() {
        Python::attach(|py| {
            let url = "/moved".into_pyobject(py)?.into_any().unbind();
            let (_redir, base) = RedirectResponse::new(py, url, 301, None, None)?;
            assert_eq!(base.status_code, 301);
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_html_response_with_content() {
        Python::attach(|py| {
            let content = "<h1>Hello</h1>".into_pyobject(py)?.into_any().unbind();
            let (_html, base) = HTMLResponse::new(py, Some(content), 200, None, None)?;
            assert_eq!(base.body, b"<h1>Hello</h1>");
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_plain_text_response_with_content() {
        Python::attach(|py| {
            let content = "plain text".into_pyobject(py)?.into_any().unbind();
            let (_plain, base) = PlainTextResponse::new(py, Some(content), 200, None, None)?;
            assert_eq!(base.body, b"plain text");
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }
}
