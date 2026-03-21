use pyo3::prelude::*;

fn format_security_scopes(scopes: Option<&Vec<String>>) -> Option<String> {
    scopes
        .filter(|items| !items.is_empty())
        .map(|items| items.join(" "))
}

#[pyclass]
pub struct Dependant {
    #[pyo3(get)]
    pub path: Option<String>,
    #[pyo3(get)]
    pub call: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub name: Option<String>,
    #[pyo3(get)]
    pub path_params: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub query_params: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub header_params: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub cookie_params: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub body_params: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub dependencies: Vec<Py<Dependant>>,
    #[pyo3(get)]
    pub security_requirements: Vec<Py<PyAny>>,
    #[pyo3(get)]
    pub use_cache: bool,
    #[pyo3(get)]
    pub security_scopes: Option<Vec<String>>,
    #[pyo3(get)]
    pub security_scopes_str: Option<String>,
}

impl Dependant {
    pub fn new(
        path: Option<String>,
        call: Option<Py<PyAny>>,
        name: Option<String>,
        security_scopes: Option<Vec<String>>,
        use_cache: bool,
    ) -> Self {
        let security_scopes_str = format_security_scopes(security_scopes.as_ref());
        Self {
            path,
            call,
            name,
            path_params: Vec::new(),
            query_params: Vec::new(),
            header_params: Vec::new(),
            cookie_params: Vec::new(),
            body_params: Vec::new(),
            dependencies: Vec::new(),
            security_requirements: Vec::new(),
            use_cache,
            security_scopes,
            security_scopes_str,
        }
    }
}

#[pymethods]
impl Dependant {
    #[new]
    #[pyo3(signature = (path=None, call=None, name=None, security_scopes=None, use_cache=true))]
    fn py_new(
        path: Option<String>,
        call: Option<Py<PyAny>>,
        name: Option<String>,
        security_scopes: Option<Vec<String>>,
        use_cache: bool,
    ) -> Self {
        Self::new(path, call, name, security_scopes, use_cache)
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        let call_repr = self.call.as_ref().map_or_else(
            || "None".to_owned(),
            |call| match call.bind(py).repr() {
                Ok(repr) => repr.to_string(),
                Err(_) => "<callable>".to_owned(),
            },
        );
        format!(
            "Dependant(name={:?}, path={:?}, call={}, dependencies={})",
            self.name,
            self.path,
            call_repr,
            self.dependencies.len(),
        )
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Dependant>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // format_security_scopes (pure Rust)
    // -----------------------------------------------------------------------

    #[test]
    fn format_security_scopes_none_returns_none() {
        assert_eq!(format_security_scopes(None), None);
    }

    #[test]
    fn format_security_scopes_empty_vec_returns_none() {
        let empty: Vec<String> = vec![];
        assert_eq!(format_security_scopes(Some(&empty)), None);
    }

    #[test]
    fn format_security_scopes_single_scope() {
        let scopes = vec!["read".to_owned()];
        assert_eq!(format_security_scopes(Some(&scopes)), Some("read".to_owned()));
    }

    #[test]
    fn format_security_scopes_multiple_scopes_joined_with_space() {
        let scopes = vec!["read".to_owned(), "write".to_owned(), "admin".to_owned()];
        assert_eq!(
            format_security_scopes(Some(&scopes)),
            Some("read write admin".to_owned()),
        );
    }

    // -----------------------------------------------------------------------
    // Dependant::new (pure Rust)
    // -----------------------------------------------------------------------

    #[test]
    fn dependant_new_defaults_all_vecs_empty() {
        let d = Dependant::new(None, None, None, None, true);
        assert!(d.path.is_none());
        assert!(d.call.is_none());
        assert!(d.name.is_none());
        assert!(d.path_params.is_empty());
        assert!(d.query_params.is_empty());
        assert!(d.header_params.is_empty());
        assert!(d.cookie_params.is_empty());
        assert!(d.body_params.is_empty());
        assert!(d.dependencies.is_empty());
        assert!(d.security_requirements.is_empty());
        assert!(d.use_cache);
        assert!(d.security_scopes.is_none());
        assert!(d.security_scopes_str.is_none());
    }

    #[test]
    fn dependant_new_use_cache_false() {
        let d = Dependant::new(None, None, None, None, false);
        assert!(!d.use_cache);
    }

    #[test]
    fn dependant_new_with_path_and_name() {
        let d = Dependant::new(
            Some("/items/{item_id}".to_owned()),
            None,
            Some("get_item".to_owned()),
            None,
            true,
        );
        assert_eq!(d.path.as_deref(), Some("/items/{item_id}"));
        assert_eq!(d.name.as_deref(), Some("get_item"));
    }

    #[test]
    fn dependant_tracks_security_scopes() {
        let d = Dependant::new(
            Some("/items/{item_id}".to_owned()),
            None,
            Some("endpoint".to_owned()),
            Some(vec!["items:read".to_owned(), "items:write".to_owned()]),
            false,
        );

        assert_eq!(d.path.as_deref(), Some("/items/{item_id}"));
        assert_eq!(d.name.as_deref(), Some("endpoint"));
        assert!(!d.use_cache);
        assert_eq!(
            d.security_scopes.as_ref().map(Vec::as_slice),
            Some(["items:read".to_owned(), "items:write".to_owned()].as_slice()),
        );
        assert_eq!(
            d.security_scopes_str.as_deref(),
            Some("items:read items:write"),
        );
        assert!(d.dependencies.is_empty());
    }

    #[test]
    fn dependant_empty_scopes_produce_none_scopes_str() {
        let d = Dependant::new(
            None,
            None,
            None,
            Some(vec![]),
            true,
        );
        // Empty vec is stored, but scopes_str is None because format_security_scopes
        // filters out empty vecs.
        assert!(d.security_scopes.is_some());
        assert!(d.security_scopes_str.is_none());
    }

    // -----------------------------------------------------------------------
    // Python-backed tests (Dependant.__repr__, PyO3 construction)
    // -----------------------------------------------------------------------

    #[test]
    #[cfg(feature = "testing")]
    fn dependant_repr_no_call() {
        Python::attach(|py| {
            let d = Py::new(
                py,
                Dependant::new(
                    Some("/test".to_owned()),
                    None,
                    Some("ep".to_owned()),
                    None,
                    true,
                ),
            )
            .unwrap();
            let repr = d.borrow(py).__repr__(py);
            assert!(repr.contains("name=Some(\"ep\")"), "repr={repr}");
            assert!(repr.contains("path=Some(\"/test\")"), "repr={repr}");
            assert!(repr.contains("call=None"), "repr={repr}");
            assert!(repr.contains("dependencies=0"), "repr={repr}");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn dependant_repr_with_callable() {
        Python::attach(|py| {
            let func = py.eval(c"lambda: None", None, None).unwrap();
            let d = Py::new(
                py,
                Dependant::new(
                    None,
                    Some(func.unbind()),
                    Some("dep".to_owned()),
                    None,
                    false,
                ),
            )
            .unwrap();
            let repr = d.borrow(py).__repr__(py);
            // call repr should contain '<function' for a lambda
            assert!(repr.contains("<function"), "repr={repr}");
            assert!(repr.contains("dependencies=0"), "repr={repr}");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn dependant_py_new_defaults_match_signature() {
        // Verify py_new with default args matches Dependant::new defaults.
        Python::attach(|py| {
            let d = Dependant::py_new(None, None, None, None, true);
            let d = Py::new(py, d).unwrap();
            let borrowed = d.borrow(py);
            assert!(borrowed.use_cache);
            assert!(borrowed.path.is_none());
            assert!(borrowed.call.is_none());
            assert!(borrowed.path_params.is_empty());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn dependant_push_params() {
        Python::attach(|py| {
            let mut d = Dependant::new(None, None, None, None, true);
            let obj1 = py.eval(c"42", None, None).unwrap().unbind();
            let obj2 = py.eval(c"'hello'", None, None).unwrap().unbind();
            let obj3 = py.eval(c"True", None, None).unwrap().unbind();
            let obj4 = py.eval(c"3.14", None, None).unwrap().unbind();
            let obj5 = py.eval(c"b'data'", None, None).unwrap().unbind();

            d.path_params.push(obj1);
            d.query_params.push(obj2);
            d.header_params.push(obj3);
            d.cookie_params.push(obj4);
            d.body_params.push(obj5);

            assert_eq!(d.path_params.len(), 1);
            assert_eq!(d.query_params.len(), 1);
            assert_eq!(d.header_params.len(), 1);
            assert_eq!(d.cookie_params.len(), 1);
            assert_eq!(d.body_params.len(), 1);

            let val: i64 = d.path_params[0].extract(py).unwrap();
            assert_eq!(val, 42);
        });
    }
}
