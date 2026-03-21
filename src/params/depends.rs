use pyo3::prelude::*;
use pyo3::types::PyNone;

// ---------------------------------------------------------------------------
// Depends — dependency injection descriptor
// ---------------------------------------------------------------------------

/// Declares a dependency that the DI solver must resolve before calling the
/// endpoint. When `use_cache` is `true` (default), a dependency that has
/// already been resolved in the current request is reused rather than
/// invoked again.
#[pyclass(frozen, subclass)]
#[derive(Debug)]
pub struct Depends {
    #[pyo3(get)]
    pub dependency: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub use_cache: bool,
}

#[pymethods]
impl Depends {
    #[new]
    #[pyo3(signature = (dependency=None, *, use_cache=true))]
    fn new(dependency: Option<Py<PyAny>>, use_cache: bool) -> Self {
        Self {
            dependency,
            use_cache,
        }
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        let dep_repr = match &self.dependency {
            Some(d) => match d.bind(py).repr() {
                Ok(s) => s.to_string(),
                Err(_) => "<object>".to_owned(),
            },
            None => "None".to_owned(),
        };
        format!(
            "Depends(dependency={dep_repr}, use_cache={})",
            self.use_cache
        )
    }

    fn __hash__(&self, py: Python<'_>) -> PyResult<isize> {
        let dep: Bound<'_, PyAny> = match &self.dependency {
            Some(d) => d.bind(py).clone(),
            None => PyNone::get(py).to_owned().into_any(),
        };
        let cache: Bound<'_, PyAny> = self.use_cache.into_pyobject(py)?.to_owned().into_any();
        (&dep, &cache).into_pyobject(py)?.hash()
    }
}

// ---------------------------------------------------------------------------
// Security — Depends subtype that carries OAuth2 scopes
// ---------------------------------------------------------------------------

/// Like `Depends`, but additionally carries OAuth2/OIDC `scopes` for
/// security scheme integration.
#[pyclass(frozen, extends = Depends)]
#[derive(Debug)]
pub struct Security {
    #[pyo3(get)]
    pub scopes: Option<Vec<String>>,
}

#[pymethods]
impl Security {
    #[new]
    #[pyo3(signature = (dependency=None, *, scopes=None, use_cache=true))]
    fn new(
        dependency: Option<Py<PyAny>>,
        scopes: Option<Vec<String>>,
        use_cache: bool,
    ) -> (Self, Depends) {
        (
            Security { scopes },
            Depends {
                dependency,
                use_cache,
            },
        )
    }

    fn __repr__(&self) -> String {
        let scopes_repr = match &self.scopes {
            Some(s) => format!("{s:?}"),
            None => "None".to_owned(),
        };
        format!("Security(scopes={scopes_repr})")
    }
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Depends>()?;
    m.add_class::<Security>()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depends_defaults() {
        let d = Depends::new(None, true);
        assert!(d.dependency.is_none());
        assert!(d.use_cache);
    }

    #[test]
    fn depends_no_cache() {
        let d = Depends::new(None, false);
        assert!(!d.use_cache);
    }

    // Interpreter-dependent cases live behind the `testing` feature.
    #[test]
    #[cfg(feature = "testing")]
    fn depends_with_dependency() {
        Python::try_attach(|py| {
            let obj: Py<PyAny> = 42_i64.into_pyobject(py).unwrap().unbind().into();
            let d = Depends::new(Some(obj), true);
            assert!(d.dependency.is_some());
            let val: i64 = d.dependency.unwrap().extract(py).unwrap();
            assert_eq!(val, 42);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_hash_deterministic() {
        Python::try_attach(|py| {
            let d1 = Depends::new(None, true);
            let d2 = Depends::new(None, true);
            assert_eq!(d1.__hash__(py).unwrap(), d2.__hash__(py).unwrap());
        });
    }

    #[test]
    fn security_defaults() {
        let (sec, dep) = Security::new(None, None, true);
        assert!(sec.scopes.is_none());
        assert!(dep.dependency.is_none());
        assert!(dep.use_cache);
    }

    #[test]
    fn security_with_scopes() {
        let (sec, dep) = Security::new(
            None,
            Some(vec!["read".to_owned(), "write".to_owned()]),
            false,
        );
        let scopes = sec.scopes.unwrap();
        assert_eq!(scopes, vec!["read", "write"]);
        assert!(!dep.use_cache);
    }
}
