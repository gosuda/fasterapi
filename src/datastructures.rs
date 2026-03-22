use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

// ---------------------------------------------------------------------------
// UploadFile
// ---------------------------------------------------------------------------

/// A file uploaded as part of a multipart request.
///
/// Wraps a Python file-like object (typically `SpooledTemporaryFile` or
/// `BytesIO`) and delegates all I/O to it.
#[pyclass]
pub struct UploadFile {
    /// Original filename supplied by the client, if any.
    #[pyo3(get)]
    pub filename: Option<String>,
    /// Known size in bytes, updated on `write`.
    #[pyo3(get, set)]
    pub size: Option<usize>,
    /// Request headers associated with this part.
    #[pyo3(get)]
    pub headers: Py<PyAny>,
    /// Underlying file object (BytesIO, SpooledTemporaryFile, etc.).
    file: Py<PyAny>,
}

#[pymethods]
impl UploadFile {
    #[new]
    #[pyo3(signature = (file, *, size=None, filename=None, headers=None))]
    fn new(
        py: Python<'_>,
        file: Py<PyAny>,
        size: Option<usize>,
        filename: Option<String>,
        headers: Option<Py<PyAny>>,
    ) -> Self {
        Self {
            filename,
            size,
            headers: headers.unwrap_or_else(|| PyDict::new(py).into_any().unbind()),
            file,
        }
    }

    /// The content-type declared in the part headers, or `None`.
    #[getter]
    fn content_type(&self, py: Python<'_>) -> PyResult<Option<String>> {
        let headers = self.headers.bind(py);
        match headers.call_method1("get", ("content-type",)) {
            Ok(val) if !val.is_none() => val.extract().map(Some),
            _ => Ok(None),
        }
    }

    /// Return the underlying file object.
    #[getter]
    fn file(&self, py: Python<'_>) -> Py<PyAny> {
        self.file.clone_ref(py)
    }

    /// Read up to `size` bytes (default: all remaining).
    #[pyo3(signature = (size=-1))]
    fn read<'py>(&self, py: Python<'py>, size: i64) -> PyResult<Bound<'py, PyAny>> {
        self.file
            .call_method1(py, "read", (size,))
            .map(|o| o.into_bound(py))
    }

    /// Write `data` to the file and update `self.size`.
    fn write(&mut self, py: Python<'_>, data: Bound<'_, PyBytes>) -> PyResult<()> {
        let len = data.as_bytes().len();
        self.file.call_method1(py, "write", (data,))?;
        self.size = Some(self.size.unwrap_or(0) + len);
        Ok(())
    }

    /// Seek to `offset` in the file.
    fn seek(&self, py: Python<'_>, offset: i64) -> PyResult<()> {
        self.file.call_method1(py, "seek", (offset,))?;
        Ok(())
    }

    /// Close the underlying file.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        self.file.call_method0(py, "close")?;
        Ok(())
    }

    fn __repr__(&self) -> String {
        format!(
            "UploadFile(filename={:?}, size={:?})",
            self.filename, self.size,
        )
    }
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Mutable attribute bag backed by a Python `dict`.
///
/// Used as `app.state` to hold arbitrary per-application data.
#[pyclass]
pub struct State {
    inner: Py<PyDict>,
}

#[pymethods]
impl State {
    #[new]
    #[pyo3(signature = (state=None))]
    fn new(py: Python<'_>, state: Option<Bound<'_, PyDict>>) -> PyResult<Self> {
        let inner = match state {
            Some(d) => d.copy()?.unbind(),
            None => PyDict::new(py).unbind(),
        };
        Ok(Self { inner })
    }

    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        let dict = self.inner.bind(py);
        match dict.get_item(name)? {
            Some(val) => Ok(val.unbind()),
            None => Err(pyo3::exceptions::PyAttributeError::new_err(format!(
                "'State' object has no attribute '{name}'"
            ))),
        }
    }

    fn __setattr__(&self, py: Python<'_>, name: &str, value: Py<PyAny>) -> PyResult<()> {
        self.inner.bind(py).set_item(name, value)?;
        Ok(())
    }

    fn __delattr__(&self, py: Python<'_>, name: &str) -> PyResult<()> {
        let dict = self.inner.bind(py);
        if dict.contains(name)? {
            dict.del_item(name)?;
            Ok(())
        } else {
            Err(pyo3::exceptions::PyAttributeError::new_err(format!(
                "'State' object has no attribute '{name}'"
            )))
        }
    }

    fn __eq__(&self, py: Python<'_>, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        if let Ok(other_state) = other.cast_exact::<State>() {
            let other_ref = other_state.borrow();
            self.inner.bind(py).eq(other_ref.inner.bind(py))
        } else {
            Ok(false)
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let dict_repr = self.inner.bind(py).repr()?;
        Ok(format!("State({dict_repr})"))
    }
}

// ---------------------------------------------------------------------------
// URL
// ---------------------------------------------------------------------------

/// Immutable URL value object.
///
/// Wraps a URL string and exposes parsed components via Python's
/// `urllib.parse.urlsplit`.
#[pyclass(frozen, skip_from_py_object)]
#[derive(Clone)]
pub struct URL {
    url: String,
}

#[pymethods]
impl URL {
    #[new]
    #[pyo3(signature = (url=String::new()))]
    fn new(url: String) -> Self {
        Self { url }
    }

    /// Return the parsed `SplitResult` from `urllib.parse.urlsplit`.
    fn components<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let urlparse = py.import("urllib.parse")?;
        urlparse.call_method1("urlsplit", (&self.url,))
    }

    #[getter]
    fn scheme(&self, py: Python<'_>) -> PyResult<String> {
        self.components(py)?.getattr("scheme")?.extract()
    }

    #[getter]
    fn netloc(&self, py: Python<'_>) -> PyResult<String> {
        self.components(py)?.getattr("netloc")?.extract()
    }

    #[getter]
    fn path(&self, py: Python<'_>) -> PyResult<String> {
        self.components(py)?.getattr("path")?.extract()
    }

    #[getter]
    fn query(&self, py: Python<'_>) -> PyResult<String> {
        self.components(py)?.getattr("query")?.extract()
    }

    #[getter]
    fn fragment(&self, py: Python<'_>) -> PyResult<String> {
        self.components(py)?.getattr("fragment")?.extract()
    }

    #[getter]
    fn username(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.components(py)?.getattr("username")?.extract()
    }

    #[getter]
    fn password(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.components(py)?.getattr("password")?.extract()
    }

    #[getter]
    fn hostname(&self, py: Python<'_>) -> PyResult<Option<String>> {
        self.components(py)?.getattr("hostname")?.extract()
    }

    #[getter]
    fn port(&self, py: Python<'_>) -> PyResult<Option<u16>> {
        self.components(py)?.getattr("port")?.extract()
    }

    #[getter]
    fn is_secure(&self, py: Python<'_>) -> PyResult<bool> {
        let scheme = self.scheme(py)?;
        Ok(scheme == "https" || scheme == "wss")
    }

    fn __str__(&self) -> &str {
        &self.url
    }

    fn __repr__(&self) -> String {
        format!("URL('{}')", self.url)
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> PyResult<bool> {
        let other_str: String = other.str()?.extract()?;
        Ok(self.url == other_str)
    }
}

// ---------------------------------------------------------------------------
// DefaultPlaceholder
// ---------------------------------------------------------------------------

/// Sentinel used by FastAPI's dependency injection to distinguish between
/// "no default was provided" and "the default is `None`".
///
/// `bool(DefaultPlaceholder(...))` is always `False`.
#[pyclass(frozen)]
pub struct DefaultPlaceholder {
    #[pyo3(get)]
    pub value: Py<PyAny>,
}

#[pymethods]
impl DefaultPlaceholder {
    #[new]
    fn new(value: Py<PyAny>) -> Self {
        Self { value }
    }

    fn __bool__(&self) -> bool {
        false
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let val_repr = self.value.bind(py).repr()?;
        Ok(format!("DefaultPlaceholder(value={val_repr})"))
    }
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<UploadFile>()?;
    m.add_class::<State>()?;
    m.add_class::<URL>()?;
    m.add_class::<DefaultPlaceholder>()?;
    Ok(())
}

#[cfg(test)]
mod pure_tests {
    use super::URL;

    #[test]
    fn url_string_round_trips_without_python() {
        let url = URL::new("https://example.com/items?q=1".to_owned());
        assert_eq!(url.__str__(), "https://example.com/items?q=1");
    }

    #[test]
    fn url_repr_uses_starlette_style_wrapper() {
        let url = URL::new("https://example.com".to_owned());
        assert_eq!(url.__repr__(), "URL('https://example.com')");
    }

    #[test]
    fn url_empty_repr() {
        let url = URL::new(String::new());
        assert_eq!(url.__repr__(), "URL('')");
    }

    #[test]
    fn url_str_preserves_original() {
        let url = URL::new("http://example.com/path?q=1#f".into());
        assert_eq!(url.__str__(), "http://example.com/path?q=1#f");
    }

    #[test]
    fn url_with_port_preserved() {
        let url = URL::new("http://example.com:8080/path".to_owned());
        assert_eq!(url.__str__(), "http://example.com:8080/path");
    }

    #[test]
    fn url_with_query_and_fragment() {
        let url = URL::new("https://example.com/p?a=1&b=2#sec".to_owned());
        assert_eq!(url.__str__(), "https://example.com/p?a=1&b=2#sec");
    }

    #[test]
    fn url_repr_with_special_chars() {
        let url = URL::new("http://example.com/search?q=hello+world".to_owned());
        assert_eq!(
            url.__repr__(),
            "URL('http://example.com/search?q=hello+world')"
        );
    }

    #[test]
    fn url_deeply_nested_path() {
        let url = URL::new("https://example.com/a/b/c/d/e/f".to_owned());
        assert_eq!(url.__str__(), "https://example.com/a/b/c/d/e/f");
    }

    #[test]
    fn url_only_scheme_and_host() {
        let url = URL::new("ftp://files.example.com".to_owned());
        assert_eq!(url.__str__(), "ftp://files.example.com");
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    // -- UploadFile --

    #[test]
    fn test_upload_file_new() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"hello",)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), Some(5), Some("test.txt".into()), None);
            assert_eq!(uf.filename.as_deref(), Some("test.txt"));
            assert_eq!(uf.size, Some(5));
        });
    }

    #[test]
    fn test_upload_file_read() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"hello world",)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), None, None, None);
            let data = uf.read(py, -1).unwrap();
            let bytes: &[u8] = data.cast_exact::<PyBytes>().unwrap().as_bytes();
            assert_eq!(bytes, b"hello world");
        });
    }

    #[test]
    fn test_upload_file_seek_and_read() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"hello",)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), None, None, None);
            let _ = uf.read(py, -1).unwrap();
            uf.seek(py, 0).unwrap();
            let data = uf.read(py, -1).unwrap();
            let bytes: &[u8] = data.cast_exact::<PyBytes>().unwrap().as_bytes();
            assert_eq!(bytes, b"hello");
        });
    }

    #[test]
    fn test_upload_file_repr() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"",)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), Some(0), Some("f.txt".into()), None);
            assert_eq!(
                uf.__repr__(),
                "UploadFile(filename=Some(\"f.txt\"), size=Some(0))"
            );
        });
    }

    // -- State --

    #[test]
    fn test_state_set_and_get() {
        Python::attach(|py| {
            let state = State::new(py, None).unwrap();
            let val: Py<PyAny> = 42i64.into_pyobject(py).unwrap().into_any().unbind();
            state.__setattr__(py, "foo", val).unwrap();
            let result: i64 = state.__getattr__(py, "foo").unwrap().extract(py).unwrap();
            assert_eq!(result, 42);
        });
    }

    #[test]
    fn test_state_missing_attr_raises() {
        Python::attach(|py| {
            let state = State::new(py, None).unwrap();
            let result = state.__getattr__(py, "missing");
            assert!(result.is_err());
        });
    }

    #[test]
    fn test_state_delattr() {
        Python::attach(|py| {
            let state = State::new(py, None).unwrap();
            state.__setattr__(py, "x", py.None()).unwrap();
            state.__delattr__(py, "x").unwrap();
            assert!(state.__getattr__(py, "x").is_err());
        });
    }

    // -- URL --

    #[test]
    fn test_url_empty() {
        Python::attach(|py| {
            let url = URL::new(String::new());
            assert_eq!(url.scheme(py).unwrap(), "");
            assert_eq!(url.__str__(), "");
        });
    }

    #[test]
    fn test_url_components() {
        Python::attach(|py| {
            let url = URL::new("https://user:pass@example.com:8443/path?q=1#frag".into());
            assert_eq!(url.scheme(py).unwrap(), "https");
            assert_eq!(url.hostname(py).unwrap(), Some("example.com".into()));
            assert_eq!(url.port(py).unwrap(), Some(8443));
            assert_eq!(url.path(py).unwrap(), "/path");
            assert_eq!(url.query(py).unwrap(), "q=1");
            assert_eq!(url.fragment(py).unwrap(), "frag");
            assert_eq!(url.username(py).unwrap(), Some("user".into()));
            assert_eq!(url.password(py).unwrap(), Some("pass".into()));
            assert!(url.is_secure(py).unwrap());
        });
    }

    #[test]
    fn test_url_not_secure() {
        Python::attach(|py| {
            let url = URL::new("http://example.com".into());
            assert!(!url.is_secure(py).unwrap());
        });
    }

    // -- DefaultPlaceholder --

    #[test]
    fn test_default_placeholder_bool_is_false() {
        Python::attach(|py| {
            let dp = DefaultPlaceholder::new(py.None());
            assert!(!dp.__bool__());
        });
    }

    #[test]
    fn test_default_placeholder_repr() {
        Python::attach(|py| {
            let dp = DefaultPlaceholder::new(42i64.into_pyobject(py).unwrap().into_any().unbind());
            assert_eq!(dp.__repr__(py).unwrap(), "DefaultPlaceholder(value=42)");
        });
    }

    // -- Additional URL tests --

    #[test]
    fn test_url_wss_is_secure() {
        Python::attach(|py| {
            let url = URL::new("wss://example.com".into());
            assert!(url.is_secure(py).unwrap());
        });
    }

    #[test]
    fn test_url_http_no_port() {
        Python::attach(|py| {
            let url = URL::new("http://example.com/path".into());
            assert_eq!(url.port(py).unwrap(), None);
            assert_eq!(url.hostname(py).unwrap(), Some("example.com".into()));
        });
    }

    #[test]
    fn test_url_netloc() {
        Python::attach(|py| {
            let url = URL::new("http://user:pass@host:80/path".into());
            assert_eq!(url.netloc(py).unwrap(), "user:pass@host:80");
        });
    }

    #[test]
    fn test_url_query_only() {
        Python::attach(|py| {
            let url = URL::new("http://example.com?key=val".into());
            assert_eq!(url.query(py).unwrap(), "key=val");
        });
    }

    #[test]
    fn test_url_fragment_only() {
        Python::attach(|py| {
            let url = URL::new("http://example.com#section".into());
            assert_eq!(url.fragment(py).unwrap(), "section");
        });
    }

    // -- Additional State tests --

    #[test]
    fn test_state_equality() {
        Python::attach(|py| {
            let s1 = Py::new(py, State::new(py, None).unwrap()).unwrap();
            let s2 = Py::new(py, State::new(py, None).unwrap()).unwrap();
            {
                let s1_ref = s1.borrow(py);
                let val: Py<PyAny> = 1i64.into_pyobject(py).unwrap().into_any().unbind();
                s1_ref.__setattr__(py, "x", val).unwrap();
            }
            {
                let s2_ref = s2.borrow(py);
                let val: Py<PyAny> = 1i64.into_pyobject(py).unwrap().into_any().unbind();
                s2_ref.__setattr__(py, "x", val).unwrap();
            }
            let s1_ref = s1.borrow(py);
            assert!(s1_ref.__eq__(py, s2.bind(py)).unwrap());
        });
    }

    #[test]
    fn test_state_with_initial_dict() {
        Python::attach(|py| {
            let d = PyDict::new(py);
            d.set_item("x", 1).unwrap();
            let state = State::new(py, Some(d.clone())).unwrap();
            let result: i64 = state.__getattr__(py, "x").unwrap().extract(py).unwrap();
            assert_eq!(result, 1);
        });
    }

    #[test]
    fn test_state_delattr_missing_raises() {
        Python::attach(|py| {
            let state = State::new(py, None).unwrap();
            assert!(state.__delattr__(py, "nonexistent").is_err());
        });
    }

    // -- Additional UploadFile tests --

    #[test]
    fn test_upload_file_write_updates_size() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"".as_slice(),)).unwrap();
            let mut uf = UploadFile::new(py, file.unbind(), None, None, None);
            assert_eq!(uf.size, None);
            let data5 = PyBytes::new(py, b"hello");
            uf.write(py, data5.clone()).unwrap();
            assert_eq!(uf.size, Some(5));
            let data3 = PyBytes::new(py, b"!!!");
            uf.write(py, data3.clone()).unwrap();
            assert_eq!(uf.size, Some(8));
        });
    }

    #[test]
    fn test_upload_file_content_type_from_headers() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"".as_slice(),)).unwrap();
            let headers = PyDict::new(py);
            headers.set_item("content-type", "image/png").unwrap();
            let uf = UploadFile::new(
                py,
                file.unbind(),
                None,
                None,
                Some(headers.into_any().unbind()),
            );
            assert_eq!(uf.content_type(py).unwrap(), Some("image/png".into()));
        });
    }

    #[test]
    fn test_upload_file_content_type_none_when_missing() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"".as_slice(),)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), None, None, None);
            assert_eq!(uf.content_type(py).unwrap(), None);
        });
    }

    #[test]
    fn test_upload_file_close() {
        Python::attach(|py| {
            let io = py.import("io").unwrap();
            let file = io.call_method1("BytesIO", (b"data".as_slice(),)).unwrap();
            let uf = UploadFile::new(py, file.unbind(), None, None, None);
            uf.close(py).unwrap();
        });
    }

    // -- Additional DefaultPlaceholder tests --

    #[test]
    fn test_default_placeholder_value_access() {
        Python::attach(|py| {
            let val = pyo3::types::PyString::new(py, "hello").into_any().unbind();
            let dp = DefaultPlaceholder::new(val);
            let extracted: String = dp.value.extract(py).unwrap();
            assert_eq!(extracted, "hello");
        });
    }

    // -- URL equality --

    #[test]
    fn test_url_eq_with_matching_string() {
        Python::attach(|py| {
            let url = URL::new("http://example.com".into());
            let s = pyo3::types::PyString::new(py, "http://example.com");
            assert!(url.__eq__(s.as_any()).unwrap());
        });
    }

    #[test]
    fn test_url_eq_with_different_string() {
        Python::attach(|py| {
            let url = URL::new("http://example.com".into());
            let s = pyo3::types::PyString::new(py, "http://other.com");
            assert!(!url.__eq__(s.as_any()).unwrap());
        });
    }
}
