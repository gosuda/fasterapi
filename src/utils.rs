//! Port of `fastapi/utils.py` — utility functions used throughout the framework.

use std::collections::HashSet;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PySet};

use crate::di::solver::path_param_names;

/// Status codes for which a response body is not allowed.
const NO_BODY_STATUS_CODES: [i64; 3] = [204, 205, 304];

/// Range-style strings that always allow a body (OpenAPI pattern fields).
const RANGE_STRINGS: [&str; 6] = ["default", "1XX", "2XX", "3XX", "4XX", "5XX"];

// ---------------------------------------------------------------------------
// is_body_allowed_for_status_code
// ---------------------------------------------------------------------------

/// Returns `True` when the given status code permits a response body.
///
/// - `None` → `True`
/// - OpenAPI range strings ("default", "1XX"–"5XX") → `True`
/// - Integer < 200 or in {204, 205, 304} → `False`
#[pyfunction]
#[pyo3(signature = (status_code = None))]
fn is_body_allowed_for_status_code(status_code: Option<&Bound<'_, PyAny>>) -> PyResult<bool> {
    let Some(sc) = status_code else {
        return Ok(true);
    };

    // Try string first — covers both str and the range constants.
    if let Ok(s) = sc.extract::<String>() {
        if RANGE_STRINGS.contains(&s.as_str()) {
            return Ok(true);
        }
        // Numeric string — parse to int and check below.
        let code: i64 = s.parse().map_err(|_| {
            pyo3::exceptions::PyValueError::new_err(format!("Invalid status code: {s}"))
        })?;
        return Ok(code >= 200 && !NO_BODY_STATUS_CODES.contains(&code));
    }

    // Direct integer.
    let code: i64 = sc.extract()?;
    Ok(code >= 200 && !NO_BODY_STATUS_CODES.contains(&code))
}

// ---------------------------------------------------------------------------
// get_path_param_names
// ---------------------------------------------------------------------------

/// Extract `{name}` parameter names from a URL path template.
///
/// Delegates to the shared implementation in `di::solver`.
#[pyfunction]
fn get_path_param_names(py: Python<'_>, path: &str) -> PyResult<Py<PySet>> {
    let names: HashSet<String> = path_param_names(path);
    let set = PySet::new(py, names.iter().collect::<Vec<_>>())?;
    Ok(set.unbind())
}

// ---------------------------------------------------------------------------
// create_model_field
// ---------------------------------------------------------------------------

/// Error message template for invalid response field types.
const INVALID_ARGS_MESSAGE: &str = "\
Invalid args for response field! Hint: \
check that the type is a valid Pydantic field type. \
If you are using a return type annotation that is not a valid Pydantic \
field (e.g. Union[Response, dict, None]) you can disable generating the \
response model from the type annotation with the path operation decorator \
parameter response_model=None. Read more: \
https://fastapi.tiangolo.com/tutorial/response-model/";

/// Create a `ModelField`, catching `PydanticSchemaGenerationError`.
///
/// Raises `PydanticV1NotSupportedError` if the annotation is a pydantic v1 model,
/// and `FastAPIError` if Pydantic cannot generate a schema for the type.
#[pyfunction]
#[pyo3(signature = (*, name, type_, default = None, field_info = None, alias = None, mode = "validation"))]
#[allow(clippy::too_many_arguments)]
fn create_model_field(
    py: Python<'_>,
    name: &str,
    type_: &Bound<'_, PyAny>,
    default: Option<&Bound<'_, PyAny>>,
    field_info: Option<&Bound<'_, PyAny>>,
    alias: Option<&str>,
    mode: &str,
) -> PyResult<Py<PyAny>> {
    // Check for pydantic v1 annotations.
    let compat = py.import("_fasterapi")?.getattr("compat")?;
    let is_v1: bool = compat
        .call_method1("annotation_is_pydantic_v1", (type_,))?
        .extract()?;
    if is_v1 {
        let exc_mod = py.import("fasterapi.exceptions")?;
        let exc_cls = exc_mod.getattr("PydanticV1NotSupportedError")?;
        let type_repr = type_.repr()?;
        let msg = format!(
            "pydantic.v1 models are no longer supported by FastAPI. \
             Please update the response model {type_repr}.",
        );
        return Err(PyErr::from_value(exc_cls.call1((msg,))?));
    }

    // Build FieldInfo if not provided.
    let fi: Bound<'_, PyAny> = if let Some(existing) = field_info {
        existing.clone()
    } else {
        let pydantic_fields = py.import("pydantic.fields")?;
        let field_info_cls = pydantic_fields.getattr("FieldInfo")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("annotation", type_)?;
        // Use Undefined if no default was given.
        let pydantic_core = py.import("pydantic_core")?;
        let undefined = pydantic_core.getattr("PydanticUndefined")?;
        let default_val = default.map_or_else(|| undefined.clone(), Bound::clone);
        kwargs.set_item("default", &default_val)?;
        if let Some(a) = alias {
            kwargs.set_item("alias", a)?;
        }
        field_info_cls.call((), Some(&kwargs))?
    };

    // Try constructing the ModelField — catch PydanticSchemaGenerationError.
    let model_field_cls = py
        .import("_fasterapi")?
        .getattr("compat")?
        .getattr("ModelField")?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("name", name)?;
    kwargs.set_item("mode", mode)?;
    kwargs.set_item("field_info", &fi)?;

    match model_field_cls.call((), Some(&kwargs)) {
        Ok(mf) => Ok(mf.unbind()),
        Err(err) => {
            let pydantic = py.import("pydantic")?;
            if let Ok(pydantic_err_cls) = pydantic.getattr("PydanticSchemaGenerationError") {
                if err.is_instance(py, &pydantic_err_cls) {
                    let exc_cls = py.import("_fasterapi")?.getattr("FastAPIError")?;
                    return Err(PyErr::from_value(exc_cls.call1((INVALID_ARGS_MESSAGE,))?));
                }
            }
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// generate_unique_id
// ---------------------------------------------------------------------------

/// Replace every non-word character (`[^a-zA-Z0-9_]`) with `_`.
fn replace_non_word(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Generate a unique operation ID for an API route.
///
/// Format: `{route.name}{route.path_format}` with non-word chars replaced by `_`,
/// suffixed with `_{first_method}`.
#[pyfunction]
fn generate_unique_id(route: &Bound<'_, PyAny>) -> PyResult<String> {
    let name: String = route.getattr("name")?.extract()?;
    let path_format: String = route.getattr("path_format")?.extract()?;

    let mut operation_id = replace_non_word(&format!("{name}{path_format}"));

    let methods = route.getattr("methods")?;
    // methods is a set — grab the first element.
    let method: String = methods
        .try_iter()?
        .next()
        .ok_or_else(|| {
            pyo3::exceptions::PyAssertionError::new_err("route.methods must not be empty")
        })??
        .extract()?;

    operation_id.push('_');
    operation_id.push_str(&method.to_lowercase());
    Ok(operation_id)
}

// ---------------------------------------------------------------------------
// deep_dict_update
// ---------------------------------------------------------------------------

/// Recursively merge `update_dict` into `main_dict` in-place.
///
/// - Nested dicts are merged recursively.
/// - Nested lists are concatenated.
/// - Everything else is overwritten.
#[pyfunction]
fn deep_dict_update(
    py: Python<'_>,
    main_dict: &Bound<'_, PyDict>,
    update_dict: &Bound<'_, PyDict>,
) -> PyResult<()> {
    for (key, value) in update_dict.iter() {
        let existing = main_dict.get_item(&key)?;
        if let Some(existing_val) = existing {
            // Both are dicts → recurse.
            if let (Ok(existing_dict), Ok(update_inner)) =
                (existing_val.cast::<PyDict>(), value.cast::<PyDict>())
            {
                deep_dict_update(py, existing_dict, update_inner)?;
                continue;
            }
            // Both are lists → concatenate.
            if let (Ok(existing_list), Ok(update_list)) =
                (existing_val.cast::<PyList>(), value.cast::<PyList>())
            {
                let combined = PyList::empty(py);
                for item in existing_list.iter() {
                    combined.append(item)?;
                }
                for item in update_list.iter() {
                    combined.append(item)?;
                }
                main_dict.set_item(&key, combined)?;
                continue;
            }
        }
        // Default: overwrite.
        main_dict.set_item(&key, &value)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// get_value_or_default
// ---------------------------------------------------------------------------

/// Return the first item that is NOT a `DefaultPlaceholder` instance.
///
/// Falls back to `first_item` if all items are placeholders.
#[pyfunction]
#[pyo3(signature = (first_item, *extra_items))]
fn get_value_or_default<'py>(
    py: Python<'py>,
    first_item: &Bound<'py, PyAny>,
    extra_items: &Bound<'py, PyAny>,
) -> PyResult<Py<PyAny>> {
    let dp_cls = py.import("_fasterapi")?.getattr("DefaultPlaceholder")?;

    if !first_item.is_instance(&dp_cls)? {
        return Ok(first_item.clone().unbind());
    }

    for item in extra_items.try_iter()? {
        let item = item?;
        if !item.is_instance(&dp_cls)? {
            return Ok(item.unbind());
        }
    }

    Ok(first_item.clone().unbind())
}

// ---------------------------------------------------------------------------
// Module registration
// ---------------------------------------------------------------------------

pub fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {
    let m = PyModule::new(parent.py(), "utils")?;
    m.add_function(wrap_pyfunction!(is_body_allowed_for_status_code, &m)?)?;
    m.add_function(wrap_pyfunction!(get_path_param_names, &m)?)?;
    m.add_function(wrap_pyfunction!(create_model_field, &m)?)?;
    m.add_function(wrap_pyfunction!(generate_unique_id, &m)?)?;
    m.add_function(wrap_pyfunction!(deep_dict_update, &m)?)?;
    m.add_function(wrap_pyfunction!(get_value_or_default, &m)?)?;
    parent.add_submodule(&m)?;
    // Also register at top level for direct access
    parent.add_function(wrap_pyfunction!(is_body_allowed_for_status_code, parent)?)?;
    parent.add_function(wrap_pyfunction!(generate_unique_id, parent)?)?;
    parent.add_function(wrap_pyfunction!(deep_dict_update, parent)?)?;
    parent.add_function(wrap_pyfunction!(get_value_or_default, parent)?)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod pure_tests {
    use super::*;
    use pyo3::types::PyString;

    #[test]
    fn body_allowed_none() {
        Python::attach(|py| {
            assert!(is_body_allowed_for_status_code(None).unwrap());
            let _ = py; // keep GIL alive
        });
    }

    #[test]
    fn body_allowed_range_strings() {
        Python::attach(|py| {
            for s in &RANGE_STRINGS {
                let val = PyString::new(py, s);
                assert!(
                    is_body_allowed_for_status_code(Some(&val.into_any())).unwrap(),
                    "expected true for {s}",
                );
            }
        });
    }

    #[test]
    fn body_disallowed_informational() {
        Python::attach(|py| {
            let code = 100i64.into_pyobject(py).unwrap();
            assert!(!is_body_allowed_for_status_code(Some(&code.into_any())).unwrap());
        });
    }

    #[test]
    fn body_disallowed_204() {
        Python::attach(|py| {
            let code = 204i64.into_pyobject(py).unwrap();
            assert!(!is_body_allowed_for_status_code(Some(&code.into_any())).unwrap());
        });
    }

    #[test]
    fn body_allowed_200() {
        Python::attach(|py| {
            let code = 200i64.into_pyobject(py).unwrap();
            assert!(is_body_allowed_for_status_code(Some(&code.into_any())).unwrap());
        });
    }

    #[test]
    fn body_allowed_string_200() {
        Python::attach(|py| {
            let code = PyString::new(py, "200");
            assert!(is_body_allowed_for_status_code(Some(&code.into_any())).unwrap());
        });
    }

    #[test]
    fn body_disallowed_string_204() {
        Python::attach(|py| {
            let code = PyString::new(py, "204");
            assert!(!is_body_allowed_for_status_code(Some(&code.into_any())).unwrap());
        });
    }

    #[test]
    fn replace_non_word_basic() {
        assert_eq!(replace_non_word("hello/world"), "hello_world");
        assert_eq!(replace_non_word("a-b.c"), "a_b_c");
        assert_eq!(replace_non_word("no_change_123"), "no_change_123");
    }
}
