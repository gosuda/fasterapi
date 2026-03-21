use pyo3::prelude::*;

use super::{
    cookie_value, header_value, http_exception, http_exception_obj, openapi_model, py_none,
    py_string, query_value,
};

#[pyclass(eq, eq_int, from_py_object)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum APIKeyIn {
    Query,
    Header,
    Cookie,
}

impl APIKeyIn {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Header => "header",
            Self::Cookie => "cookie",
        }
    }
}

#[pyclass(subclass)]
pub struct APIKeyBase {
    #[pyo3(get)]
    pub model: Py<PyAny>,
    #[pyo3(get)]
    pub scheme_name: String,
    auto_error: bool,
}

impl APIKeyBase {
    fn build(
        py: Python<'_>,
        location: APIKeyIn,
        name: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
        class_name: &str,
    ) -> PyResult<Self> {
        let model = openapi_model(py, "APIKey", |kwargs| {
            kwargs.set_item("in", location.as_str())?;
            kwargs.set_item("name", &name)?;
            if let Some(description) = &description {
                kwargs.set_item("description", description)?;
            }
            Ok(())
        })?;
        Ok(Self {
            model,
            scheme_name: scheme_name.unwrap_or_else(|| class_name.to_owned()),
            auto_error,
        })
    }
}

#[pymethods]
impl APIKeyBase {
    fn make_not_authenticated_error(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        http_exception_obj(py, 401, "Not authenticated", "APIKey")
    }
}

#[pyclass(extends = APIKeyBase)]
pub struct APIKeyQuery {}

#[pymethods]
impl APIKeyQuery {
    #[new]
    #[pyo3(signature = (*, name, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        name: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, APIKeyBase)> {
        Ok((
            Self {},
            APIKeyBase::build(
                py,
                APIKeyIn::Query,
                name,
                scheme_name,
                description,
                auto_error,
                "APIKeyQuery",
            )?,
        ))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let parent = self_.as_super();
        let auto_error = parent.auto_error;
        let name: String = parent.model.bind(py).getattr("name")?.extract()?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| check_api_key(py, query_value(py, &request, &name)?, auto_error))
        })
    }
}

#[pyclass(extends = APIKeyBase)]
pub struct APIKeyHeader {}

#[pymethods]
impl APIKeyHeader {
    #[new]
    #[pyo3(signature = (*, name, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        name: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, APIKeyBase)> {
        Ok((
            Self {},
            APIKeyBase::build(
                py,
                APIKeyIn::Header,
                name,
                scheme_name,
                description,
                auto_error,
                "APIKeyHeader",
            )?,
        ))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let parent = self_.as_super();
        let auto_error = parent.auto_error;
        let name: String = parent.model.bind(py).getattr("name")?.extract()?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| check_api_key(py, header_value(py, &request, &name)?, auto_error))
        })
    }
}

#[pyclass(extends = APIKeyBase)]
pub struct APIKeyCookie {}

#[pymethods]
impl APIKeyCookie {
    #[new]
    #[pyo3(signature = (*, name, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        name: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, APIKeyBase)> {
        Ok((
            Self {},
            APIKeyBase::build(
                py,
                APIKeyIn::Cookie,
                name,
                scheme_name,
                description,
                auto_error,
                "APIKeyCookie",
            )?,
        ))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let parent = self_.as_super();
        let auto_error = parent.auto_error;
        let name: String = parent.model.bind(py).getattr("name")?.extract()?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| check_api_key(py, cookie_value(py, &request, &name)?, auto_error))
        })
    }
}

fn check_api_key(py: Python<'_>, api_key: Option<String>, auto_error: bool) -> PyResult<Py<PyAny>> {
    match api_key {
        Some(api_key) if !api_key.is_empty() => Ok(py_string(py, &api_key)),
        _ if auto_error => Err(http_exception(py, 401, "Not authenticated", "APIKey")?),
        _ => Ok(py_none(py)),
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<APIKeyIn>()?;
    m.add_class::<APIKeyBase>()?;
    m.add_class::<APIKeyQuery>()?;
    m.add_class::<APIKeyHeader>()?;
    m.add_class::<APIKeyCookie>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- Pure Rust tests: no Python needed ---

    #[test]
    fn api_key_in_query_str() {
        assert_eq!(APIKeyIn::Query.as_str(), "query");
    }

    #[test]
    fn api_key_in_header_str() {
        assert_eq!(APIKeyIn::Header.as_str(), "header");
    }

    #[test]
    fn api_key_in_cookie_str() {
        assert_eq!(APIKeyIn::Cookie.as_str(), "cookie");
    }

    #[test]
    fn api_key_in_equality() {
        assert_eq!(APIKeyIn::Query, APIKeyIn::Query);
        assert_eq!(APIKeyIn::Header, APIKeyIn::Header);
        assert_eq!(APIKeyIn::Cookie, APIKeyIn::Cookie);
    }

    #[test]
    fn api_key_in_inequality() {
        assert_ne!(APIKeyIn::Query, APIKeyIn::Header);
        assert_ne!(APIKeyIn::Header, APIKeyIn::Cookie);
        assert_ne!(APIKeyIn::Cookie, APIKeyIn::Query);
    }

    #[test]
    fn api_key_in_clone() {
        let original = APIKeyIn::Cookie;
        let cloned = original;
        assert_eq!(original, cloned);
    }

    #[test]
    fn api_key_in_copy() {
        let a = APIKeyIn::Query;
        let b = a;
        // Both still valid (Copy trait)
        assert_eq!(a, b);
    }

    // --- Python-backed tests ---

    #[cfg(feature = "testing")]
    use pyo3::types::PyDict;

    #[cfg(feature = "testing")]
    fn request(
        py: Python<'_>,
        headers: &[(&str, &str)],
        query: &[(&str, &str)],
        cookies: &[(&str, &str)],
    ) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        let headers_dict = PyDict::new(py);
        for (key, value) in headers {
            headers_dict.set_item(key, value)?;
        }
        let query_dict = PyDict::new(py);
        for (key, value) in query {
            query_dict.set_item(key, value)?;
        }
        let cookies_dict = PyDict::new(py);
        for (key, value) in cookies {
            cookies_dict.set_item(key, value)?;
        }
        let kwargs = PyDict::new(py);
        kwargs.set_item("headers", headers_dict)?;
        kwargs.set_item("query_params", query_dict)?;
        kwargs.set_item("cookies", cookies_dict)?;
        Ok(types
            .getattr("SimpleNamespace")?
            .call((), Some(&kwargs))?
            .unbind())
    }

    #[cfg(feature = "testing")]
    fn dummy_model(py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("name", name)?;
        Ok(types
            .getattr("SimpleNamespace")?
            .call((), Some(&kwargs))?
            .unbind())
    }

    #[cfg(feature = "testing")]
    fn awaitable_result(py: Python<'_>, awaitable: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        Ok(py
            .import("asyncio")?
            .call_method1("run", (&awaitable,))?
            .unbind())
    }

    #[test]
    #[cfg(feature = "testing")]
    fn check_api_key_present() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let result = check_api_key(py, Some(String::from("secret")), true)?;
            assert_eq!(result.bind(py).extract::<String>()?, "secret");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn check_api_key_empty_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let result = check_api_key(py, Some(String::new()), true);
            assert!(result.is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn check_api_key_none_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let result = check_api_key(py, None, true);
            assert!(result.is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn check_api_key_none_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let result = check_api_key(py, None, false)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn check_api_key_empty_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let result = check_api_key(py, Some(String::new()), false)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    // Construction tests use direct struct creation with dummy_model (SimpleNamespace)
    // because ::new() calls openapi_model() which requires the full fastapi Python package.

    #[test]
    #[cfg(feature = "testing")]
    fn api_key_base_scheme_name_and_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = APIKeyBase {
                model: dummy_model(py, "key")?,
                scheme_name: String::from("APIKeyQuery"),
                auto_error: true,
            };
            assert_eq!(base.scheme_name, "APIKeyQuery");
            assert!(base.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn api_key_base_auto_error_false() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = APIKeyBase {
                model: dummy_model(py, "token")?,
                scheme_name: String::from("MyQuery"),
                auto_error: false,
            };
            assert_eq!(base.scheme_name, "MyQuery");
            assert!(!base.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn api_key_base_model_accessible() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = APIKeyBase {
                model: dummy_model(py, "x-api-key")?,
                scheme_name: String::from("APIKeyHeader"),
                auto_error: true,
            };
            let name: String = base.model.bind(py).getattr("name")?.extract()?;
            assert_eq!(name, "x-api-key");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn api_key_query_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = APIKeyBase {
                model: dummy_model(py, "key")?,
                scheme_name: String::from("APIKeyQuery"),
                auto_error: true,
            };
            let _scheme = Py::new(py, (APIKeyQuery {}, parent))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn api_key_cookie_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = APIKeyBase {
                model: dummy_model(py, "session")?,
                scheme_name: String::from("APIKeyCookie"),
                auto_error: true,
            };
            let _scheme = Py::new(py, (APIKeyCookie {}, parent))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn api_key_query_extracts_key() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = APIKeyBase {
                model: dummy_model(py, "key")?,
                scheme_name: "APIKeyQuery".to_owned(),
                auto_error: true,
            };
            let scheme = Py::new(py, (APIKeyQuery {}, parent))?;
            let request = request(py, &[], &[("key", "secret")], &[])?;
            let result =
                awaitable_result(py, scheme.bind(py).call_method1("__call__", (request,))?)?;
            assert_eq!(result.bind(py).extract::<String>()?, "secret");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn api_key_cookie_optional_returns_none() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = APIKeyBase {
                model: dummy_model(py, "session")?,
                scheme_name: "APIKeyCookie".to_owned(),
                auto_error: false,
            };
            let scheme = Py::new(py, (APIKeyCookie {}, parent))?;
            let request = request(py, &[], &[], &[])?;
            let result =
                awaitable_result(py, scheme.bind(py).call_method1("__call__", (request,))?)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }
}
