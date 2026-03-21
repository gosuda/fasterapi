pub mod cors;
pub mod gzip;
pub mod errors;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "middleware")?;
    parent.add_submodule(&m)?;
    Ok(())
}
