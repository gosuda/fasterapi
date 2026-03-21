use pyo3::prelude::*;
use pyo3::types::PyNone;

// ---------------------------------------------------------------------------
// Body — base struct for request-body parameter descriptors
// ---------------------------------------------------------------------------

/// Request body descriptor.
///
/// Carries the same FieldInfo-like constraint fields as `Param`, plus
/// `embed` and `media_type` for body-specific behaviour. Subtypes `Form`
/// and `File` override `media_type` defaults.
#[pyclass(subclass)]
#[derive(Debug)]
pub struct Body {
    #[pyo3(get)]
    pub default: Py<PyAny>,
    #[pyo3(get)]
    pub embed: bool,
    #[pyo3(get)]
    pub media_type: String,
    #[pyo3(get)]
    pub alias: Option<String>,
    #[pyo3(get)]
    pub title: Option<String>,
    #[pyo3(get)]
    pub description: Option<String>,
    #[pyo3(get)]
    pub gt: Option<f64>,
    #[pyo3(get)]
    pub ge: Option<f64>,
    #[pyo3(get)]
    pub lt: Option<f64>,
    #[pyo3(get)]
    pub le: Option<f64>,
    #[pyo3(get)]
    pub min_length: Option<usize>,
    #[pyo3(get)]
    pub max_length: Option<usize>,
    #[pyo3(get)]
    pub pattern: Option<String>,
    #[pyo3(get)]
    pub discriminator: Option<String>,
    #[pyo3(get)]
    pub deprecated: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub include_in_schema: bool,
    #[pyo3(get)]
    pub json_schema_extra: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub examples: Option<Py<PyAny>>,
    #[pyo3(get)]
    pub openapi_examples: Option<Py<PyAny>>,
}

fn none_or(py: Python<'_>, v: Option<Py<PyAny>>) -> Py<PyAny> {
    v.unwrap_or_else(|| PyNone::get(py).to_owned().into_any().unbind())
}

/// Format a `Py<PyAny>` for `__repr__` output.
fn repr_of(py: Python<'_>, obj: &Py<PyAny>) -> String {
    match obj.bind(py).repr() {
        Ok(s) => s.to_string(),
        Err(_) => "<object>".to_owned(),
    }
}

impl Body {
    /// Shared constructor used by `Body::new`, `Form`, and `File`.
    #[allow(clippy::too_many_arguments)]
    fn build(
        py: Python<'_>,
        default: Option<Py<PyAny>>,
        embed: bool,
        media_type: &str,
        alias: Option<String>,
        title: Option<String>,
        description: Option<String>,
        gt: Option<f64>,
        ge: Option<f64>,
        lt: Option<f64>,
        le: Option<f64>,
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<String>,
        discriminator: Option<String>,
        examples: Option<Py<PyAny>>,
        openapi_examples: Option<Py<PyAny>>,
        deprecated: Option<Py<PyAny>>,
        include_in_schema: bool,
        json_schema_extra: Option<Py<PyAny>>,
    ) -> Self {
        Self {
            default: none_or(py, default),
            embed,
            media_type: media_type.to_owned(),
            alias,
            title,
            description,
            gt,
            ge,
            lt,
            le,
            min_length,
            max_length,
            pattern,
            discriminator,
            deprecated,
            include_in_schema,
            json_schema_extra,
            examples,
            openapi_examples,
        }
    }
}

#[pymethods]
impl Body {
    #[new]
    #[pyo3(signature = (
        default = None,
        *,
        embed = false,
        media_type = "application/json",
        alias = None,
        title = None,
        description = None,
        gt = None,
        ge = None,
        lt = None,
        le = None,
        min_length = None,
        max_length = None,
        pattern = None,
        discriminator = None,
        examples = None,
        openapi_examples = None,
        deprecated = None,
        include_in_schema = true,
        json_schema_extra = None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        default: Option<Py<PyAny>>,
        embed: bool,
        media_type: &str,
        alias: Option<String>,
        title: Option<String>,
        description: Option<String>,
        gt: Option<f64>,
        ge: Option<f64>,
        lt: Option<f64>,
        le: Option<f64>,
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<String>,
        discriminator: Option<String>,
        examples: Option<Py<PyAny>>,
        openapi_examples: Option<Py<PyAny>>,
        deprecated: Option<Py<PyAny>>,
        include_in_schema: bool,
        json_schema_extra: Option<Py<PyAny>>,
    ) -> Self {
        Self::build(
            py,
            default,
            embed,
            media_type,
            alias,
            title,
            description,
            gt,
            ge,
            lt,
            le,
            min_length,
            max_length,
            pattern,
            discriminator,
            examples,
            openapi_examples,
            deprecated,
            include_in_schema,
            json_schema_extra,
        )
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!("Body({})", repr_of(py, &self.default))
    }
}

// ---------------------------------------------------------------------------
// Form — Body subtype with form-urlencoded default media type
// ---------------------------------------------------------------------------

/// Form data descriptor (`application/x-www-form-urlencoded`).
#[pyclass(extends = Body, subclass)]
#[derive(Debug)]
pub struct Form {}

#[pymethods]
impl Form {
    #[new]
    #[pyo3(signature = (
        default = None,
        *,
        embed = false,
        media_type = "application/x-www-form-urlencoded",
        alias = None,
        title = None,
        description = None,
        gt = None,
        ge = None,
        lt = None,
        le = None,
        min_length = None,
        max_length = None,
        pattern = None,
        discriminator = None,
        examples = None,
        openapi_examples = None,
        deprecated = None,
        include_in_schema = true,
        json_schema_extra = None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        default: Option<Py<PyAny>>,
        embed: bool,
        media_type: &str,
        alias: Option<String>,
        title: Option<String>,
        description: Option<String>,
        gt: Option<f64>,
        ge: Option<f64>,
        lt: Option<f64>,
        le: Option<f64>,
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<String>,
        discriminator: Option<String>,
        examples: Option<Py<PyAny>>,
        openapi_examples: Option<Py<PyAny>>,
        deprecated: Option<Py<PyAny>>,
        include_in_schema: bool,
        json_schema_extra: Option<Py<PyAny>>,
    ) -> (Self, Body) {
        let parent = Body::build(
            py,
            default,
            embed,
            media_type,
            alias,
            title,
            description,
            gt,
            ge,
            lt,
            le,
            min_length,
            max_length,
            pattern,
            discriminator,
            examples,
            openapi_examples,
            deprecated,
            include_in_schema,
            json_schema_extra,
        );
        (Form {}, parent)
    }

    fn __repr__(self_: PyRef<'_, Self>) -> String {
        let py = self_.py();
        let body = self_.as_super();
        format!("Form({})", repr_of(py, &body.default))
    }
}

// ---------------------------------------------------------------------------
// File — Form subtype with multipart/form-data default media type
// ---------------------------------------------------------------------------

/// File upload descriptor (`multipart/form-data`).
#[pyclass(extends = Form)]
#[derive(Debug)]
pub struct File {}

#[pymethods]
impl File {
    #[new]
    #[pyo3(signature = (
        default = None,
        *,
        embed = false,
        media_type = "multipart/form-data",
        alias = None,
        title = None,
        description = None,
        gt = None,
        ge = None,
        lt = None,
        le = None,
        min_length = None,
        max_length = None,
        pattern = None,
        discriminator = None,
        examples = None,
        openapi_examples = None,
        deprecated = None,
        include_in_schema = true,
        json_schema_extra = None,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        default: Option<Py<PyAny>>,
        embed: bool,
        media_type: &str,
        alias: Option<String>,
        title: Option<String>,
        description: Option<String>,
        gt: Option<f64>,
        ge: Option<f64>,
        lt: Option<f64>,
        le: Option<f64>,
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<String>,
        discriminator: Option<String>,
        examples: Option<Py<PyAny>>,
        openapi_examples: Option<Py<PyAny>>,
        deprecated: Option<Py<PyAny>>,
        include_in_schema: bool,
        json_schema_extra: Option<Py<PyAny>>,
    ) -> PyClassInitializer<Self> {
        let body = Body::build(
            py,
            default,
            embed,
            media_type,
            alias,
            title,
            description,
            gt,
            ge,
            lt,
            le,
            min_length,
            max_length,
            pattern,
            discriminator,
            examples,
            openapi_examples,
            deprecated,
            include_in_schema,
            json_schema_extra,
        );
        PyClassInitializer::from(body)
            .add_subclass(Form {})
            .add_subclass(File {})
    }

    fn __repr__(self_: PyRef<'_, Self>) -> String {
        let py = self_.py();
        // File -> Form -> Body: walk two levels up.
        let body = self_.as_super().as_super();
        format!("File({})", repr_of(py, &body.default))
    }
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Body>()?;
    m.add_class::<Form>()?;
    m.add_class::<File>()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    fn body_defaults() {
        Python::try_attach(|py| {
            let b = Body::new(
                py,
                None,
                false,
                "application/json",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
            );
            assert_eq!(b.media_type, "application/json");
            assert!(!b.embed);
            assert!(b.include_in_schema);
            assert!(b.default.bind(py).is_none());
        });
    }

    #[test]
    fn form_defaults() {
        Python::try_attach(|py| {
            let (_, parent) = Form::new(
                py,
                None,
                false,
                "application/x-www-form-urlencoded",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
            );
            assert_eq!(parent.media_type, "application/x-www-form-urlencoded");
            assert!(!parent.embed);
        });
    }

    #[test]
    fn body_with_constraints() {
        Python::try_attach(|py| {
            let b = Body::new(
                py,
                None,
                true,
                "text/plain",
                Some("body_alias".to_owned()),
                Some("Title".to_owned()),
                None,
                Some(0.0),
                None,
                Some(100.0),
                None,
                Some(1),
                Some(1000),
                None,
                None,
                None,
                None,
                None,
                false,
                None,
            );
            assert!(b.embed);
            assert_eq!(b.media_type, "text/plain");
            assert_eq!(b.alias.as_deref(), Some("body_alias"));
            assert_eq!(b.gt, Some(0.0));
            assert_eq!(b.lt, Some(100.0));
            assert!(!b.include_in_schema);
        });
    }
}
