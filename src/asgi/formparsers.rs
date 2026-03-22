use std::io;

use bytes::Bytes;
use futures_util::stream::unfold;
use indexmap::IndexMap;
use multer::Multipart;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyModule, PyString};

use crate::server::{await_python_awaitable, py_none};

const DEFAULT_MAX_FILES: usize = 1_000;
const DEFAULT_MAX_FIELDS: usize = 1_000;
const DEFAULT_MAX_BODY_SIZE: usize = 10_485_760;
const SPOOLED_FILE_MAX_SIZE: usize = 1_048_576;

fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn decode_query_component(raw: &[u8]) -> String {
    let replaced = raw
        .iter()
        .map(|&byte| if byte == b'+' { b' ' } else { byte })
        .collect::<Vec<_>>();
    let decoded = percent_encoding::percent_decode(&replaced).collect::<Vec<_>>();
    String::from_utf8_lossy(&decoded).into_owned()
}

fn py_string(py: Python<'_>, value: &str) -> Py<PyAny> {
    PyString::new(py, value).into_any().unbind()
}

fn header_value(py: Python<'_>, headers: &Py<PyAny>, key: &str) -> PyResult<Option<String>> {
    let headers = headers.bind(py);

    if let Ok(items) = headers.call_method0("items") {
        for item in items.try_iter()? {
            let (name, value): (String, String) = item?.extract()?;
            if name.eq_ignore_ascii_case(key) {
                return Ok(Some(value));
            }
        }
    }

    for candidate in [key, "Content-Type", "CONTENT-TYPE"] {
        if let Ok(value) = headers.call_method1("get", (candidate,)) {
            if !value.is_none() {
                return value.extract().map(Some);
            }
        }
    }

    Ok(None)
}

#[derive(Debug)]
enum FormContentType {
    Multipart { boundary: String, charset: String },
    UrlEncoded,
    Unsupported,
}

fn parse_form_content_type(value: Option<&str>) -> PyResult<FormContentType> {
    let Some(value) = value else {
        return Ok(FormContentType::Unsupported);
    };

    let mut media_type = None;
    let mut boundary = None;
    let mut charset = String::from("utf-8");

    for (index, segment) in value.split(';').enumerate() {
        let segment = segment.trim();
        if index == 0 {
            media_type = Some(segment.to_ascii_lowercase());
            continue;
        }

        let Some((name, value)) = segment.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if name.trim().eq_ignore_ascii_case("boundary") && !value.is_empty() {
            boundary = Some(value.to_owned());
        } else if name.trim().eq_ignore_ascii_case("charset") && !value.is_empty() {
            value.clone_into(&mut charset);
        }
    }

    match media_type.as_deref() {
        Some("multipart/form-data") => {
            let boundary = boundary.ok_or_else(|| {
                PyRuntimeError::new_err("Missing boundary in multipart/form-data")
            })?;
            Ok(FormContentType::Multipart { boundary, charset })
        }
        Some("application/x-www-form-urlencoded") => Ok(FormContentType::UrlEncoded),
        _ => Ok(FormContentType::Unsupported),
    }
}

struct ReceiveEvent {
    body: Bytes,
    more_body: bool,
}

async fn receive_http_event(receive: &Py<PyAny>) -> PyResult<ReceiveEvent> {
    let message = await_python_awaitable(Python::attach(|py| {
        Ok::<Py<PyAny>, PyErr>(receive.bind(py).call0()?.unbind())
    })?)
    .await?;

    Python::attach(|py| {
        let message = message.bind(py).cast_exact::<PyDict>()?;
        let message_type = match message.get_item("type")? {
            Some(value) => value.extract::<String>()?,
            None => String::new(),
        };

        match message_type.as_str() {
            "http.request" => {
                let body = match message.get_item("body")? {
                    Some(value) => value.extract::<Vec<u8>>()?,
                    None => Vec::new(),
                };
                let more_body = match message.get_item("more_body")? {
                    Some(value) => value.extract::<bool>()?,
                    None => false,
                };
                Ok(ReceiveEvent {
                    body: Bytes::from(body),
                    more_body,
                })
            }
            "http.disconnect" => Err(PyRuntimeError::new_err("Client disconnected")),
            other => Err(PyRuntimeError::new_err(format!(
                "Unexpected ASGI message type: {other}"
            ))),
        }
    })
}

fn body_limit_error(max_body_size: usize) -> PyErr {
    PyValueError::new_err(format!(
        "Request body exceeds maximum allowed size of {max_body_size} bytes"
    ))
}

async fn collect_body(receive: Py<PyAny>, max_body_size: usize) -> PyResult<Bytes> {
    let mut body = Vec::new();
    loop {
        let event = receive_http_event(&receive).await?;
        let next_len = body
            .len()
            .checked_add(event.body.len())
            .ok_or_else(|| body_limit_error(max_body_size))?;
        if next_len > max_body_size {
            return Err(body_limit_error(max_body_size));
        }
        body.extend_from_slice(&event.body);
        if !event.more_body {
            return Ok(Bytes::from(body));
        }
    }
}

fn body_stream(
    receive: Py<PyAny>,
) -> impl futures_util::stream::Stream<Item = Result<Bytes, io::Error>> {
    unfold((receive, false), |(receive, done)| async move {
        if done {
            return None;
        }

        loop {
            match receive_http_event(&receive).await {
                Ok(event) => {
                    let next_done = !event.more_body;
                    if event.body.is_empty() {
                        if next_done {
                            return None;
                        }
                        continue;
                    }
                    return Some((Ok(event.body), (receive, next_done)));
                }
                Err(err) => {
                    let io_err = io::Error::other(err.to_string());
                    return Some((Err(io_err), (receive, true)));
                }
            }
        }
    })
}

fn field_headers_to_dict(py: Python<'_>, headers: &http::HeaderMap) -> PyResult<Py<PyAny>> {
    let result = PyDict::new(py);
    for (name, value) in headers {
        result.set_item(
            name.as_str().to_ascii_lowercase(),
            decode_latin1(value.as_bytes()),
        )?;
    }
    Ok(result.into_any().unbind())
}

async fn upload_from_multipart_field(field: &mut multer::Field<'_>) -> PyResult<Py<PyAny>> {
    let filename = field.file_name().map(ToOwned::to_owned);
    let headers = Python::attach(|py| field_headers_to_dict(py, field.headers()))?;
    let (upload, file_obj) = Python::attach(|py| -> PyResult<(Py<PyAny>, Py<PyAny>)> {
        let tempfile = py.import("tempfile")?;
        let tempfile_kwargs = PyDict::new(py);
        tempfile_kwargs.set_item("max_size", SPOOLED_FILE_MAX_SIZE)?;
        let file_obj = tempfile
            .getattr("SpooledTemporaryFile")?
            .call((), Some(&tempfile_kwargs))?
            .unbind();

        let kwargs = PyDict::new(py);
        kwargs.set_item("size", 0)?;
        kwargs.set_item("headers", headers.bind(py))?;
        if let Some(name) = filename.as_deref() {
            kwargs.set_item("filename", name)?;
        }

        let fasterapi = py.import("_fasterapi")?;
        let upload = fasterapi
            .getattr("UploadFile")?
            .call((file_obj.bind(py),), Some(&kwargs))?
            .unbind();
        Ok((upload, file_obj))
    })?;

    let mut size = 0usize;
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|err| PyRuntimeError::new_err(err.to_string()))?
    {
        size += chunk.len();
        Python::attach(|py| {
            file_obj
                .bind(py)
                .call_method1("write", (PyBytes::new(py, chunk.as_ref()),))?;
            Ok::<(), PyErr>(())
        })?;
    }

    Python::attach(|py| {
        file_obj.bind(py).call_method1("seek", (0,))?;
        upload.bind(py).setattr("size", size)?;
        Ok::<(), PyErr>(())
    })?;

    Ok(upload)
}

struct FormParser {
    body: Bytes,
}

impl FormParser {
    fn new(body: Bytes) -> Self {
        Self { body }
    }

    fn parse(&self, py: Python<'_>) -> Vec<(String, Py<PyAny>)> {
        let mut items = Vec::new();
        for segment in self.body.split(|byte| *byte == b'&') {
            if segment.is_empty() {
                continue;
            }
            let (name, value) = match segment.iter().position(|byte| *byte == b'=') {
                Some(index) => (
                    decode_query_component(&segment[..index]),
                    decode_query_component(&segment[index + 1..]),
                ),
                None => (decode_query_component(segment), String::new()),
            };
            items.push((name, py_string(py, &value)));
        }
        items
    }
}

struct MultiPartParser {
    receive: Py<PyAny>,
    boundary: String,
    default_charset: String,
    max_files: usize,
    max_fields: usize,
}

impl MultiPartParser {
    fn new(
        receive: Py<PyAny>,
        boundary: String,
        default_charset: String,
        max_files: usize,
        max_fields: usize,
    ) -> Self {
        Self {
            receive,
            boundary,
            default_charset,
            max_files,
            max_fields,
        }
    }

    async fn parse(self) -> PyResult<Vec<(String, Py<PyAny>)>> {
        let mut multipart = Multipart::new(body_stream(self.receive), self.boundary);
        let mut items = Vec::new();
        let mut file_count = 0usize;
        let mut field_count = 0usize;

        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|err| PyRuntimeError::new_err(err.to_string()))?
        {
            let field_name = field
                .name()
                .map(ToOwned::to_owned)
                .ok_or_else(|| PyRuntimeError::new_err("Multipart field is missing a name"))?;

            if field.file_name().is_some() {
                file_count += 1;
                if file_count > self.max_files {
                    return Err(PyRuntimeError::new_err(format!(
                        "Too many files. Maximum number of files is {}.",
                        self.max_files
                    )));
                }
                let upload = upload_from_multipart_field(&mut field).await?;
                items.push((field_name, upload));
            } else {
                field_count += 1;
                if field_count > self.max_fields {
                    return Err(PyRuntimeError::new_err(format!(
                        "Too many fields. Maximum number of fields is {}.",
                        self.max_fields
                    )));
                }
                let value = field
                    .text_with_charset(&self.default_charset)
                    .await
                    .map_err(|err| PyRuntimeError::new_err(err.to_string()))?;
                let value = Python::attach(|py| py_string(py, &value));
                items.push((field_name, value));
            }
        }

        Ok(items)
    }
}

#[pyclass]
pub struct FormData {
    fields: Vec<(String, Py<PyAny>)>,
}

impl FormData {
    fn new(fields: Vec<(String, Py<PyAny>)>) -> Self {
        Self { fields }
    }

    fn unique_fields(&self, py: Python<'_>) -> IndexMap<String, Py<PyAny>> {
        let mut unique = IndexMap::new();
        for (key, value) in &self.fields {
            unique.insert(key.clone(), value.clone_ref(py));
        }
        unique
    }
}

#[pymethods]
impl FormData {
    fn __getitem__(&self, py: Python<'_>, key: &str) -> Option<Py<PyAny>> {
        self.fields
            .iter()
            .rev()
            .find_map(|(name, value)| (name == key).then(|| value.clone_ref(py)))
    }

    fn getlist(&self, py: Python<'_>, key: &str) -> Vec<Py<PyAny>> {
        self.fields
            .iter()
            .filter(|(name, _)| name == key)
            .map(|(_, value)| value.clone_ref(py))
            .collect()
    }

    fn keys(&self, py: Python<'_>) -> Vec<String> {
        self.unique_fields(py).into_keys().collect()
    }

    fn values(&self, py: Python<'_>) -> Vec<Py<PyAny>> {
        self.unique_fields(py).into_values().collect()
    }

    fn items(&self, py: Python<'_>) -> Vec<(String, Py<PyAny>)> {
        self.unique_fields(py).into_iter().collect()
    }

    fn multi_items(&self, py: Python<'_>) -> Vec<(String, Py<PyAny>)> {
        self.fields
            .iter()
            .map(|(name, value)| (name.clone(), value.clone_ref(py)))
            .collect()
    }

    fn __len__(&self, py: Python<'_>) -> usize {
        self.unique_fields(py).len()
    }

    fn close<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let values = self
            .fields
            .iter()
            .map(|(_, value)| value.clone_ref(py))
            .collect::<Vec<_>>();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| {
                for value in &values {
                    let value = value.bind(py);
                    if value.hasattr("close")? {
                        value.call_method0("close")?;
                    }
                }
                Ok(py_none(py))
            })
        })
    }
}

#[pyfunction]
#[pyo3(signature = (headers, receive, max_files=None, max_fields=None, max_body_size=None))]
fn parse_form_data(
    py: Python<'_>,
    headers: Py<PyAny>,
    receive: Py<PyAny>,
    max_files: Option<usize>,
    max_fields: Option<usize>,
    max_body_size: Option<usize>,
) -> PyResult<Bound<'_, PyAny>> {
    let content_type = header_value(py, &headers, "content-type")?;
    let content_type = parse_form_content_type(content_type.as_deref())?;
    let max_files = max_files.unwrap_or(DEFAULT_MAX_FILES);
    let max_fields = max_fields.unwrap_or(DEFAULT_MAX_FIELDS);
    let max_body_size = max_body_size.unwrap_or(DEFAULT_MAX_BODY_SIZE);

    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        let fields = match content_type {
            FormContentType::Multipart { boundary, charset } => {
                MultiPartParser::new(receive, boundary, charset, max_files, max_fields)
                    .parse()
                    .await?
            }
            FormContentType::UrlEncoded => {
                let body = collect_body(receive, max_body_size).await?;
                Python::attach(|py| {
                    Ok::<Vec<(String, Py<PyAny>)>, PyErr>(FormParser::new(body).parse(py))
                })?
            }
            FormContentType::Unsupported => Vec::new(),
        };

        Python::attach(|py| Ok(Py::new(py, FormData::new(fields))?.into_any()))
    })
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<FormData>()?;
    m.add_function(wrap_pyfunction!(parse_form_data, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{make_async_queue_endpoints, queue_put_nowait, run_in_event_loop};
    use pyo3::types::{PyBytes, PyDict, PyModule, PyTuple};

    fn parse_form_result(
        header_value: &str,
        chunks: Vec<(&[u8], bool)>,
        max_files: Option<usize>,
        max_fields: Option<usize>,
        max_body_size: Option<usize>,
    ) -> PyResult<Py<PyAny>> {
        Python::initialize();
        Python::attach(|py| {
            let module = PyModule::new(py, "formparsers_test").unwrap();
            register(&module).unwrap();

            let headers = PyDict::new(py);
            headers.set_item("content-type", header_value).unwrap();
            let (receive_queue, _, receive, _) = make_async_queue_endpoints(py).unwrap();
            for (body, more_body) in chunks {
                let message = PyDict::new(py);
                message.set_item("type", "http.request").unwrap();
                message.set_item("body", PyBytes::new(py, body)).unwrap();
                message.set_item("more_body", more_body).unwrap();
                queue_put_nowait(&receive_queue, message.into_any().unbind()).unwrap();
            }

            let callable = module.getattr("parse_form_data").unwrap();
            let args = PyTuple::new(py, [headers.into_any().unbind(), receive]).unwrap();
            let kwargs = PyDict::new(py);
            if let Some(max_files) = max_files {
                kwargs.set_item("max_files", max_files).unwrap();
            }
            if let Some(max_fields) = max_fields {
                kwargs.set_item("max_fields", max_fields).unwrap();
            }
            if let Some(max_body_size) = max_body_size {
                kwargs.set_item("max_body_size", max_body_size).unwrap();
            }
            run_in_event_loop(py, callable, args, kwargs)
        })
    }

    fn parse_form_object(
        header_value: &str,
        chunks: Vec<(&[u8], bool)>,
        max_files: Option<usize>,
        max_fields: Option<usize>,
        max_body_size: Option<usize>,
    ) -> Py<PyAny> {
        parse_form_result(header_value, chunks, max_files, max_fields, max_body_size).unwrap()
    }

    fn as_form_data<'py>(form: &'py Bound<'py, PyAny>) -> PyRef<'py, FormData> {
        form.cast::<FormData>().unwrap().borrow()
    }

    fn urlencoded_body_of_size(size: usize) -> Vec<u8> {
        let mut body = b"field=".to_vec();
        assert!(size >= body.len());
        body.resize(size, b'a');
        body
    }

    fn assert_body_limit_error(err: &PyErr, max_body_size: usize) {
        Python::attach(|py| {
            assert_eq!(err.get_type(py).name().unwrap(), "ValueError");
        });
        assert!(err.to_string().contains(&format!(
            "Request body exceeds maximum allowed size of {max_body_size} bytes"
        )));
    }

    #[test]
    fn test_content_type_detection_multipart_with_charset() {
        let parsed = parse_form_content_type(Some(
            "multipart/form-data; boundary=abc123; charset=latin-1",
        ))
        .unwrap();
        match parsed {
            FormContentType::Multipart { boundary, charset } => {
                assert_eq!(boundary, "abc123");
                assert_eq!(charset, "latin-1");
            }
            _ => panic!("expected multipart content type"),
        }
    }

    #[test]
    fn test_content_type_detection_missing_boundary_errors() {
        let err = parse_form_content_type(Some("multipart/form-data")).unwrap_err();
        assert!(err.to_string().contains("Missing boundary"));
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_form_data_accessors_follow_multidict_semantics() {
        Python::initialize();
        Python::attach(|py| {
            let form = FormData::new(vec![
                ("name".to_owned(), py_string(py, "first")),
                ("name".to_owned(), py_string(py, "second")),
                ("other".to_owned(), py_string(py, "value")),
            ]);

            assert_eq!(form.__len__(py), 2);
            assert_eq!(form.keys(py), vec!["name", "other"]);

            let current = form.__getitem__(py, "name").unwrap();
            assert_eq!(current.bind(py).extract::<String>().unwrap(), "second");

            let list = form.getlist(py, "name");
            let values = list
                .iter()
                .map(|value| value.bind(py).extract::<String>().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(values, vec!["first", "second"]);

            let items = form
                .items(py)
                .into_iter()
                .map(|(key, value)| (key, value.bind(py).extract::<String>().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(
                items,
                vec![
                    ("name".to_owned(), "second".to_owned()),
                    ("other".to_owned(), "value".to_owned())
                ]
            );

            let multi_items = form
                .multi_items(py)
                .into_iter()
                .map(|(key, value)| (key, value.bind(py).extract::<String>().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(
                multi_items,
                vec![
                    ("name".to_owned(), "first".to_owned()),
                    ("name".to_owned(), "second".to_owned()),
                    ("other".to_owned(), "value".to_owned()),
                ]
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form() {
        let form = parse_form_object(
            "application/x-www-form-urlencoded",
            vec![(b"name=alice&tag=one&tag=two", false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(form.__len__(py), 2);
            assert_eq!(
                form.__getitem__(py, "name")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap(),
                "alice"
            );
            let tags = form
                .getlist(py, "tag")
                .into_iter()
                .map(|value| value.bind(py).extract::<String>().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(tags, vec!["one", "two"]);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form_across_multiple_receive_messages() {
        let form = parse_form_object(
            "application/x-www-form-urlencoded; charset=utf-8",
            vec![(b"title=hello+", true), (b"world&empty=", false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(
                form.__getitem__(py, "title")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap(),
                "hello world"
            );
            assert_eq!(
                form.__getitem__(py, "empty")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap(),
                ""
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form_body_limit_allows_exact_default_limit() {
        let body = urlencoded_body_of_size(DEFAULT_MAX_BODY_SIZE);
        let form = parse_form_object(
            "application/x-www-form-urlencoded",
            vec![(body.as_slice(), false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(
                form.__getitem__(py, "field")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap()
                    .len(),
                DEFAULT_MAX_BODY_SIZE - b"field=".len()
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form_body_limit_rejects_default_limit_overflow() {
        let body = urlencoded_body_of_size(DEFAULT_MAX_BODY_SIZE + 1);
        let err = parse_form_result(
            "application/x-www-form-urlencoded",
            vec![(body.as_slice(), false)],
            None,
            None,
            None,
        )
        .unwrap_err();

        assert_body_limit_error(&err, DEFAULT_MAX_BODY_SIZE);
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form_body_limit_allows_multi_chunk_total_at_limit() {
        let max_body_size = 32usize;
        let body = urlencoded_body_of_size(max_body_size);
        let split_at = 10usize;
        let form = parse_form_object(
            "application/x-www-form-urlencoded",
            vec![(&body[..split_at], true), (&body[split_at..], false)],
            None,
            None,
            Some(max_body_size),
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(
                form.__getitem__(py, "field")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap()
                    .len(),
                max_body_size - b"field=".len()
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_urlencoded_form_body_limit_rejects_multi_chunk_total_over_limit() {
        let max_body_size = 32usize;
        let body = urlencoded_body_of_size(max_body_size + 1);
        let err = parse_form_result(
            "application/x-www-form-urlencoded",
            vec![(&body[..10], true), (&body[10..], false)],
            None,
            None,
            Some(max_body_size),
        )
        .unwrap_err();

        assert_body_limit_error(&err, max_body_size);
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_multipart_text_fields() {
        let boundary = "X-BOUNDARY";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"field1\"\r\n\r\nalpha\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"field2\"\r\n\r\nbeta\r\n--{boundary}--\r\n"
        );
        let form = parse_form_object(
            &format!("multipart/form-data; boundary={boundary}"),
            vec![(body.as_bytes(), false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(
                form.__getitem__(py, "field1")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap(),
                "alpha"
            );
            assert_eq!(
                form.__getitem__(py, "field2")
                    .unwrap()
                    .bind(py)
                    .extract::<String>()
                    .unwrap(),
                "beta"
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_multipart_file_upload() {
        let boundary = "FILE-BOUNDARY";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"hello.txt\"\r\nContent-Type: text/plain\r\n\r\nhello world\r\n--{boundary}--\r\n"
        );
        let form = parse_form_object(
            &format!("multipart/form-data; boundary={boundary}"),
            vec![(body.as_bytes(), false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            let upload = form.__getitem__(py, "upload").unwrap();
            let upload = upload.bind(py);
            assert_eq!(
                upload
                    .getattr("filename")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "hello.txt"
            );
            assert_eq!(
                upload.getattr("size").unwrap().extract::<usize>().unwrap(),
                11
            );
            let content = upload
                .call_method1("read", (-1,))
                .unwrap()
                .cast::<PyBytes>()
                .unwrap()
                .as_bytes()
                .to_vec();
            assert_eq!(content, b"hello world");
            assert_eq!(
                upload
                    .getattr("content_type")
                    .unwrap()
                    .extract::<Option<String>>()
                    .unwrap(),
                Some("text/plain".to_owned())
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_form_data_close_closes_uploaded_files() {
        let boundary = "CLOSE-BOUNDARY";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"close.txt\"\r\nContent-Type: text/plain\r\n\r\nbye\r\n--{boundary}--\r\n"
        );
        let form = parse_form_object(
            &format!("multipart/form-data; boundary={boundary}"),
            vec![(body.as_bytes(), false)],
            None,
            None,
            None,
        );

        Python::attach(|py| {
            run_in_event_loop(
                py,
                form.bind(py).getattr("close").unwrap(),
                PyTuple::empty(py),
                PyDict::new(py),
            )
            .unwrap();
        });

        Python::attach(|py| {
            let form_ref = as_form_data(form.bind(py));
            let upload = form_ref.__getitem__(py, "upload").unwrap();
            let closed = upload
                .bind(py)
                .getattr("file")
                .unwrap()
                .getattr("closed")
                .unwrap()
                .extract::<bool>()
                .unwrap();
            assert!(closed);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_form_data_unsupported_content_type_returns_empty_form() {
        let form = parse_form_object("application/json", vec![(b"{}", false)], None, None, None);

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(form.__len__(py), 0);
            assert!(form.__getitem__(py, "missing").is_none());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_form_data_unsupported_content_type_ignores_body_limit() {
        let body = b"{\"large\":true}".repeat(4);
        let form = parse_form_object(
            "application/json",
            vec![(body.as_slice(), false)],
            None,
            None,
            Some(1),
        );

        Python::attach(|py| {
            let form = as_form_data(form.bind(py));
            assert_eq!(form.__len__(py), 0);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_parse_multipart_enforces_file_limit() {
        let boundary = "LIMIT-BOUNDARY";
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file1\"; filename=\"one.txt\"\r\n\r\n1\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file2\"; filename=\"two.txt\"\r\n\r\n2\r\n--{boundary}--\r\n"
        );

        let err = parse_form_result(
            &format!("multipart/form-data; boundary={boundary}"),
            vec![(body.as_bytes(), false)],
            Some(1),
            None,
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("Too many files"));
    }
}
