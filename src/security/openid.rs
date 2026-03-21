use pyo3::prelude::*;

use super::{header_value, http_exception, http_exception_obj, openapi_model, py_none, py_string};

#[pyclass]
pub struct OpenIdConnect {
    #[pyo3(get)]
    pub model: Py<PyAny>,
    #[pyo3(get)]
    pub scheme_name: String,
    auto_error: bool,
}

#[pymethods]
impl OpenIdConnect {
    #[new]
    #[allow(non_snake_case)]
    #[pyo3(signature = (*, openIdConnectUrl, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        openIdConnectUrl: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<Self> {
        let model = openapi_model(py, "OpenIdConnect", |kwargs| {
            kwargs.set_item("openIdConnectUrl", &openIdConnectUrl)?;
            if let Some(description) = &description {
                kwargs.set_item("description", description)?;
            }
            Ok(())
        })?;
        Ok(Self {
            model,
            scheme_name: scheme_name.unwrap_or_else(|| String::from("OpenIdConnect")),
            auto_error,
        })
    }

    fn make_not_authenticated_error(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        http_exception_obj(py, 401, "Not authenticated", "Bearer")
    }

    fn __call__<'py>(&self, py: Python<'py>, request: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self.auto_error;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| match header_value(py, &request, "Authorization")? {
                Some(value) => Ok(py_string(py, &value)),
                None if auto_error => Err(http_exception(py, 401, "Not authenticated", "Bearer")?),
                None => Ok(py_none(py)),
            })
        })
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<OpenIdConnect>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    #[test]
    #[ignore = "requires a Python asyncio integration harness"]
    fn openid_optional_returns_none() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let types = py.import("types")?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("headers", PyDict::new(py))?;
            kwargs.set_item("query_params", PyDict::new(py))?;
            kwargs.set_item("cookies", PyDict::new(py))?;
            let request = types
                .getattr("SimpleNamespace")?
                .call((), Some(&kwargs))?
                .unbind();
            let scheme = OpenIdConnect {
                model: types.getattr("SimpleNamespace")?.call0()?.unbind(),
                scheme_name: String::from("OpenIdConnect"),
                auto_error: false,
            };
            let result = py
                .import("asyncio")?
                .call_method1("run", (&scheme.__call__(py, request)?,))?;
            assert!(result.is_none());
            Ok(())
        })
        .unwrap();
    }
}
