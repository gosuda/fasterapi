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

/// Import the fasterapi core module, trying `fasterapi._core` first (maturin)
/// then `_fasterapi` (cargo test).
///
/// # Errors
/// Returns `PyErr` if neither module can be imported.
pub fn import_core(py: Python<'_>) -> PyResult<Bound<'_, pyo3::types::PyModule>> {
    py.import("fasterapi._core")
        .or_else(|_err| py.import("_fasterapi"))
}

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

    // Register submodules — compat, utils, and exceptions MUST come before
    // app because the embedded Python helpers in app/route import from
    // fasterapi._compat and fasterapi.exceptions during init.
    compat::register(m)?;
    utils::register(m)?;
    asgi::register(m)?;
    params::register(m)?;
    exceptions::register(m)?;
    encoders::register(m)?;
    datastructures::register(m)?;
    di::register(m)?;
    openapi::register(m)?;
    security::register(m)?;
    app::register(m)?;
    middleware::register(m)?;
    server::register(m)?;
    process::register(m)?;

    // Register remaining top-level types
    status::register(m)?;
    background::register(m)?;
    request::register(m)?;
    response::register(m)?;
    websocket::register(m)?;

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
