pub mod arbiter;
pub mod worker;
pub mod signals;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "process")?;
    parent.add_submodule(&m)?;
    Ok(())
}
