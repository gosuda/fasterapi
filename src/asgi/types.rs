use pyo3::prelude::*;
use pyo3::types::PyDict;

/// Wrapper around an ASGI scope dict, providing typed access to common fields.
#[pyclass(name = "Scope")]
pub struct AsgiScope {
    inner: Py<PyDict>,
}

#[pymethods]
impl AsgiScope {
    #[new]
    fn new(scope: Py<PyDict>) -> Self {
        Self { inner: scope }
    }

    fn __getitem__(&self, py: Python<'_>, key: &str) -> PyResult<Py<PyAny>> {
        self.inner.bind(py).get_item(key)?.map_or_else(
            || Err(pyo3::exceptions::PyKeyError::new_err(key.to_owned())),
            |v| Ok(v.unbind()),
        )
    }

    #[pyo3(signature = (key, default = None))]
    fn get(&self, py: Python<'_>, key: &str, default: Option<Py<PyAny>>) -> PyResult<Py<PyAny>> {
        match self.inner.bind(py).get_item(key)? {
            Some(v) => Ok(v.unbind()),
            None => Ok(default.unwrap_or_else(|| py.None())),
        }
    }

    fn __contains__(&self, py: Python<'_>, key: &str) -> PyResult<bool> {
        self.inner.bind(py).contains(key)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let type_ = self.get(py, "type", None)?;
        let type_str: String = type_.extract(py).unwrap_or_else(|_| "unknown".to_owned());
        Ok(format!("Scope(type={type_str:?})"))
    }

    #[getter]
    fn type_(&self, py: Python<'_>) -> PyResult<String> {
        self.__getitem__(py, "type")?.extract(py)
    }

    #[getter]
    fn path(&self, py: Python<'_>) -> PyResult<String> {
        self.__getitem__(py, "path")?.extract(py)
    }

    #[getter]
    fn method(&self, py: Python<'_>) -> PyResult<String> {
        self.__getitem__(py, "method")?.extract(py)
    }

    #[getter]
    fn query_string(&self, py: Python<'_>) -> PyResult<Vec<u8>> {
        self.__getitem__(py, "query_string")?.extract(py)
    }

    #[getter]
    fn headers(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.__getitem__(py, "headers")
    }

    #[getter]
    fn path_params(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.get(py, "path_params", None)
    }

    /// Return the underlying dict.
    fn raw(&self, py: Python<'_>) -> Py<PyDict> {
        self.inner.clone_ref(py)
    }
}

/// Wrapper around an ASGI message dict (receive/send payloads).
#[pyclass(name = "Message")]
pub struct AsgiMessage {
    inner: Py<PyDict>,
}

#[pymethods]
impl AsgiMessage {
    #[new]
    fn new(message: Py<PyDict>) -> Self {
        Self { inner: message }
    }

    fn __getitem__(&self, py: Python<'_>, key: &str) -> PyResult<Py<PyAny>> {
        self.inner.bind(py).get_item(key)?.map_or_else(
            || Err(pyo3::exceptions::PyKeyError::new_err(key.to_owned())),
            |v| Ok(v.unbind()),
        )
    }

    #[pyo3(signature = (key, default = None))]
    fn get(&self, py: Python<'_>, key: &str, default: Option<Py<PyAny>>) -> PyResult<Py<PyAny>> {
        match self.inner.bind(py).get_item(key)? {
            Some(v) => Ok(v.unbind()),
            None => Ok(default.unwrap_or_else(|| py.None())),
        }
    }

    fn __contains__(&self, py: Python<'_>, key: &str) -> PyResult<bool> {
        self.inner.bind(py).contains(key)
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let type_ = self.get(py, "type", None)?;
        let type_str: String = type_.extract(py).unwrap_or_else(|_| "unknown".to_owned());
        Ok(format!("Message(type={type_str:?})"))
    }

    #[getter]
    fn type_(&self, py: Python<'_>) -> PyResult<String> {
        self.__getitem__(py, "type")?.extract(py)
    }

    #[getter]
    fn body(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.get(py, "body", None)
    }

    #[getter]
    fn more_body(&self, py: Python<'_>) -> PyResult<bool> {
        match self.inner.bind(py).get_item("more_body")? {
            Some(v) => v.extract(),
            None => Ok(false),
        }
    }

    /// Return the underlying dict.
    fn raw(&self, py: Python<'_>) -> Py<PyDict> {
        self.inner.clone_ref(py)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<AsgiScope>()?;
    m.add_class::<AsgiMessage>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    fn test_scope_getitem_and_getters() {
        Python::initialize();
        Python::attach(|py| {
            let dict = PyDict::new(py);
            dict.set_item("type", "http").unwrap();
            dict.set_item("path", "/hello").unwrap();
            dict.set_item("method", "GET").unwrap();
            dict.set_item("query_string", b"a=1".as_slice()).unwrap();

            let scope = AsgiScope::new(dict.unbind());

            // __getitem__
            let val: String = scope.__getitem__(py, "type").unwrap().extract(py).unwrap();
            assert_eq!(val, "http");

            // typed getters
            assert_eq!(scope.type_(py).unwrap(), "http");
            assert_eq!(scope.path(py).unwrap(), "/hello");
            assert_eq!(scope.method(py).unwrap(), "GET");
            assert_eq!(scope.query_string(py).unwrap(), b"a=1");

            // get with default
            let missing = scope.get(py, "missing", None).unwrap();
            assert!(missing.is_none(py));

            // __contains__
            assert!(scope.__contains__(py, "type").unwrap());
            assert!(!scope.__contains__(py, "nope").unwrap());

            // path_params returns None when absent
            let pp = scope.path_params(py).unwrap();
            assert!(pp.is_none(py));
        });
    }

    #[test]
    fn test_scope_missing_key_raises() {
        Python::initialize();
        Python::attach(|py| {
            let dict = PyDict::new(py);
            let scope = AsgiScope::new(dict.unbind());
            let result = scope.__getitem__(py, "nope");
            assert!(result.is_err());
        });
    }

    #[test]
    fn test_message_body_and_more_body() {
        Python::initialize();
        Python::attach(|py| {
            let dict = PyDict::new(py);
            dict.set_item("type", "http.request").unwrap();
            dict.set_item("body", b"payload".as_slice()).unwrap();
            dict.set_item("more_body", true).unwrap();

            let msg = AsgiMessage::new(dict.unbind());
            assert_eq!(msg.type_(py).unwrap(), "http.request");
            assert!(msg.more_body(py).unwrap());

            // body getter
            let body: Vec<u8> = msg.body(py).unwrap().extract(py).unwrap();
            assert_eq!(body, b"payload");
        });
    }

    #[test]
    fn test_message_more_body_defaults_false() {
        Python::initialize();
        Python::attach(|py| {
            let dict = PyDict::new(py);
            dict.set_item("type", "http.request").unwrap();
            let msg = AsgiMessage::new(dict.unbind());
            assert!(!msg.more_body(py).unwrap());
        });
    }
}
