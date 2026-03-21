pub mod schema;
pub mod models;
pub mod docs;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "openapi")?;
    parent.add_submodule(&m)?;
    Ok(())
}
