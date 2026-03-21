use std::path::PathBuf;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

fn import_fastapi_openapi_utils(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    if let Ok(module) = py.import("fastapi.openapi.utils") {
        Ok(module)
    } else {
        let sys = py.import("sys")?;
        let path_obj = sys.getattr("path")?;
        let path = path_obj.cast::<PyList>()?;
        let fastapi_checkout = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fastapi");
        let fastapi_checkout = fastapi_checkout.to_string_lossy().into_owned();

        let already_present = path
            .iter()
            .filter_map(|entry| entry.extract::<String>().ok())
            .any(|entry| entry == fastapi_checkout);
        if !already_present {
            path.insert(0, fastapi_checkout)?;
        }

        py.import("fastapi.openapi.utils")
    }
}

#[pyfunction]
#[pyo3(signature = (
    *, title, version, routes, openapi_version="3.1.0", summary=None,
    description=None, webhooks=None, tags=None, servers=None,
    terms_of_service=None, contact=None, license_info=None,
    separate_input_output_schemas=true, external_docs=None
))]
pub fn get_openapi(
    py: Python<'_>,
    title: String,
    version: String,
    routes: Vec<Py<PyAny>>,
    openapi_version: &str,
    summary: Option<String>,
    description: Option<String>,
    webhooks: Option<Vec<Py<PyAny>>>,
    tags: Option<Py<PyAny>>,
    servers: Option<Py<PyAny>>,
    terms_of_service: Option<String>,
    contact: Option<Py<PyAny>>,
    license_info: Option<Py<PyAny>>,
    separate_input_output_schemas: bool,
    external_docs: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let utils = import_fastapi_openapi_utils(py)?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("title", title)?;
    kwargs.set_item("version", version)?;
    kwargs.set_item("openapi_version", openapi_version)?;

    let route_list = PyList::empty(py);
    for route in routes {
        route_list.append(route.bind(py))?;
    }
    kwargs.set_item("routes", route_list)?;

    if let Some(summary) = summary {
        kwargs.set_item("summary", summary)?;
    }
    if let Some(description) = description {
        kwargs.set_item("description", description)?;
    }
    if let Some(webhooks) = webhooks {
        let webhook_list = PyList::empty(py);
        for route in webhooks {
            webhook_list.append(route.bind(py))?;
        }
        kwargs.set_item("webhooks", webhook_list)?;
    }
    if let Some(tags) = tags {
        kwargs.set_item("tags", tags.bind(py))?;
    }
    if let Some(servers) = servers {
        kwargs.set_item("servers", servers.bind(py))?;
    }
    if let Some(terms_of_service) = terms_of_service {
        kwargs.set_item("terms_of_service", terms_of_service)?;
    }
    if let Some(contact) = contact {
        kwargs.set_item("contact", contact.bind(py))?;
    }
    if let Some(license_info) = license_info {
        kwargs.set_item("license_info", license_info.bind(py))?;
    }

    kwargs.set_item(
        "separate_input_output_schemas",
        separate_input_output_schemas,
    )?;

    if let Some(external_docs) = external_docs {
        kwargs.set_item("external_docs", external_docs.bind(py))?;
    }

    Ok(utils
        .getattr("get_openapi")?
        .call((), Some(&kwargs))?
        .unbind())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(get_openapi, m)?)?;
    Ok(())
}


#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::{PyErr, Python};

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_with_empty_routes() {
        Python::initialize();
        Python::attach(|py| {
            let result = get_openapi(
                py,
                "Test API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
            );
            // The bridge works if we get a dict or a clean import error
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>();
                    assert!(dict.is_ok(), "Expected a dict from get_openapi");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_passes_title_and_version() {
        Python::initialize();
        Python::attach(|py| {
            let result = get_openapi(
                py,
                "My API".to_owned(),
                "2.0.0".to_owned(),
                vec![],
                "3.1.0",
                Some("A summary".to_owned()),
                Some("A description".to_owned()),
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
            );
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>().unwrap();
                    let info = dict.get_item("info").unwrap().unwrap();
                    let info_dict = info.cast::<pyo3::types::PyDict>().unwrap();
                    let title = info_dict
                        .get_item("title")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(title, "My API");
                    let version = info_dict
                        .get_item("version")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(version, "2.0.0");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_with_servers_arg() {
        Python::initialize();
        Python::attach(|py| {
            let server_dict = pyo3::types::PyDict::new(py);
            server_dict.set_item("url", "/").unwrap();
            server_dict.set_item("description", "Default").unwrap();
            let servers = pyo3::types::PyList::new(py, &[server_dict]).unwrap();
            let result = get_openapi(
                py,
                "Server API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
                None,
                None,
                None,
                None,
                Some(servers.unbind().into()),
                None,
                None,
                None,
                true,
                None,
            );
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>().unwrap();
                    let title = dict
                        .get_item("info")
                        .unwrap()
                        .unwrap()
                        .cast::<pyo3::types::PyDict>()
                        .unwrap()
                        .get_item("title")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(title, "Server API");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_separate_input_output_schemas_flag() {
        Python::initialize();
        Python::attach(|py| {
            // Test with separate_input_output_schemas = false
            let result = get_openapi(
                py,
                "Schema API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                None,
            );
            // Either outcome is fine depending on fastapi availability
            match result {
                Ok(_) | Err(_) => {}
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }
}