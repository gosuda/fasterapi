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
