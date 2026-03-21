pub mod docs;
pub mod models;
pub mod schema;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "openapi")?;
    models::register(&m)?;
    schema::register(&m)?;
    docs::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
