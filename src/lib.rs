mod app;
mod asgi;
mod compat;
mod di;
mod middleware;
mod openapi;
mod params;
mod process;
mod security;
mod server;

mod background;
mod datastructures;
mod encoders;
mod exceptions;
mod status;
mod utils;

use crate::asgi::{request, response, websocket};
use pyo3::prelude::*;

/// FasterAPI: A faster FastAPI drop-in replacement, implemented in Rust.
#[cfg(feature = "testing")]
mod testing_init {
    use crate::_fasterapi;
    use pyo3::append_to_inittab;

    #[ctor::ctor]
    fn register_test_module() {
        append_to_inittab!(_fasterapi);
    }
}

fn register_python_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", "0.1.0")?;

    // Register submodules
    asgi::register(m)?;
    app::register(m)?;
    params::register(m)?;
    di::register(m)?;
    openapi::register(m)?;
    security::register(m)?;
    middleware::register(m)?;
    server::register(m)?;
    process::register(m)?;
    compat::register(m)?;

    // Register top-level types
    exceptions::register(m)?;
    status::register(m)?;
    background::register(m)?;
    datastructures::register(m)?;
    encoders::register(m)?;
    request::register(m)?;
    response::register(m)?;
    websocket::register(m)?;
    utils::register(m)?;

    Ok(())
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_python_module(m)
}

#[pymodule]
fn _fasterapi(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_python_module(m)
}
