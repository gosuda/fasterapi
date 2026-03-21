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

    #[test]
    fn dependant_tracks_security_scopes() {
        let dependant = Dependant::new(
            Some("/items/{item_id}".to_owned()),
            None,
            Some("endpoint".to_owned()),
            Some(vec!["items:read".to_owned(), "items:write".to_owned()]),
            false,
        );

        assert_eq!(dependant.path.as_deref(), Some("/items/{item_id}"));
        assert_eq!(dependant.name.as_deref(), Some("endpoint"));
        assert!(!dependant.use_cache);
        assert_eq!(
            dependant.security_scopes.as_ref().map(Vec::as_slice),
            Some(["items:read".to_owned(), "items:write".to_owned()].as_slice()),
        );
        assert_eq!(
            dependant.security_scopes_str.as_deref(),
            Some("items:read items:write"),
        );
        assert!(dependant.dependencies.is_empty());
    }
}
