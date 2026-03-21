pub mod models;
pub mod solver;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "di")?;
    parent.add_submodule(&m)?;
    Ok(())
}
