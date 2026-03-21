mod app;
mod asgi;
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

use pyo3::prelude::*;

/// FasterAPI: A faster FastAPI drop-in replacement, implemented in Rust.
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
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

    // Register top-level types
    exceptions::register(m)?;
    status::register(m)?;
    background::register(m)?;
    datastructures::register(m)?;
    encoders::register(m)?;

    Ok(())
}
