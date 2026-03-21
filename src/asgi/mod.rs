pub mod convertors;
pub mod endpoints;
pub mod exception_handler;
pub mod formparsers;
pub mod request;
pub mod response;
pub mod routing;
pub mod staticfiles;
pub mod types;
pub mod websocket;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "asgi")?;
    types::register(&m)?;
    exception_handler::register(&m)?;
    endpoints::register(&m)?;
    formparsers::register(&m)?;
    request::register(&m)?;
    response::register(&m)?;
    websocket::register(&m)?;
    routing::register(&m)?;
    convertors::register(&m)?;
    staticfiles::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
