//! Schema generation helpers ported from `fastapi._compat.v2`.
//!
//! Functions like `get_definitions()`, `get_schema_from_model_field()` etc.
//! are deeply tied to Pydantic's `GenerateJsonSchema` and `CoreSchema`
//! internals. We implement them as `#[pyfunction]`s that call Pydantic
//! through PyO3, keeping the Python API surface identical.

use pyo3::prelude::*;
use pyo3::types::{IntoPyDict, PyDict, PyList, PySet, PyTuple};

use super::model_field::ModelField;

/// REF_TEMPLATE used by Pydantic/OpenAPI: `#/components/schemas/{model}`
const REF_TEMPLATE: &str = "#/components/schemas/{model}";

// ---------------------------------------------------------------------------
// get_definitions
// ---------------------------------------------------------------------------

/// Build JSON Schema `$defs` from a sequence of `ModelField` instances.
///
/// Returns `(field_mapping, definitions)` where:
/// - `field_mapping`: `dict[(ModelField, mode), JsonSchemaValue]`
/// - `definitions`: `dict[str, dict[str, Any]]`
#[pyfunction]
#[pyo3(signature = (*, fields, model_name_map, separate_input_output_schemas = true))]
fn get_definitions(
    py: Python<'_>,
    fields: &Bound<'_, PyList>,
    model_name_map: &Bound<'_, PyAny>,
    separate_input_output_schemas: bool,
) -> PyResult<Py<PyAny>> {
    let _ = model_name_map; // compatibility param, not used in v2

    // Import the GenerateJsonSchema subclass that overrides bytes_schema
    let gen_cls = get_generate_json_schema_class(py)?;
    let schema_generator = gen_cls.call(
        (),
        Some(&[("ref_template", REF_TEMPLATE)].into_py_dict(py)?),
    )?;

    // Partition fields by mode
    let mut validation_fields = Vec::new();
    let mut serialization_fields = Vec::new();
    for field_any in fields.try_iter()? {
        let field_any: Bound<'_, PyAny> = field_any?;
        let field_ref = field_any.cast::<ModelField>()?;
        let mode: String = field_ref.borrow().mode.clone();
        if mode == "serialization" {
            serialization_fields.push(field_any.clone());
        } else {
            validation_fields.push(field_any.clone());
        }
    }

    // Collect flat models from fields for both modes
    let flat_validation_models = get_flat_models_from_fields_py(py, &validation_fields)?;
    let flat_serialization_models = get_flat_models_from_fields_py(py, &serialization_fields)?;

    // Build ModelField wrappers for flat models
    let pydantic = py.import("pydantic")?;
    let field_info_cls = pydantic.getattr("fields")?.getattr("FieldInfo")?;

    let mut flat_model_fields = Vec::new();
    for model in flat_validation_models.try_iter()? {
        let model: Bound<'_, PyAny> = model?;
        let fi = field_info_cls.call((), Some(&[("annotation", &model)].into_py_dict(py)?))?;
        let name: String = model.getattr("__name__")?.extract()?;
        let mf = ModelField::new(py, fi.unbind(), name, "validation".to_owned(), None)?;
        flat_model_fields.push((Py::new(py, mf)?, "validation"));
    }
    for model in flat_serialization_models.try_iter()? {
        let model: Bound<'_, PyAny> = model?;
        let fi = field_info_cls.call((), Some(&[("annotation", &model)].into_py_dict(py)?))?;
        let name: String = model.getattr("__name__")?.extract()?;
        let mf = ModelField::new(py, fi.unbind(), name, "serialization".to_owned(), None)?;
        flat_model_fields.push((Py::new(py, mf)?, "serialization"));
    }

    // Collect input types from original fields
    let input_types = PySet::empty(py)?;
    for field_any in fields.try_iter()? {
        let field_any: Bound<'_, PyAny> = field_any?;
        let field_ref = field_any.cast::<ModelField>()?;
        let annotation = field_ref
            .borrow()
            .field_info
            .bind(py)
            .getattr("annotation")?;
        let id_val: isize = py
            .import("builtins")?
            .getattr("id")?
            .call1((&annotation,))?
            .extract()?;
        input_types.add(id_val)?;
    }

    // Filter flat model fields to only those whose annotation is not already in inputs
    let builtins = py.import("builtins")?;
    let id_fn = builtins.getattr("id")?;
    let mut unique_flat_fields: Vec<(Py<ModelField>, &str)> = Vec::new();
    for (mf_py, mode) in &flat_model_fields {
        let mf_ref = mf_py.bind(py).borrow();
        let annotation = mf_ref.field_info.bind(py).getattr("annotation")?;
        let id_val: isize = id_fn.call1((&annotation,))?.extract()?;
        if !input_types.contains(id_val)? {
            unique_flat_fields.push((mf_py.clone_ref(py), mode));
        }
    }

    // Build inputs list: [(field, mode_str, core_schema)]
    let inputs = PyList::empty(py);
    let mut all_fields: Vec<Bound<'_, PyAny>> = Vec::new();
    for field_any in fields.try_iter()? {
        let field_any: Bound<'_, PyAny> = field_any?;
        all_fields.push(field_any);
    }
    for (mf_py, _mode) in &unique_flat_fields {
        all_fields.push(mf_py.bind(py).clone().into_any());
    }

    for field_any in &all_fields {
        let field_ref = field_any.cast::<ModelField>()?;
        let mut field_mut = field_ref.borrow_mut();
        let mode = field_mut.mode.clone();
        let has_computed = has_computed_fields(py, field_mut.type_adapter.as_ref())?;
        let effective_mode = if separate_input_output_schemas || has_computed {
            mode
        } else {
            "validation".to_owned()
        };
        let ta = field_mut.ensure_type_adapter(py)?;
        let core_schema = ta.bind(py).getattr("core_schema")?;
        // The input is (field, mode, core_schema) matching upstream tuple format
        let entry = PyTuple::new(
            py,
            [
                field_any.clone(),
                effective_mode.into_pyobject(py)?.into_any(),
                core_schema.clone(),
            ],
        )?;
        inputs.append(entry)?;
    }

    // Call schema_generator.generate_definitions(inputs=inputs)
    let kwargs = PyDict::new(py);
    kwargs.set_item("inputs", &inputs)?;
    let result_tuple = schema_generator.call_method("generate_definitions", (), Some(&kwargs))?;

    // result_tuple is (field_mapping, definitions)
    let field_mapping = result_tuple.get_item(0)?;
    let definitions = result_tuple.get_item(1)?;

    // Clean up descriptions (strip after \f)
    if let Ok(definitions_dict) = definitions.cast::<PyDict>() {
        for item in definitions_dict.values() {
            if let Ok(item_dict) = item.cast::<PyDict>() {
                if let Some(desc) = item_dict.get_item("description")? {
                    let desc_str: String = desc.extract()?;
                    if let Some(pos) = desc_str.find('\x0C') {
                        item_dict.set_item("description", &desc_str[..pos])?;
                    }
                }
            }
        }
    }

    let result = PyTuple::new(py, [field_mapping, definitions])?;
    Ok(result.unbind().into_any())
}

// ---------------------------------------------------------------------------
// get_schema_from_model_field
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (*, field, model_name_map, field_mapping, separate_input_output_schemas = true))]
fn get_schema_from_model_field(
    py: Python<'_>,
    field: &Bound<'_, ModelField>,
    model_name_map: &Bound<'_, PyAny>,
    field_mapping: &Bound<'_, PyDict>,
    separate_input_output_schemas: bool,
) -> PyResult<Py<PyAny>> {
    let _ = model_name_map; // compatibility param
    let field_ref = field.borrow();

    let has_computed = has_computed_fields(py, field_ref.type_adapter.as_ref())?;
    let override_mode: Option<&str> = if separate_input_output_schemas || has_computed {
        None
    } else {
        Some("validation")
    };

    let field_alias = if field_ref.mode == "validation" {
        field_ref
            .field_info
            .bind(py)
            .getattr("validation_alias")
            .ok()
            .and_then(|va| {
                if va.is_none() {
                    None
                } else {
                    va.extract::<String>().ok().filter(|s| !s.is_empty())
                }
            })
            .or_else(|| {
                field_ref
                    .field_info
                    .bind(py)
                    .getattr("alias")
                    .ok()
                    .and_then(|a| {
                        if a.is_none() {
                            None
                        } else {
                            a.extract::<String>().ok()
                        }
                    })
            })
            .unwrap_or_else(|| field_ref.name.clone())
    } else {
        field_ref
            .field_info
            .bind(py)
            .getattr("serialization_alias")
            .ok()
            .and_then(|sa| {
                if sa.is_none() {
                    None
                } else {
                    sa.extract::<String>().ok().filter(|s| !s.is_empty())
                }
            })
            .or_else(|| {
                field_ref
                    .field_info
                    .bind(py)
                    .getattr("alias")
                    .ok()
                    .and_then(|a| {
                        if a.is_none() {
                            None
                        } else {
                            a.extract::<String>().ok()
                        }
                    })
            })
            .unwrap_or_else(|| field_ref.name.clone())
    };

    let effective_mode = override_mode.unwrap_or(&field_ref.mode);
    let key = PyTuple::new(
        py,
        [
            field.as_any(),
            &effective_mode.into_pyobject(py)?.into_any(),
        ],
    )?;
    let json_schema = field_mapping.get_item(&key)?;

    let Some(json_schema) = json_schema else {
        return Err(pyo3::exceptions::PyKeyError::new_err(
            "field not found in field_mapping",
        ));
    };

    // Add title if no $ref
    if let Ok(schema_dict) = json_schema.cast::<PyDict>() {
        if schema_dict.get_item("$ref")?.is_none() {
            let title = field_ref.field_info.bind(py).getattr("title")?;
            let title_str: String = if title.is_none() {
                // title-case the alias with underscores replaced
                field_alias
                    .split('_')
                    .map(|w| {
                        let mut c = w.chars();
                        match c.next() {
                            None => String::new(),
                            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                title.extract()?
            };
            schema_dict.set_item("title", title_str)?;
        }
    }

    Ok(json_schema.unbind())
}

// ---------------------------------------------------------------------------
// is_scalar_field
// ---------------------------------------------------------------------------

#[pyfunction]
fn is_scalar_field(py: Python<'_>, field: &Bound<'_, ModelField>) -> PyResult<bool> {
    let field_ref = field.borrow();
    let annotation = field_ref.field_info.bind(py).getattr("annotation")?;

    // Import our shared module for the predicate
    let shared = py.import("fasterapi._compat.shared")?;
    let is_scalar: bool = shared
        .call_method1("field_annotation_is_scalar", (&annotation,))?
        .extract()?;

    if !is_scalar {
        return Ok(false);
    }

    // Must not be a Body param
    let params = py.import("fasterapi.params")?;
    let body_cls = params.getattr("Body")?;
    let builtins = py.import("builtins")?;
    let is_body: bool = builtins
        .call_method1("isinstance", (&field_ref.field_info.bind(py), &body_cls))?
        .extract()?;
    Ok(!is_body)
}

// ---------------------------------------------------------------------------
// Helper: get_missing_field_error
// ---------------------------------------------------------------------------

#[pyfunction]
fn get_missing_field_error(py: Python<'_>, loc: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let validation_error = py.import("pydantic")?.getattr("ValidationError")?;
    let error_data = PyList::new(py, [PyDict::new(py)])?;
    let err_item = error_data.get_item(0)?.cast_into::<PyDict>()?;
    err_item.set_item("type", "missing")?;
    err_item.set_item("loc", loc)?;
    err_item.set_item("input", PyDict::new(py))?;

    let exc =
        validation_error.call_method1("from_exception_data", ("Field required", &error_data))?;
    let kwargs = [("include_url", false)].into_py_dict(py)?;
    let errors = exc.call_method("errors", (), Some(&kwargs))?;
    let error = errors.get_item(0)?;
    if let Ok(error_dict) = error.cast::<PyDict>() {
        error_dict.set_item("input", py.None())?;
    }
    Ok(error.unbind())
}

// ---------------------------------------------------------------------------
// Helper: copy_field_info
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (*, field_info, annotation))]
fn copy_field_info(
    py: Python<'_>,
    field_info: &Bound<'_, PyAny>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let cls = field_info.get_type();
    let merged = cls.call_method1("from_annotation", (annotation,))?;

    let copy_mod = py.import("copy")?;
    let new_fi = copy_mod.call_method1("copy", (field_info,))?;
    new_fi.setattr("metadata", merged.getattr("metadata")?)?;
    new_fi.setattr("annotation", merged.getattr("annotation")?)?;

    Ok(new_fi.unbind())
}

// ---------------------------------------------------------------------------
// Helper: create_body_model
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (*, fields, model_name))]
fn create_body_model(
    py: Python<'_>,
    fields: &Bound<'_, PyList>,
    model_name: &str,
) -> PyResult<Py<PyAny>> {
    let pydantic = py.import("pydantic")?;
    let create_model_fn = pydantic.getattr("create_model")?;

    let kwargs = PyDict::new(py);
    for field_any in fields.try_iter()? {
        let field_any: Bound<'_, PyAny> = field_any?;
        let field_ref = field_any.cast::<ModelField>()?;
        let f = field_ref.borrow();
        let fi_bound = f.field_info.bind(py);
        let annotation = fi_bound.getattr("annotation")?;
        let entry = PyTuple::new(py, [annotation, fi_bound.clone()])?;
        kwargs.set_item(&f.name, entry)?;
    }

    let model = create_model_fn.call((model_name,), Some(&kwargs))?;
    Ok(model.unbind())
}

// ---------------------------------------------------------------------------
// Helper: serialize_sequence_value
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (*, field, value))]
fn serialize_sequence_value(
    py: Python<'_>,
    field: &Bound<'_, ModelField>,
    value: &Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let field_ref = field.borrow();
    let annotation = field_ref.field_info.bind(py).getattr("annotation")?;
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;

    let mut origin = get_origin.call1((&annotation,))?;
    if origin.is_none() {
        origin = annotation.clone();
    }

    // Handle Union/Optional types
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let union_type2 = types_mod.getattr("UnionType")?;

    let builtins = py.import("builtins")?;
    if origin.is(&union_type) || origin.is(&union_type2) {
        let args = get_args.call1((&annotation,))?;
        for arg in args.try_iter()? {
            let arg: Bound<'_, PyAny> = arg?;
            if arg.is(&builtins.getattr("type")?.call1((py.None(),))?) {
                continue;
            }
            origin = get_origin.call1((&arg,))?;
            if origin.is_none() {
                origin = arg;
            }
            break;
        }
    }

    // Convert value using the origin type
    let result = origin.call1((value,))?;
    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// Helper: get_model_fields, get_cached_model_fields
// ---------------------------------------------------------------------------

#[pyfunction]
fn get_model_fields(py: Python<'_>, model: &Bound<'_, PyAny>) -> PyResult<Py<PyList>> {
    let pydantic = py.import("pydantic")?;
    let base_model = pydantic.getattr("BaseModel")?;
    let builtins = py.import("builtins")?;
    let is_dc = builtins.getattr("issubclass")?;
    let dataclasses = py.import("dataclasses")?;
    let is_dataclass_fn = dataclasses.getattr("is_dataclass")?;

    let model_fields_dict = model.getattr("model_fields")?;
    let result = PyList::empty(py);

    for item in model_fields_dict.call_method0("items")?.try_iter()? {
        let item: Bound<'_, PyAny> = item?;
        let name: String = item.get_item(0)?.extract()?;
        let fi = item.get_item(1)?;
        let type_ = fi.getattr("annotation")?;

        let config = if is_dc
            .call1((&type_, (&base_model, builtins.getattr("dict")?)))
            .and_then(|r| r.extract::<bool>())
            .unwrap_or(false)
            || is_dataclass_fn
                .call1((&type_,))
                .and_then(|r| r.extract::<bool>())
                .unwrap_or(false)
        {
            None
        } else {
            Some(model.getattr("model_config")?.unbind())
        };

        let mf = ModelField::new(py, fi.unbind(), name, "validation".to_owned(), config)?;
        result.append(mf)?;
    }

    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// Helper: normalize_name, get_model_name_map
// ---------------------------------------------------------------------------

#[pyfunction]
fn normalize_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[pyfunction]
fn get_model_name_map(py: Python<'_>, unique_models: &Bound<'_, PyAny>) -> PyResult<Py<PyDict>> {
    let result = PyDict::new(py);
    for model in unique_models.try_iter()? {
        let model: Bound<'_, PyAny> = model?;
        let name: String = model.getattr("__name__")?.extract()?;
        let normalized = normalize_name(&name);
        result.set_item(&model, normalized)?;
    }
    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// Flat model collection helpers
// ---------------------------------------------------------------------------

fn get_flat_models_from_fields_py<'py>(
    py: Python<'py>,
    fields: &[Bound<'py, PyAny>],
) -> PyResult<Bound<'py, PySet>> {
    let known_models = PySet::empty(py)?;
    let pydantic = py.import("pydantic")?;
    let base_model = pydantic.getattr("BaseModel")?;
    let enum_cls = py.import("enum")?.getattr("Enum")?;
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let builtins = py.import("builtins")?;
    let issubclass_fn = builtins.getattr("issubclass")?;

    for field_any in fields {
        let field_ref = field_any.cast::<ModelField>()?;
        let f = field_ref.borrow();
        let annotation = f.field_info.bind(py).getattr("annotation")?;
        collect_flat_models(
            py,
            &annotation,
            &known_models,
            &base_model,
            &enum_cls,
            &get_origin,
            &get_args,
            &issubclass_fn,
        )?;
    }
    Ok(known_models)
}

#[allow(clippy::only_used_in_recursion)]
fn collect_flat_models(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    known_models: &Bound<'_, PySet>,
    base_model: &Bound<'_, PyAny>,
    enum_cls: &Bound<'_, PyAny>,
    get_origin: &Bound<'_, PyAny>,
    get_args: &Bound<'_, PyAny>,
    issubclass_fn: &Bound<'_, PyAny>,
) -> PyResult<()> {
    // Check if annotation is a BaseModel subclass
    if let Ok(true) = issubclass_fn
        .call1((annotation, base_model))
        .and_then(|r| r.extract::<bool>())
    {
        if !known_models.contains(annotation)? {
            known_models.add(annotation)?;
            // Recursively collect from model fields
            let model_fields = annotation.getattr("model_fields")?;
            for item in model_fields.call_method0("values")?.try_iter()? {
                let fi: Bound<'_, PyAny> = item?;
                let sub_ann = fi.getattr("annotation")?;
                collect_flat_models(
                    py,
                    &sub_ann,
                    known_models,
                    base_model,
                    enum_cls,
                    get_origin,
                    get_args,
                    issubclass_fn,
                )?;
            }
        }
        return Ok(());
    }

    // Check if annotation is an Enum subclass
    if let Ok(true) = issubclass_fn
        .call1((annotation, enum_cls))
        .and_then(|r| r.extract::<bool>())
    {
        known_models.add(annotation)?;
        return Ok(());
    }

    // Check if it's a generic type (get_origin returns something)
    let origin = get_origin.call1((annotation,))?;
    if !origin.is_none() {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg: Bound<'_, PyAny> = arg?;
            collect_flat_models(
                py,
                &arg,
                known_models,
                base_model,
                enum_cls,
                get_origin,
                get_args,
                issubclass_fn,
            )?;
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Internal: has_computed_fields
// ---------------------------------------------------------------------------

fn has_computed_fields(py: Python<'_>, type_adapter: Option<&Py<PyAny>>) -> PyResult<bool> {
    // Access via the internal path in the core schema
    // field._type_adapter.core_schema.get("schema", {}).get("computed_fields", [])
    if let Some(ta) = type_adapter {
        let core_schema = ta.bind(py).getattr("core_schema")?;
        if let Ok(schema) = core_schema.call_method1("get", ("schema", PyDict::new(py))) {
            if let Ok(computed) = schema.call_method1("get", ("computed_fields", PyList::empty(py)))
            {
                let len: usize = computed.len()?;
                return Ok(len > 0);
            }
        }
    }
    Ok(false)
}

// ---------------------------------------------------------------------------
// GenerateJsonSchema subclass (cached import)
// ---------------------------------------------------------------------------

fn get_generate_json_schema_class(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    // We create a Python subclass that overrides bytes_schema
    // This is simpler as a Python snippet than fighting with PyO3 class inheritance
    let code = c"\
from pydantic.json_schema import GenerateJsonSchema as _Base

class GenerateJsonSchema(_Base):
    def bytes_schema(self, schema):
        json_schema = {\"type\": \"string\", \"contentMediaType\": \"application/octet-stream\"}
        bytes_mode = (
            self._config.ser_json_bytes
            if self.mode == \"serialization\"
            else self._config.val_json_bytes
        )
        if bytes_mode == \"base64\":
            json_schema[\"contentEncoding\"] = \"base64\"
        self.update_with_validations(json_schema, schema, self.ValidationsMapping.bytes)
        return json_schema
";
    let module = PyModule::from_code(
        py,
        code,
        c"fasterapi._compat._gen_schema",
        c"fasterapi._compat._gen_schema",
    )?;
    module.getattr("GenerateJsonSchema")
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(get_definitions, m)?)?;
    m.add_function(wrap_pyfunction!(get_schema_from_model_field, m)?)?;
    m.add_function(wrap_pyfunction!(is_scalar_field, m)?)?;
    m.add_function(wrap_pyfunction!(get_missing_field_error, m)?)?;
    m.add_function(wrap_pyfunction!(copy_field_info, m)?)?;
    m.add_function(wrap_pyfunction!(create_body_model, m)?)?;
    m.add_function(wrap_pyfunction!(serialize_sequence_value, m)?)?;
    m.add_function(wrap_pyfunction!(get_model_fields, m)?)?;
    m.add_function(wrap_pyfunction!(normalize_name, m)?)?;
    m.add_function(wrap_pyfunction!(get_model_name_map, m)?)?;
    Ok(())
}
