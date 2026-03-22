#[cfg(unix)]
pub mod arbiter;
pub mod signals;
#[cfg(unix)]
pub mod worker;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "process")?;
    #[cfg(unix)]
    {
        arbiter::register(&m)?;
        worker::register(&m)?;
    }
    signals::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
