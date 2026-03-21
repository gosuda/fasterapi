use pyo3::prelude::*;

/// `FasterAPI`: A faster `FastAPI` drop-in replacement, implemented in Rust.
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", "0.1.0")?;
    Ok(())
}
