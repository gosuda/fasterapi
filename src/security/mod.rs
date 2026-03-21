pub mod api_key;
pub mod http;
pub mod oauth2;
pub mod openid;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyNone, PyString};

pub(crate) fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

pub(crate) fn py_string(py: Python<'_>, value: &str) -> Py<PyAny> {
    PyString::new(py, value).into_any().unbind()
}

pub(crate) fn openapi_model<'py, F>(
    py: Python<'py>,
    class_name: &str,
    build: F,
) -> PyResult<Py<PyAny>>
where
    F: FnOnce(&Bound<'py, PyDict>) -> PyResult<()>,
{
    let kwargs = PyDict::new(py);
    build(&kwargs)?;
    let models = py.import("fastapi.openapi.models")?;
    Ok(models
        .getattr(class_name)?
        .call((), Some(&kwargs))?
        .unbind())
}

pub(crate) fn header_value(
    py: Python<'_>,
    request: &Py<PyAny>,
    name: &str,
) -> PyResult<Option<String>> {
    mapping_value(py, request, "headers", name)
}

pub(crate) fn query_value(
    py: Python<'_>,
    request: &Py<PyAny>,
    name: &str,
) -> PyResult<Option<String>> {
    mapping_value(py, request, "query_params", name)
}

pub(crate) fn cookie_value(
    py: Python<'_>,
    request: &Py<PyAny>,
    name: &str,
) -> PyResult<Option<String>> {
    mapping_value(py, request, "cookies", name)
}

fn mapping_value(
    py: Python<'_>,
    request: &Py<PyAny>,
    attr: &str,
    name: &str,
) -> PyResult<Option<String>> {
    let mapping = request.bind(py).getattr(attr)?;
    let value = mapping.call_method1("get", (name,))?;
    if value.is_none() {
        Ok(None)
    } else {
        Ok(Some(value.extract()?))
    }
}

pub(crate) fn parse_authorization(value: Option<&str>) -> (String, String) {
    let Some(value) = value else {
        return (String::new(), String::new());
    };
    let Some((scheme, credentials)) = value.split_once(' ') else {
        return (value.to_owned(), String::new());
    };
    (scheme.to_owned(), credentials.trim().to_owned())
}

pub(crate) fn http_exception_obj(
    py: Python<'_>,
    status_code: u16,
    detail: &str,
    www_authenticate: &str,
) -> PyResult<Py<PyAny>> {
    let headers = PyDict::new(py);
    headers.set_item("WWW-Authenticate", www_authenticate)?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("status_code", status_code)?;
    kwargs.set_item("detail", detail)?;
    kwargs.set_item("headers", headers)?;
    Ok(py
        .get_type::<crate::exceptions::HTTPException>()
        .call((), Some(&kwargs))?
        .unbind())
}

pub(crate) fn http_exception(
    py: Python<'_>,
    status_code: u16,
    detail: &str,
    www_authenticate: &str,
) -> PyResult<PyErr> {
    Ok(PyErr::from_value(
        http_exception_obj(py, status_code, detail, www_authenticate)?.into_bound(py),
    ))
}

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "security")?;
    api_key::register(&m)?;
    http::register(&m)?;
    oauth2::register(&m)?;
    openid::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
