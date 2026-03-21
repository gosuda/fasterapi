pub mod arbiter;
pub mod signals;
pub mod worker;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "process")?;
    arbiter::register(&m)?;
    worker::register(&m)?;
    signals::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
