pub mod api_key;
pub mod http;
pub mod oauth2;
pub mod openid;

use pyo3::prelude::*;

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "security")?;
    parent.add_submodule(&m)?;
    Ok(())
}
