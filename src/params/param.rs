use pyo3::prelude::*;
use pyo3::types::PyNone;

// ---------------------------------------------------------------------------
// ParamTypes — mirrors FastAPI's ParamTypes enum
// ---------------------------------------------------------------------------

#[pyclass(eq, eq_int, hash, frozen, from_py_object)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamTypes {
    #[pyo3(name = "query")]
    Query,
    #[pyo3(name = "header")]
    Header,
    #[pyo3(name = "path")]
    Path,
    #[pyo3(name = "cookie")]
    Cookie,
}

// ---------------------------------------------------------------------------
// Param — base struct carrying FieldInfo-equivalent constraint fields
// ---------------------------------------------------------------------------

/// Base parameter descriptor. Subtypes (`Path`, `Query`, `Header`, `Cookie`)
/// set `in_` to the appropriate variant and may add their own fields.
#[pyclass(subclass)]
#[derive(Debug)]
pub struct Param {
    #[pyo3(get)]
    pub default: Py<PyAny>,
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
    /// Which location this parameter binds to (path / query / header / cookie).
    pub in_: ParamTypes,
}

/// Get Python `None` as `Py<PyAny>`.
fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn none_or(py: Python<'_>, v: Option<Py<PyAny>>) -> Py<PyAny> {
    v.unwrap_or_else(|| py_none(py))
}

/// Format a `Py<PyAny>` for `__repr__` output.
fn repr_of(py: Python<'_>, obj: &Py<PyAny>) -> String {
    match obj.bind(py).repr() {
        Ok(s) => s.to_string(),
        Err(_) => "<object>".to_owned(),
    }
}

impl Param {
    /// Shared constructor used by `Param::new` and every subtype.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        py: Python<'_>,
        in_: ParamTypes,
        default: Option<Py<PyAny>>,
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
            in_,
        }
    }
}

#[pymethods]
impl Param {
    #[new]
    #[pyo3(signature = (
        default = None,
        *,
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
            ParamTypes::Query,
            default,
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

    /// Expose the param location to Python as `in_`.
    #[getter(in_)]
    fn get_in(&self) -> ParamTypes {
        self.in_
    }

    fn __repr__(&self, py: Python<'_>) -> String {
        format!("Param({})", repr_of(py, &self.default))
    }
}

// ---------------------------------------------------------------------------
// Subtypes — thin wrappers that fix `in_` to the right variant
// ---------------------------------------------------------------------------

/// Macro to reduce boilerplate for Param subtypes that share the exact same
/// constructor signature (all except Header, which adds `convert_underscores`).
macro_rules! param_subtype {
    ($name:ident, $variant:expr, doc = $doc:literal) => {
        #[doc = $doc]
        #[pyclass(extends = Param)]
        #[derive(Debug)]
        pub struct $name {}

        #[pymethods]
        impl $name {
            #[new]
            #[pyo3(signature = (
                                                                        default = None,
                                                                        *,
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
            ) -> (Self, Param) {
                let parent = Param::build(
                    py,
                    $variant,
                    default,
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
                ($name {}, parent)
            }

            fn __repr__(self_: PyRef<'_, Self>) -> String {
                let py = self_.py();
                let parent = self_.as_super();
                format!("{}({})", stringify!($name), repr_of(py, &parent.default),)
            }
        }
    };
}

param_subtype!(Path, ParamTypes::Path, doc = "Path parameter descriptor.");
param_subtype!(
    Query,
    ParamTypes::Query,
    doc = "Query parameter descriptor."
);
param_subtype!(
    Cookie,
    ParamTypes::Cookie,
    doc = "Cookie parameter descriptor."
);

// ---------------------------------------------------------------------------
// Header — same as the others but carries `convert_underscores`
// ---------------------------------------------------------------------------

/// Header parameter descriptor.
///
/// Adds `convert_underscores` (default `true`) which, when set, converts
/// `_` in header names to `-` for HTTP header lookup.
#[pyclass(extends = Param)]
#[derive(Debug)]
pub struct Header {
    #[pyo3(get)]
    pub convert_underscores: bool,
}

#[pymethods]
impl Header {
    #[new]
    #[pyo3(signature = (
        default = None,
        *,
        alias = None,
        convert_underscores = true,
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
        alias: Option<String>,
        convert_underscores: bool,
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
    ) -> (Self, Param) {
        let parent = Param::build(
            py,
            ParamTypes::Header,
            default,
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
        (
            Header {
                convert_underscores,
            },
            parent,
        )
    }

    fn __repr__(self_: PyRef<'_, Self>) -> String {
        let py = self_.py();
        let parent = self_.as_super();
        format!("Header({})", repr_of(py, &parent.default))
    }
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ParamTypes>()?;
    m.add_class::<Param>()?;
    m.add_class::<Path>()?;
    m.add_class::<Query>()?;
    m.add_class::<Header>()?;
    m.add_class::<Cookie>()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_types_are_distinct() {
        assert_ne!(ParamTypes::Query, ParamTypes::Path);
        assert_ne!(ParamTypes::Header, ParamTypes::Cookie);
        assert_eq!(ParamTypes::Path, ParamTypes::Path);
    }

    // Param constructors need Python-owned defaults, so these tests run only with
    // `cargo test --features testing --lib`.
    #[test]
    #[cfg(feature = "testing")]
    fn param_defaults() {
        Python::attach(|py| {
            let p = Param::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            assert_eq!(p.in_, ParamTypes::Query);
            assert!(p.alias.is_none());
            assert!(p.include_in_schema);
            assert!(p.default.bind(py).is_none());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn path_sets_in() {
        Python::attach(|py| {
            let (_, parent) = Path::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            assert_eq!(parent.in_, ParamTypes::Path);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn header_convert_underscores_default() {
        Python::attach(|py| {
            let (h, parent) = Header::new(
                py, None, None, true, None, None, None, None, None, None, None, None, None, None,
                None, None, None, true, None,
            );
            assert!(h.convert_underscores);
            assert_eq!(parent.in_, ParamTypes::Header);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn cookie_sets_in() {
        Python::attach(|py| {
            let (_, parent) = Cookie::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            assert_eq!(parent.in_, ParamTypes::Cookie);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_with_constraints() {
        Python::attach(|py| {
            let p = Param::new(
                py,
                None,
                Some("my_alias".to_owned()),
                Some("My Title".to_owned()),
                Some("A description".to_owned()),
                Some(0.0),
                Some(1.0),
                Some(100.0),
                Some(99.0),
                Some(1),
                Some(255),
                Some(r"^\d+$".to_owned()),
                None,
                None,
                None,
                None,
                false,
                None,
            );
            assert_eq!(p.alias.as_deref(), Some("my_alias"));
            assert_eq!(p.gt, Some(0.0));
            assert_eq!(p.le, Some(99.0));
            assert_eq!(p.min_length, Some(1));
            assert!(!p.include_in_schema);
        });
    }

    // ------ Pure Rust tests (no Python needed) ------

    #[test]
    fn param_types_all_four_distinct() {
        let variants = [
            ParamTypes::Query,
            ParamTypes::Header,
            ParamTypes::Path,
            ParamTypes::Cookie,
        ];
        for (i, a) in variants.iter().enumerate() {
            for (j, b) in variants.iter().enumerate() {
                if i == j {
                    assert_eq!(a, b);
                } else {
                    assert_ne!(a, b);
                }
            }
        }
    }

    #[test]
    fn param_types_clone() {
        let original = ParamTypes::Path;
        let cloned = original;
        assert_eq!(original, cloned);
    }

    #[test]
    fn param_types_debug_format() {
        assert_eq!(format!("{:?}", ParamTypes::Query), "Query");
        assert_eq!(format!("{:?}", ParamTypes::Header), "Header");
        assert_eq!(format!("{:?}", ParamTypes::Path), "Path");
        assert_eq!(format!("{:?}", ParamTypes::Cookie), "Cookie");
    }

    #[test]
    fn param_types_hash_all_distinct() {
        use std::collections::HashSet;
        let mut set = HashSet::new();
        set.insert(ParamTypes::Query);
        set.insert(ParamTypes::Header);
        set.insert(ParamTypes::Path);
        set.insert(ParamTypes::Cookie);
        assert_eq!(set.len(), 4);
    }

    // ------ Python-backed tests ------

    #[test]
    #[cfg(feature = "testing")]
    fn query_sets_in() {
        Python::attach(|py| {
            let (_, parent) = Query::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            assert_eq!(parent.in_, ParamTypes::Query);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_default_with_string_value() {
        Python::attach(|py| {
            let default: Py<PyAny> = "hello".into_pyobject(py).unwrap().unbind().into();
            let p = Param::new(
                py,
                Some(default),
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
            let val: String = p.default.extract(py).unwrap();
            assert_eq!(val, "hello");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_default_with_int_value() {
        Python::attach(|py| {
            let default: Py<PyAny> = 42_i64.into_pyobject(py).unwrap().unbind().into();
            let p = Param::new(
                py,
                Some(default),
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
            let val: i64 = p.default.extract(py).unwrap();
            assert_eq!(val, 42);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_alias_title_description() {
        Python::attach(|py| {
            let p = Param::new(
                py,
                None,
                Some("q".to_owned()),
                Some("Query Param".to_owned()),
                Some("A query parameter".to_owned()),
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
            assert_eq!(p.alias.as_deref(), Some("q"));
            assert_eq!(p.title.as_deref(), Some("Query Param"));
            assert_eq!(p.description.as_deref(), Some("A query parameter"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_all_numeric_constraints() {
        Python::attach(|py| {
            let p = Param::new(
                py,
                None,
                None,
                None,
                None,
                Some(0.0),   // gt
                Some(1.0),   // ge
                Some(100.0), // lt
                Some(99.0),  // le
                Some(2),     // min_length
                Some(50),    // max_length
                Some(r"^[a-z]+$".to_owned()),
                None,
                None,
                None,
                None,
                true,
                None,
            );
            assert_eq!(p.gt, Some(0.0));
            assert_eq!(p.ge, Some(1.0));
            assert_eq!(p.lt, Some(100.0));
            assert_eq!(p.le, Some(99.0));
            assert_eq!(p.min_length, Some(2));
            assert_eq!(p.max_length, Some(50));
            assert_eq!(p.pattern.as_deref(), Some(r"^[a-z]+$"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_include_in_schema_false() {
        Python::attach(|py| {
            let p = Param::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, false, None,
            );
            assert!(!p.include_in_schema);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn header_convert_underscores_false() {
        Python::attach(|py| {
            let (h, parent) = Header::new(
                py, None, None, false, None, None, None, None, None, None, None, None, None, None,
                None, None, None, true, None,
            );
            assert!(!h.convert_underscores);
            assert_eq!(parent.in_, ParamTypes::Header);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn path_with_alias() {
        Python::attach(|py| {
            let (_, parent) = Path::new(
                py,
                None,
                Some("item_id".to_owned()),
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
            assert_eq!(parent.in_, ParamTypes::Path);
            assert_eq!(parent.alias.as_deref(), Some("item_id"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn cookie_with_constraints() {
        Python::attach(|py| {
            let (_, parent) = Cookie::new(
                py,
                None,
                None,
                None,
                None,
                Some(0.0), // gt
                None,
                Some(100.0), // lt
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
            assert_eq!(parent.in_, ParamTypes::Cookie);
            assert_eq!(parent.gt, Some(0.0));
            assert_eq!(parent.lt, Some(100.0));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_repr_with_none_default() {
        Python::attach(|py| {
            let p = Param::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            let r = p.__repr__(py);
            assert_eq!(r, "Param(None)");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_repr_with_int_default() {
        Python::attach(|py| {
            let default: Py<PyAny> = 1_i64.into_pyobject(py).unwrap().unbind().into();
            let p = Param::new(
                py,
                Some(default),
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
            let r = p.__repr__(py);
            assert_eq!(r, "Param(1)");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_discriminator_field() {
        Python::attach(|py| {
            let p = Param::new(
                py,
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
                Some("type".to_owned()),
                None,
                None,
                None,
                true,
                None,
            );
            assert_eq!(p.discriminator.as_deref(), Some("type"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_none_optional_fields() {
        Python::attach(|py| {
            let p = Param::new(
                py, None, None, None, None, None, None, None, None, None, None, None, None, None,
                None, None, true, None,
            );
            assert!(p.alias.is_none());
            assert!(p.title.is_none());
            assert!(p.description.is_none());
            assert!(p.gt.is_none());
            assert!(p.ge.is_none());
            assert!(p.lt.is_none());
            assert!(p.le.is_none());
            assert!(p.min_length.is_none());
            assert!(p.max_length.is_none());
            assert!(p.pattern.is_none());
            assert!(p.discriminator.is_none());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_default_with_bool_value() {
        Python::attach(|py| {
            let default: Py<PyAny> = true
                .into_pyobject(py)
                .unwrap()
                .to_owned()
                .into_any()
                .unbind();
            let p = Param::new(
                py,
                Some(default),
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
            let val: bool = p.default.extract(py).unwrap();
            assert!(val);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn param_ge_le_constraints() {
        Python::attach(|py| {
            let p = Param::new(
                py,
                None,
                None,
                None,
                None,
                None,
                Some(5.0), // ge
                None,
                Some(10.0), // le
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
            assert_eq!(p.ge, Some(5.0));
            assert_eq!(p.le, Some(10.0));
        });
    }
}
