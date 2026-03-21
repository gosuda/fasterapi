pub mod request;
pub mod response;
pub mod routing;
pub mod types;
pub mod websocket;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "asgi")?;
    types::register(&m)?;
    request::register(&m)?;
    response::register(&m)?;
    websocket::register(&m)?;
    routing::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
