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
    #[pyo3(get)]
    pub scope: Option<String>,
}

#[pymethods]
impl Depends {
    #[new]
    #[pyo3(signature = (dependency=None, *, use_cache=true, scope=None))]
    fn new(dependency: Option<Py<PyAny>>, use_cache: bool, scope: Option<String>) -> Self {
        Self {
            dependency,
            use_cache,
            scope,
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
            "Depends(dependency={dep_repr}, use_cache={}, scope={:?})",
            self.use_cache, self.scope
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
                scope: None,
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
        let d = Depends::new(None, true, None);
        assert!(d.dependency.is_none());
        assert!(d.use_cache);
    }

    #[test]
    fn depends_no_cache() {
        let d = Depends::new(None, false, None);
        assert!(!d.use_cache);
    }

    // Interpreter-dependent cases live behind the `testing` feature.
    #[test]
    #[cfg(feature = "testing")]
    fn depends_with_dependency() {
        Python::try_attach(|py| {
            let obj: Py<PyAny> = 42_i64.into_pyobject(py).unwrap().unbind().into();
            let d = Depends::new(Some(obj), true, None);
            assert!(d.dependency.is_some());
            let val: i64 = d.dependency.unwrap().extract(py).unwrap();
            assert_eq!(val, 42);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_hash_deterministic() {
        Python::try_attach(|py| {
            let d1 = Depends::new(None, true, None);
            let d2 = Depends::new(None, true, None);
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

    // ------ Additional pure Rust tests ------

    #[test]
    fn depends_dependency_is_none() {
        let d = Depends::new(None, true, None);
        assert!(d.dependency.is_none());
    }

    #[test]
    fn security_scopes_empty_vec() {
        let (sec, dep) = Security::new(None, Some(vec![]), true);
        assert_eq!(sec.scopes, Some(vec![]));
        assert!(dep.use_cache);
    }

    #[test]
    fn security_scopes_single() {
        let (sec, _) = Security::new(None, Some(vec!["read".to_owned()]), true);
        let scopes = sec.scopes.unwrap();
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes[0], "read");
    }

    #[test]
    fn security_scopes_three() {
        let (sec, dep) = Security::new(
            None,
            Some(vec![
                "read".to_owned(),
                "write".to_owned(),
                "admin".to_owned(),
            ]),
            false,
        );
        let scopes = sec.scopes.unwrap();
        assert_eq!(scopes.len(), 3);
        assert_eq!(scopes, vec!["read", "write", "admin"]);
        assert!(!dep.use_cache);
    }

    #[test]
    fn security_inherits_depends_use_cache_false() {
        let (_, dep) = Security::new(None, None, false);
        assert!(!dep.use_cache);
    }

    #[test]
    fn security_dependency_is_none() {
        let (_, dep) = Security::new(None, None, true);
        assert!(dep.dependency.is_none());
    }

    #[test]
    fn depends_frozen_fields_accessible() {
        // Verify the struct fields are accessible (pyclass(frozen) makes them immutable
        // from Python; from Rust we can still read them).
        let d = Depends::new(None, true, None);
        let _ = d.use_cache;
        let _ = &d.dependency;
    }

    // ------ Python-backed tests ------

    #[test]
    #[cfg(feature = "testing")]
    fn depends_with_python_callable() {
        Python::try_attach(|py| {
            let func = py.eval(c"lambda: 42", None, None).unwrap().unbind();
            let d = Depends::new(Some(func), true, None);
            assert!(d.dependency.is_some());
            // Call it and verify it returns 42.
            let result: i64 = d
                .dependency
                .unwrap()
                .call0(py)
                .unwrap()
                .extract(py)
                .unwrap();
            assert_eq!(result, 42);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_hash_differs_with_cache_flag() {
        Python::try_attach(|py| {
            let d1 = Depends::new(None, true, None);
            let d2 = Depends::new(None, false, None);
            assert_ne!(d1.__hash__(py).unwrap(), d2.__hash__(py).unwrap());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_hash_same_dep_same_cache() {
        Python::try_attach(|py| {
            let obj1: Py<PyAny> = 42_i64.into_pyobject(py).unwrap().unbind().into();
            let obj2: Py<PyAny> = 42_i64.into_pyobject(py).unwrap().unbind().into();
            let d1 = Depends::new(Some(obj1), true, None);
            let d2 = Depends::new(Some(obj2), true, None);
            assert_eq!(d1.__hash__(py).unwrap(), d2.__hash__(py).unwrap());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_repr_none_dep() {
        Python::try_attach(|py| {
            let d = Depends::new(None, true, None);
            let r = d.__repr__(py);
            assert!(r.contains("None"), "repr should contain None: {r}");
            assert!(
                r.contains("True") || r.contains("true"),
                "repr should contain cache flag: {r}"
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn depends_repr_use_cache_false() {
        Python::try_attach(|py| {
            let d = Depends::new(None, false, None);
            let r = d.__repr__(py);
            assert!(
                r.contains("False") || r.contains("false"),
                "repr should contain False: {r}"
            );
        });
    }

    #[test]
    fn security_repr_with_scopes() {
        let (sec, _) = Security::new(None, Some(vec!["read".to_owned()]), true);
        let r = sec.__repr__();
        assert!(r.contains("Security"), "repr should contain Security: {r}");
        assert!(r.contains("read"), "repr should contain scope: {r}");
    }

    #[test]
    fn security_repr_no_scopes() {
        let (sec, _) = Security::new(None, None, true);
        let r = sec.__repr__();
        assert!(r.contains("None"), "repr should contain None: {r}");
    }
}
