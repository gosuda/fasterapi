pub mod application;
pub mod router;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "app")?;
    application::register(&m)?;
    router::register(&m)?;
    m.add("FastAPI", m.getattr("FasterAPI")?)?;
    parent.add_submodule(&m)?;
    Ok(())
}
