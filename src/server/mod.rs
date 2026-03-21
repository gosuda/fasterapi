pub mod config;
pub mod serve;
pub mod ws;
pub mod lifespan;
pub mod tls;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "server")?;
    parent.add_submodule(&m)?;
    Ok(())
}
