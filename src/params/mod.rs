pub mod body;
pub mod depends;
pub mod param;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "params")?;
    param::register(&m)?;
    body::register(&m)?;
    depends::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
