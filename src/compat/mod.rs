mod model_field;
mod schema;
mod shared;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "compat")?;
    model_field::register(&m)?;
    schema::register(&m)?;
    shared::register(&m)?;
    parent.add_submodule(&m)?;
    Ok(())
}
