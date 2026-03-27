use pyo3::prelude::*;
use pyo3::types::{IntoPyDict, PyDict, PyList, PyNone, PyTuple};

/// Port of `fastapi._compat.ModelField` — wraps a Pydantic `FieldInfo` +
/// lazily-built `TypeAdapter` for validation and serialization.
#[pyclass(name = "ModelField")]
pub struct ModelField {
    #[pyo3(get)]
    pub(crate) field_info: Py<PyAny>,
    #[pyo3(get)]
    pub(crate) name: String,
    #[pyo3(get)]
    pub(crate) mode: String,
    #[pyo3(get)]
    pub(crate) config: Option<Py<PyAny>>,
    /// Lazily initialised Pydantic `TypeAdapter`.
    pub(crate) type_adapter: Option<Py<PyAny>>,
}

// Field-info attribute names for `asdict()` (mirrors `_Attrs` in v2.py).
const FIELD_INFO_ATTRS: &[&str] = &[
    "default",
    "default_factory",
    "alias",
    "alias_priority",
    "validation_alias",
    "serialization_alias",
    "title",
    "field_title_generator",
    "description",
    "examples",
    "exclude",
    "exclude_if",
    "discriminator",
    "deprecated",
    "json_schema_extra",
    "frozen",
    "validate_default",
    "repr",
    "init",
    "init_var",
    "kw_only",
];

#[pymethods]
impl ModelField {
    #[new]
    #[pyo3(signature = (*, field_info, name, mode = "validation".to_owned(), config = None))]
    pub fn new(
        py: Python<'_>,
        field_info: Py<PyAny>,
        name: String,
        mode: String,
        config: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let mut mf = Self {
            field_info,
            name,
            mode,
            config,
            type_adapter: None,
        };
        // Eagerly build TypeAdapter so PydanticSchemaGenerationError
        // propagates to create_model_field (which wraps it as FastAPIError).
        let ta = Self::_build_type_adapter_with_warnings(&mf, py)?;
        mf.type_adapter = Some(ta);
        Ok(mf)
    }

    #[getter]
    fn alias(&self, py: Python<'_>) -> PyResult<String> {
        let fi = self.field_info.bind(py);
        let a = fi.getattr("alias")?;
        if a.is_none() {
            Ok(self.name.clone())
        } else {
            a.extract()
        }
    }

    #[getter]
    fn validation_alias(&self, py: Python<'_>) -> PyResult<Option<String>> {
        let va = self.field_info.bind(py).getattr("validation_alias")?;
        if va.is_none() {
            return Ok(None);
        }
        let s: String = va.extract()?;
        if s.is_empty() { Ok(None) } else { Ok(Some(s)) }
    }

    #[getter]
    fn serialization_alias(&self, py: Python<'_>) -> PyResult<Option<String>> {
        let sa = self.field_info.bind(py).getattr("serialization_alias")?;
        if sa.is_none() {
            return Ok(None);
        }
        let s: String = sa.extract()?;
        if s.is_empty() { Ok(None) } else { Ok(Some(s)) }
    }

    #[getter]
    fn default(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.get_default(py)
    }

    /// Validate a value using the underlying TypeAdapter.
    /// Returns `(validated_value, errors_list)`.
    #[pyo3(signature = (value, values=None, *, loc=None))]
    fn validate(
        &mut self,
        py: Python<'_>,
        value: &Bound<'_, PyAny>,
        values: Option<&Bound<'_, PyDict>>,
        loc: Option<&Bound<'_, PyTuple>>,
    ) -> PyResult<Py<PyAny>> {
        let ta = self.ensure_type_adapter(py)?;
        let ta_ref = ta.bind(py);

        let kwargs = [("from_attributes", true)].into_py_dict(py)?;

        match ta_ref.call_method("validate_python", (value,), Some(&kwargs)) {
            Ok(validated) => {
                let empty_list = PyList::empty(py);
                let result = PyTuple::new(py, [validated.as_any(), empty_list.as_any()])?;
                Ok(result.unbind().into_any())
            }
            Err(exc) => {
                let _ = values; // values not used in v2 path
                let validation_error = exc.value(py);
                let kw = [("include_url", false)].into_py_dict(py)?;
                let errors = validation_error.call_method("errors", (), Some(&kw))?;
                let loc_prefix = match loc {
                    Some(l) => l.as_any().clone(),
                    None => PyTuple::empty(py).into_any(),
                };
                let regenerated = regenerate_error_with_loc(py, &errors, &loc_prefix)?;
                let result = PyTuple::new(py, [PyNone::get(py).as_any(), regenerated.as_any()])?;
                Ok(result.unbind().into_any())
            }
        }
    }

    /// Serialize a validated value via `TypeAdapter.dump_python()`.
    #[pyo3(signature = (
        value,
        *,
        mode = "json".to_owned(),
        include = None,
        exclude = None,
        by_alias = true,
        exclude_unset = false,
        exclude_defaults = false,
        exclude_none = false,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn serialize(
        &mut self,
        py: Python<'_>,
        value: &Bound<'_, PyAny>,
        mode: String,
        include: Option<&Bound<'_, PyAny>>,
        exclude: Option<&Bound<'_, PyAny>>,
        by_alias: bool,
        exclude_unset: bool,
        exclude_defaults: bool,
        exclude_none: bool,
    ) -> PyResult<Py<PyAny>> {
        let ta = self.ensure_type_adapter(py)?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("mode", &mode)?;
        if let Some(inc) = include {
            kwargs.set_item("include", inc)?;
        }
        if let Some(exc) = exclude {
            kwargs.set_item("exclude", exc)?;
        }
        kwargs.set_item("by_alias", by_alias)?;
        kwargs.set_item("exclude_unset", exclude_unset)?;
        kwargs.set_item("exclude_defaults", exclude_defaults)?;
        kwargs.set_item("exclude_none", exclude_none)?;

        Ok(ta
            .bind(py)
            .call_method("dump_python", (value,), Some(&kwargs))?
            .unbind())
    }

    /// Serialize directly to JSON bytes via `TypeAdapter.dump_json()`.
    #[pyo3(signature = (
        value,
        *,
        include = None,
        exclude = None,
        by_alias = true,
        exclude_unset = false,
        exclude_defaults = false,
        exclude_none = false,
    ))]
    #[allow(clippy::too_many_arguments)]
    fn serialize_json(
        &mut self,
        py: Python<'_>,
        value: &Bound<'_, PyAny>,
        include: Option<&Bound<'_, PyAny>>,
        exclude: Option<&Bound<'_, PyAny>>,
        by_alias: bool,
        exclude_unset: bool,
        exclude_defaults: bool,
        exclude_none: bool,
    ) -> PyResult<Py<PyAny>> {
        let ta = self.ensure_type_adapter(py)?;
        let kwargs = PyDict::new(py);
        if let Some(inc) = include {
            kwargs.set_item("include", inc)?;
        }
        if let Some(exc) = exclude {
            kwargs.set_item("exclude", exc)?;
        }
        kwargs.set_item("by_alias", by_alias)?;
        kwargs.set_item("exclude_unset", exclude_unset)?;
        kwargs.set_item("exclude_defaults", exclude_defaults)?;
        kwargs.set_item("exclude_none", exclude_none)?;

        Ok(ta
            .bind(py)
            .call_method("dump_json", (value,), Some(&kwargs))?
            .unbind())
    }

    fn __hash__(&self) -> isize {
        std::ptr::from_ref(self) as isize
    }

    fn __repr__(&self) -> String {
        format!("ModelField(name={:?}, mode={:?})", self.name, self.mode)
    }

    fn __eq__(&self, other: &Bound<'_, PyAny>) -> bool {
        other.cast::<Self>().is_ok_and(|o| {
            let borrowed = o.borrow();
            std::ptr::eq(self, &raw const *borrowed)
        })
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

impl ModelField {
    fn get_default(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let fi = self.field_info.bind(py);
        let is_required: bool = fi.call_method0("is_required")?.extract()?;
        if is_required {
            let pydantic_core = py.import("pydantic_core")?;
            Ok(pydantic_core.getattr("PydanticUndefined")?.unbind())
        } else {
            let kwargs = [("call_default_factory", true)].into_py_dict(py)?;
            Ok(fi.call_method("get_default", (), Some(&kwargs))?.unbind())
        }
    }

    pub(crate) fn ensure_type_adapter(&mut self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        if let Some(ta) = &self.type_adapter {
            return Ok(ta.clone_ref(py));
        }

        let ta = Self::_build_type_adapter_with_warnings(self, py)?;
        self.type_adapter = Some(ta.clone_ref(py));
        Ok(ta)
    }

    fn build_type_adapter(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let pydantic = py.import("pydantic")?;
        let pydantic_core = py.import("pydantic_core")?;
        let undefined = pydantic_core.getattr("PydanticUndefined")?;
        let field_cls = pydantic.getattr("Field")?;
        let type_adapter_cls = pydantic.getattr("TypeAdapter")?;
        let typing = py.import("typing")?;
        let annotated_cls = typing.getattr("Annotated")?;

        let fi = self.field_info.bind(py);
        let annotation = fi.getattr("annotation")?;
        let metadata = fi.getattr("metadata")?;

        // Build attributes dict (equivalent of asdict())
        let attributes = PyDict::new(py);
        for &attr_name in FIELD_INFO_ATTRS {
            if let Ok(value) = fi.getattr(attr_name) {
                if !value.is(&undefined) {
                    attributes.set_item(attr_name, &value)?;
                }
            }
        }

        // Build Field(**attributes)
        let new_field_info = field_cls.call((), Some(&attributes))?;

        // Build Annotated[annotation, *metadata, Field(**attributes)]
        let mut annotated_args: Vec<Bound<'_, PyAny>> = Vec::with_capacity(8);
        annotated_args.push(annotation);
        for m in metadata.try_iter()? {
            annotated_args.push(m?);
        }
        annotated_args.push(new_field_info);

        let annotated_tuple = PyTuple::new(py, &annotated_args)?;
        let annotated_type = annotated_cls.get_item(annotated_tuple)?;

        // Build TypeAdapter(annotated_type, config=config)
        let ta_kwargs = PyDict::new(py);
        if let Some(config) = &self.config {
            ta_kwargs.set_item("config", config.bind(py))?;
        }
        let ta = type_adapter_cls.call((annotated_type,), Some(&ta_kwargs))?;

        Ok(ta.unbind())
    }

    /// Build TypeAdapter with warning suppression for Pydantic >= 2.12.
    /// Both `new` (eager) and `ensure_type_adapter` (lazy) call this.
    fn _build_type_adapter_with_warnings(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let warnings = py.import("warnings")?;
        let pydantic_version = py.import("pydantic.version")?;
        let version_str: String = pydantic_version.getattr("VERSION")?.extract()?;
        let parts: Vec<u32> = version_str
            .split('.')
            .take(2)
            .filter_map(|s| s.parse().ok())
            .collect();
        let minor_tuple = (
            parts.first().copied().unwrap_or(2),
            parts.get(1).copied().unwrap_or(0),
        );

        // Suppress Pydantic >=2.12 UnsupportedFieldAttributeWarning
        let ctx = warnings.call_method0("catch_warnings")?;
        ctx.call_method0("__enter__")?;

        if minor_tuple >= (2, 12) {
            if let Ok(pydantic_warnings) = py.import("pydantic.warnings") {
                if let Ok(warning_cls) =
                    pydantic_warnings.getattr("UnsupportedFieldAttributeWarning")
                {
                    let kwargs = PyDict::new(py);
                    kwargs.set_item("category", &warning_cls)?;
                    warnings.call_method("simplefilter", ("ignore",), Some(&kwargs))?;
                }
            }
        }

        let result = self.build_type_adapter(py);

        let none = PyNone::get(py);
        let _ = ctx.call_method1("__exit__", (none, none, none));

        result
    }
}

/// `_regenerate_error_with_loc` — prefixes error locations.
fn regenerate_error_with_loc<'py>(
    py: Python<'py>,
    errors: &Bound<'py, PyAny>,
    loc_prefix: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyList>> {
    let result = PyList::empty(py);
    for err in errors.try_iter()? {
        let err = err?;
        let err_dict: &Bound<'py, PyDict> = err.cast()?;
        let new_dict = err_dict.copy()?;
        let existing_loc = err_dict
            .get_item("loc")?
            .unwrap_or_else(|| PyTuple::empty(py).into_any());

        let mut loc_items: Vec<Bound<'py, PyAny>> = Vec::new();
        for item in loc_prefix.try_iter()? {
            loc_items.push(item?);
        }
        for item in existing_loc.try_iter()? {
            loc_items.push(item?);
        }
        let new_loc = PyTuple::new(py, &loc_items)?;
        new_dict.set_item("loc", new_loc)?;
        result.append(new_dict)?;
    }
    Ok(result)
}

#[pyfunction]
#[pyo3(signature = (*, errors, loc_prefix))]
fn py_regenerate_error_with_loc(
    py: Python<'_>,
    errors: &Bound<'_, PyAny>,
    loc_prefix: &Bound<'_, PyTuple>,
) -> PyResult<Py<PyAny>> {
    let result = regenerate_error_with_loc(py, errors, loc_prefix.as_any())?;
    Ok(result.unbind().into_any())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<ModelField>()?;

    // Export sentinels
    let pydantic_core = py.import("pydantic_core")?;
    let undefined = pydantic_core.getattr("PydanticUndefined")?;
    m.add("Undefined", &undefined)?;
    m.add("RequiredParam", &undefined)?;

    m.add_function(wrap_pyfunction!(py_regenerate_error_with_loc, m)?)?;

    Ok(())
}
