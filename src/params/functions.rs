//! Factory functions for parameter descriptors.
//!
//! Each function creates an instance of the corresponding param class,
//! mirroring FastAPI's `param_functions.py`. Python users call `Path()`,
//! `Query()`, etc. — these return instances of the respective param classes.

use pyo3::PyClassInitializer;
use pyo3::prelude::*;

use super::body::{Body, File, Form};
use super::depends::{Depends, Security};
use super::param::{Cookie, Header, Param, ParamTypes, Path, Query};

// ---------------------------------------------------------------------------
// Path / Query / Cookie — identical constructor signatures, only the
// ParamTypes variant differs.
// ---------------------------------------------------------------------------

/// Generate a factory `#[pyfunction]` for a simple `Param` subtype (no extra
/// fields beyond the base `Param`).
macro_rules! simple_param_factory {
    ($rust_fn:ident, $py_name:literal, $cls:ident, $variant:expr) => {
        #[pyfunction(name = $py_name)]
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
        fn $rust_fn(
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
        ) -> PyResult<Py<$cls>> {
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
            Py::new(py, ($cls {}, parent))
        }
    };
}

simple_param_factory!(create_path, "Path", Path, ParamTypes::Path);
simple_param_factory!(create_query, "Query", Query, ParamTypes::Query);
simple_param_factory!(create_cookie, "Cookie", Cookie, ParamTypes::Cookie);

// ---------------------------------------------------------------------------
// Header — same as above but adds `convert_underscores`
// ---------------------------------------------------------------------------

#[pyfunction(name = "Header")]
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
fn create_header(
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
) -> PyResult<Py<Header>> {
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
    Py::new(
        py,
        (
            Header {
                convert_underscores,
            },
            parent,
        ),
    )
}

// ---------------------------------------------------------------------------
// Body
// ---------------------------------------------------------------------------

#[pyfunction(name = "Body")]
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
fn create_body(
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
) -> PyResult<Py<Body>> {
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
    Py::new(py, body)
}

// ---------------------------------------------------------------------------
// Form — Body subtype with form-urlencoded default media type
// ---------------------------------------------------------------------------

#[pyfunction(name = "Form")]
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
fn create_form(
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
) -> PyResult<Py<Form>> {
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
    Py::new(py, (Form {}, body))
}

// ---------------------------------------------------------------------------
// File — Form subtype with multipart/form-data default media type
// ---------------------------------------------------------------------------

#[pyfunction(name = "File")]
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
fn create_file(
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
) -> PyResult<Py<File>> {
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
    // File -> Form -> Body: three-level hierarchy requires PyClassInitializer.
    let init = PyClassInitializer::from(body)
        .add_subclass(Form {})
        .add_subclass(File {});
    Py::new(py, init)
}

// ---------------------------------------------------------------------------
// Depends
// ---------------------------------------------------------------------------

#[pyfunction(name = "Depends")]
#[pyo3(signature = (dependency = None, *, use_cache = true))]
fn create_depends(
    py: Python<'_>,
    dependency: Option<Py<PyAny>>,
    use_cache: bool,
) -> PyResult<Py<Depends>> {
    Py::new(
        py,
        Depends {
            dependency,
            use_cache,
            scope: None,
        },
    )
}

// ---------------------------------------------------------------------------
// Security — Depends subtype with OAuth2 scopes
// ---------------------------------------------------------------------------

#[pyfunction(name = "Security")]
#[pyo3(signature = (dependency = None, *, scopes = None, use_cache = true))]
fn create_security(
    py: Python<'_>,
    dependency: Option<Py<PyAny>>,
    scopes: Option<Vec<String>>,
    use_cache: bool,
) -> PyResult<Py<Security>> {
    let parent = Depends {
        dependency,
        use_cache,
        scope: None,
    };
    Py::new(py, (Security { scopes }, parent))
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "param_functions")?;
    m.add_function(wrap_pyfunction!(create_path, &m)?)?;
    m.add_function(wrap_pyfunction!(create_query, &m)?)?;
    m.add_function(wrap_pyfunction!(create_header, &m)?)?;
    m.add_function(wrap_pyfunction!(create_cookie, &m)?)?;
    m.add_function(wrap_pyfunction!(create_body, &m)?)?;
    m.add_function(wrap_pyfunction!(create_form, &m)?)?;
    m.add_function(wrap_pyfunction!(create_file, &m)?)?;
    m.add_function(wrap_pyfunction!(create_depends, &m)?)?;
    m.add_function(wrap_pyfunction!(create_security, &m)?)?;
    parent.add_submodule(&m)?;
    Ok(())
}
