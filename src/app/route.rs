#![allow(clippy::too_many_arguments)]


use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule};

// ---------------------------------------------------------------------------
// Python route helper module
//
// The request/websocket routing implementation lives in
// `python/fasterapi/_route_helper.py` and is imported at runtime.
//
// Key functions:
//   get_request_handler  — builds the async `app(request)` callable
//   get_websocket_app    — builds the async `app(websocket)` callable
//   serialize_response   — validates & serializes endpoint return values
//   run_endpoint_function— dispatches sync/async endpoints
//   request_response     — wraps an async handler into an ASGI app
//   websocket_session    — wraps a WebSocket handler into an ASGI app
//   APIRoute             — route descriptor with DI pre-computation
//   APIWebSocketRoute    — WebSocket route descriptor
// ---------------------------------------------------------------------------


// ---------------------------------------------------------------------------
// Module loading
// ---------------------------------------------------------------------------

fn load_route_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    py.import("fasterapi._route_helper")
}

// ---------------------------------------------------------------------------
// Rust-side pyfunction wrappers
//
// These thin wrappers load the Python helper module and delegate to it.
// The heavy lifting lives in `python/fasterapi/_route_helper.py`.
// ---------------------------------------------------------------------------

/// Build an async request handler that processes DI, calls the endpoint,
/// and returns an ASGI-compatible Response.
#[pyfunction]
#[pyo3(signature = (
    dependant,
    *,
    body_field = None,
    status_code = None,
    response_class = None,
    response_field = None,
    response_model_include = None,
    response_model_exclude = None,
    response_model_by_alias = true,
    response_model_exclude_unset = false,
    response_model_exclude_defaults = false,
    response_model_exclude_none = false,
    dependency_overrides_provider = None,
    embed_body_fields = false,
    strict_content_type = true,
))]
fn get_request_handler(
    py: Python<'_>,
    dependant: Py<PyAny>,
    body_field: Option<Py<PyAny>>,
    status_code: Option<u16>,
    response_class: Option<Py<PyAny>>,
    response_field: Option<Py<PyAny>>,
    response_model_include: Option<Py<PyAny>>,
    response_model_exclude: Option<Py<PyAny>>,
    response_model_by_alias: bool,
    response_model_exclude_unset: bool,
    response_model_exclude_defaults: bool,
    response_model_exclude_none: bool,
    dependency_overrides_provider: Option<Py<PyAny>>,
    embed_body_fields: bool,
    strict_content_type: bool,
) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("get_request_handler")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("dependant", dependant.bind(py))?;
    kwargs.set_item("body_field", body_field.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("status_code", status_code)?;
    kwargs.set_item(
        "response_class",
        response_class.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_field",
        response_field.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_model_include",
        response_model_include.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item(
        "response_model_exclude",
        response_model_exclude.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("response_model_by_alias", response_model_by_alias)?;
    kwargs.set_item("response_model_exclude_unset", response_model_exclude_unset)?;
    kwargs.set_item(
        "response_model_exclude_defaults",
        response_model_exclude_defaults,
    )?;
    kwargs.set_item("response_model_exclude_none", response_model_exclude_none)?;
    kwargs.set_item(
        "dependency_overrides_provider",
        dependency_overrides_provider.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("embed_body_fields", embed_body_fields)?;
    kwargs.set_item("strict_content_type", strict_content_type)?;

    let result = func.call((), Some(&kwargs))?;
    Ok(result.unbind())
}

/// Build an async WebSocket handler that processes DI and calls the endpoint.
#[pyfunction]
#[pyo3(signature = (
    dependant,
    *,
    dependency_overrides_provider = None,
    embed_body_fields = false,
))]
fn get_websocket_app(
    py: Python<'_>,
    dependant: Py<PyAny>,
    dependency_overrides_provider: Option<Py<PyAny>>,
    embed_body_fields: bool,
) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("get_websocket_app")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("dependant", dependant.bind(py))?;
    kwargs.set_item(
        "dependency_overrides_provider",
        dependency_overrides_provider.as_ref().map(|v| v.bind(py)),
    )?;
    kwargs.set_item("embed_body_fields", embed_body_fields)?;

    let result = func.call((), Some(&kwargs))?;
    Ok(result.unbind())
}

/// Validate and serialize a response value through a ModelField.
#[pyfunction]
#[pyo3(signature = (
    *,
    field = None,
    response_content,
    include = None,
    exclude = None,
    by_alias = true,
    exclude_unset = false,
    exclude_defaults = false,
    exclude_none = false,
    is_coroutine = true,
    endpoint_ctx = None,
    dump_json = false,
))]
fn serialize_response(
    py: Python<'_>,
    field: Option<Py<PyAny>>,
    response_content: Py<PyAny>,
    include: Option<Py<PyAny>>,
    exclude: Option<Py<PyAny>>,
    by_alias: bool,
    exclude_unset: bool,
    exclude_defaults: bool,
    exclude_none: bool,
    is_coroutine: bool,
    endpoint_ctx: Option<Py<PyAny>>,
    dump_json: bool,
) -> PyResult<Bound<'_, PyAny>> {
    let helper = load_route_helper(py)?;
    let func = helper.getattr("serialize_response")?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("field", field.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("response_content", response_content.bind(py))?;
    kwargs.set_item("include", include.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("exclude", exclude.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("by_alias", by_alias)?;
    kwargs.set_item("exclude_unset", exclude_unset)?;
    kwargs.set_item("exclude_defaults", exclude_defaults)?;
    kwargs.set_item("exclude_none", exclude_none)?;
    kwargs.set_item("is_coroutine", is_coroutine)?;
    kwargs.set_item("endpoint_ctx", endpoint_ctx.as_ref().map(|v| v.bind(py)))?;
    kwargs.set_item("dump_json", dump_json)?;

    // serialize_response is async; return the coroutine for the caller to await
    let result = func.call((), Some(&kwargs))?;
    Ok(result)
}

/// Wrap an async request handler into a full ASGI application.
#[pyfunction]
fn request_response_wrapper(py: Python<'_>, func: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let rr = helper.getattr("request_response")?;
    let result = rr.call1((func.bind(py),))?;
    Ok(result.unbind())
}

/// Wrap an async WebSocket handler into a full ASGI application.
#[pyfunction]
fn websocket_session_wrapper(py: Python<'_>, func: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let helper = load_route_helper(py)?;
    let ws = helper.getattr("websocket_session")?;
    let result = ws.call1((func.bind(py),))?;
    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = parent.py();
    let m = PyModule::new(py, "route")?;

    m.add_function(wrap_pyfunction!(get_request_handler, &m)?)?;
    m.add_function(wrap_pyfunction!(get_websocket_app, &m)?)?;
    m.add_function(wrap_pyfunction!(serialize_response, &m)?)?;
    m.add_function(wrap_pyfunction!(request_response_wrapper, &m)?)?;
    m.add_function(wrap_pyfunction!(websocket_session_wrapper, &m)?)?;

    // Expose the Python-side classes via the helper module so they can be
    // imported as ``from fasterapi._core.app.route import APIRoute``.
    let helper = load_route_helper(py)?;
    m.add("APIRoute", helper.getattr("APIRoute")?)?;
    m.add("APIWebSocketRoute", helper.getattr("APIWebSocketRoute")?)?;

    parent.add_submodule(&m)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the Python facade integration environment"]
    fn test_load_route_helper() {
        Python::initialize();
        Python::attach(|py| {
            let helper = load_route_helper(py).expect("helper module should load");
            // Verify key symbols exist
            assert!(helper.getattr("get_request_handler").is_ok());
            assert!(helper.getattr("get_websocket_app").is_ok());
            assert!(helper.getattr("serialize_response").is_ok());
            assert!(helper.getattr("request_response").is_ok());
            assert!(helper.getattr("websocket_session").is_ok());
            assert!(helper.getattr("APIRoute").is_ok());
            assert!(helper.getattr("APIWebSocketRoute").is_ok());
        });
    }
}
