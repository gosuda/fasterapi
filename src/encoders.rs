use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PySet, PyString, PyTuple, PyType,
};

/// Recursive core of `jsonable_encoder`. Kept as a standalone fn so the
/// recursive call-sites don't have to thread every kwarg through macro-expanded
/// PyO3 calling convention.
fn encode_value(
    py: Python<'_>,
    obj: &Bound<'_, PyAny>,
    include: Option<&Bound<'_, PyAny>>,
    exclude: Option<&Bound<'_, PyAny>>,
    by_alias: bool,
    exclude_unset: bool,
    exclude_defaults: bool,
    exclude_none: bool,
    custom_encoder: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    // 1. Custom encoder takes priority.
    if let Some(enc_dict) = custom_encoder {
        let obj_type = obj.get_type();
        if let Ok(encoder_fn) = enc_dict.get_item(&obj_type) {
            if !encoder_fn.is_none() {
                return encoder_fn.call1((obj,)).map(Bound::unbind);
            }
        }
        if let Ok(items) = enc_dict.call_method0("items") {
            if let Ok(iter) = items.try_iter() {
                for pair in iter {
                    let pair = pair?;
                    let (enc_type, enc_fn): (Bound<'_, PyAny>, Bound<'_, PyAny>) =
                        pair.extract()?;
                    if obj.is_instance(&enc_type)? {
                        return enc_fn.call1((obj,)).map(Bound::unbind);
                    }
                }
            }
        }
    }

    // 2. None
    if obj.is_none() {
        return Ok(py.None());
    }

    // 3. Pydantic BaseModel — duck-type via model_dump presence.
    if obj.hasattr("model_dump")? && !obj.is_instance(&py.get_type::<PyDict>())? {
        let kwargs = PyDict::new(py);
        kwargs.set_item("mode", "json")?;
        if let Some(inc) = include {
            kwargs.set_item("include", inc)?;
        }
        if let Some(exc) = exclude {
            kwargs.set_item("exclude", exc)?;
        }
        kwargs.set_item("by_alias", by_alias)?;
        kwargs.set_item("exclude_unset", exclude_unset)?;
        kwargs.set_item("exclude_none", exclude_none)?;
        kwargs.set_item("exclude_defaults", exclude_defaults)?;
        let obj_dict = obj.call_method("model_dump", (), Some(&kwargs))?;
        return encode_value(
            py,
            &obj_dict,
            None,
            None,
            by_alias,
            exclude_unset,
            exclude_defaults,
            exclude_none,
            None,
        );
    }

    // 4. dataclass (but not a type itself)
    if !obj.is_instance(&py.get_type::<PyType>())? {
        let dc_mod = py.import("dataclasses")?;
        let is_dc: bool = dc_mod.call_method1("is_dataclass", (obj,))?.extract()?;
        if is_dc {
            let obj_dict = dc_mod.call_method1("asdict", (obj,))?;
            return encode_value(
                py,
                &obj_dict,
                include,
                exclude,
                by_alias,
                exclude_unset,
                exclude_defaults,
                exclude_none,
                custom_encoder,
            );
        }
    }

    // 5. Enum
    let enum_type = py.import("enum")?.getattr("Enum")?;
    if obj.is_instance(&enum_type)? {
        return Ok(obj.getattr("value")?.unbind());
    }

    // 6. Primitives — bool before int (bool <: int in Python).
    if obj.is_instance(&py.get_type::<PyBool>())?
        || obj.is_instance(&py.get_type::<PyString>())?
        || obj.is_instance(&py.get_type::<PyFloat>())?
        || obj.is_instance(&py.get_type::<PyInt>())?
    {
        return Ok(obj.clone().unbind());
    }

    // 7. dict
    if let Ok(dict) = obj.cast_exact::<PyDict>() {
        let result = PyDict::new(py);

        let include_set = include.and_then(|inc| coerce_to_set(py, inc));
        let exclude_set = exclude.and_then(|exc| coerce_to_set(py, exc));

        for (key, value) in dict {
            if let Some(ref inc) = include_set {
                if !inc.contains(&key).unwrap_or(false) {
                    continue;
                }
            }
            if let Some(ref exc) = exclude_set {
                if exc.contains(&key).unwrap_or(false) {
                    continue;
                }
            }
            // sqlalchemy_safe: skip keys starting with "_sa"
            if let Ok(key_str) = key.extract::<String>() {
                if key_str.starts_with("_sa") {
                    continue;
                }
            }
            if exclude_none && value.is_none() {
                continue;
            }

            let enc_key = encode_value(
                py,
                &key,
                None,
                None,
                by_alias,
                exclude_unset,
                exclude_defaults,
                exclude_none,
                custom_encoder,
            )?;
            let enc_val = encode_value(
                py,
                &value,
                None,
                None,
                by_alias,
                exclude_unset,
                exclude_defaults,
                exclude_none,
                custom_encoder,
            )?;
            result.set_item(enc_key, enc_val)?;
        }
        return Ok(result.into_any().unbind());
    }

    // 8. list / tuple / set / frozenset
    if obj.is_instance(&py.get_type::<PyList>())?
        || obj.is_instance(&py.get_type::<PyTuple>())?
        || obj.is_instance(&py.get_type::<PySet>())?
        || obj.is_instance(&py.get_type::<PyFrozenSet>())?
    {
        let iter = obj.try_iter()?;
        let mut items: Vec<Py<PyAny>> = Vec::new();
        for item in iter {
            let item = item?;
            items.push(encode_value(
                py,
                &item,
                include,
                exclude,
                by_alias,
                exclude_unset,
                exclude_defaults,
                exclude_none,
                custom_encoder,
            )?);
        }
        let list = PyList::new(py, items)?;
        return Ok(list.into_any().unbind());
    }

    // 9. bytes → decode to str
    if obj.is_instance(&py.get_type::<PyBytes>())? {
        return obj.call_method0("decode").map(Bound::unbind);
    }

    // 10. datetime.datetime / date / time → isoformat
    let datetime_mod = py.import("datetime")?;
    for type_name in &["datetime", "date", "time"] {
        let dt_type = datetime_mod.getattr(*type_name)?;
        if obj.is_instance(&dt_type)? {
            return obj.call_method0("isoformat").map(Bound::unbind);
        }
    }

    // 11. uuid.UUID → str
    let uuid_type = py.import("uuid")?.getattr("UUID")?;
    if obj.is_instance(&uuid_type)? {
        return Ok(obj.str()?.into_any().unbind());
    }

    // 12. Decimal — integer exponent ≥ 0 → int, else float
    let decimal_type = py.import("decimal")?.getattr("Decimal")?;
    if obj.is_instance(&decimal_type)? {
        let exponent = obj.call_method0("as_tuple")?.getattr("exponent")?;
        if let Ok(exp_val) = exponent.extract::<i64>() {
            if exp_val >= 0 {
                let builtins = py.import("builtins")?;
                return builtins.call_method1("int", (obj,)).map(Bound::unbind);
            }
        }
        let builtins = py.import("builtins")?;
        return builtins.call_method1("float", (obj,)).map(Bound::unbind);
    }

    // 13. PurePath → str
    let purepath_type = py.import("pathlib")?.getattr("PurePath")?;
    if obj.is_instance(&purepath_type)? {
        return Ok(obj.str()?.into_any().unbind());
    }

    // 14. Fallback: try dict(obj), then vars(obj), then str(obj)
    let builtins = py.import("builtins")?;
    if let Ok(dict_obj) = builtins.call_method1("dict", (obj,)) {
        return encode_value(
            py,
            &dict_obj,
            include,
            exclude,
            by_alias,
            exclude_unset,
            exclude_defaults,
            exclude_none,
            custom_encoder,
        );
    }
    if let Ok(vars_obj) = builtins.call_method1("vars", (obj,)) {
        return encode_value(
            py,
            &vars_obj,
            include,
            exclude,
            by_alias,
            exclude_unset,
            exclude_defaults,
            exclude_none,
            custom_encoder,
        );
    }

    Ok(obj.str()?.into_any().unbind())
}

/// Try to coerce a Python object (set, dict, or iterable) into a `PySet` for
/// include/exclude key filtering.
fn coerce_to_set<'py>(py: Python<'py>, obj: &Bound<'py, PyAny>) -> Option<Bound<'py, PySet>> {
    if let Ok(s) = obj.cast_exact::<PySet>() {
        return Some(s.clone());
    }
    if let Ok(d) = obj.cast_exact::<PyDict>() {
        let keys: Vec<Py<PyAny>> = d.keys().iter().map(Bound::unbind).collect();
        return PySet::new(py, keys.as_slice()).ok();
    }
    obj.try_iter().ok().and_then(|iter| {
        let items: Vec<Py<PyAny>> = iter.filter_map(|i| i.ok().map(Bound::unbind)).collect();
        PySet::new(py, items.as_slice()).ok()
    })
}

#[pyfunction]
#[pyo3(signature = (
    obj, *,
    include=None, exclude=None,
    by_alias=true, exclude_unset=false,
    exclude_defaults=false, exclude_none=false,
    custom_encoder=None,
))]
#[allow(clippy::too_many_arguments)]
fn jsonable_encoder(
    py: Python<'_>,
    obj: Bound<'_, PyAny>,
    include: Option<Bound<'_, PyAny>>,
    exclude: Option<Bound<'_, PyAny>>,
    by_alias: bool,
    exclude_unset: bool,
    exclude_defaults: bool,
    exclude_none: bool,
    custom_encoder: Option<Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    encode_value(
        py,
        &obj,
        include.as_ref(),
        exclude.as_ref(),
        by_alias,
        exclude_unset,
        exclude_defaults,
        exclude_none,
        custom_encoder.as_ref(),
    )
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(jsonable_encoder, m)?)?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    #[test]
    fn test_none_returns_none() {
        Python::attach(|py| {
            let none = py.None().into_bound(py);
            let result =
                encode_value(py, &none, None, None, true, false, false, false, None).unwrap();
            assert!(result.bind(py).is_none());
        });
    }

    #[test]
    fn test_primitives_pass_through() {
        Python::attach(|py| {
            // str
            let s: Bound<'_, PyAny> = PyString::new(py, "hello").into_any();
            let result = encode_value(py, &s, None, None, true, false, false, false, None).unwrap();
            assert_eq!(result.extract::<String>(py).unwrap(), "hello");

            // int
            let i: Bound<'_, PyAny> = 42i64.into_pyobject(py).unwrap().into_any();
            let result = encode_value(py, &i, None, None, true, false, false, false, None).unwrap();
            assert_eq!(result.extract::<i64>(py).unwrap(), 42);

            // float
            let f: Bound<'_, PyAny> = 3.14f64.into_pyobject(py).unwrap().into_any();
            let result = encode_value(py, &f, None, None, true, false, false, false, None).unwrap();
            let extracted: f64 = result.extract(py).unwrap();
            assert!((extracted - 3.14).abs() < f64::EPSILON);

            // bool
            let b: Bound<'_, PyAny> = true.into_pyobject(py).unwrap().to_owned().into_any();
            let result = encode_value(py, &b, None, None, true, false, false, false, None).unwrap();
            assert!(result.extract::<bool>(py).unwrap());
        });
    }

    #[test]
    fn test_dict_encoding() {
        Python::attach(|py| {
            let d = PyDict::new(py);
            d.set_item("key", "value").unwrap();
            d.set_item("num", 42).unwrap();
            let result =
                encode_value(py, d.as_any(), None, None, true, false, false, false, None).unwrap();
            let result_dict: &Bound<'_, PyDict> = result.bind(py).cast_exact().unwrap();
            assert_eq!(
                result_dict
                    .get_item("key")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "value"
            );
        });
    }

    #[test]
    fn test_list_encoding() {
        Python::attach(|py| {
            let list = PyList::new(py, [1i64, 2, 3]).unwrap();
            let result = encode_value(
                py,
                list.as_any(),
                None,
                None,
                true,
                false,
                false,
                false,
                None,
            )
            .unwrap();
            let result_list: &Bound<'_, PyList> = result.bind(py).cast_exact().unwrap();
            assert_eq!(result_list.len(), 3);
        });
    }

    #[test]
    fn test_exclude_none() {
        Python::attach(|py| {
            let d = PyDict::new(py);
            d.set_item("a", 1).unwrap();
            d.set_item("b", py.None()).unwrap();
            let result =
                encode_value(py, d.as_any(), None, None, true, false, false, true, None).unwrap();
            let result_dict: &Bound<'_, PyDict> = result.bind(py).cast_exact().unwrap();
            assert!(result_dict.get_item("b").unwrap().is_none());
            assert_eq!(result_dict.len(), 1);
        });
    }

    #[test]
    fn test_bytes_decodes_to_string() {
        Python::attach(|py| {
            let b: Bound<'_, PyAny> = PyBytes::new(py, b"hello").into_any();
            let result = encode_value(py, &b, None, None, true, false, false, false, None).unwrap();
            assert_eq!(result.extract::<String>(py).unwrap(), "hello");
        });
    }

    #[test]
    fn test_enum_returns_value() {
        Python::attach(|py| {
            py.run(
                c"
import enum
class Color(enum.Enum):
    RED = 'red'
    GREEN = 'green'
",
                None,
                None,
            )
            .unwrap();
            let color = py.eval(c"Color.RED", None, None).unwrap();
            let result =
                encode_value(py, &color, None, None, true, false, false, false, None).unwrap();
            assert_eq!(result.extract::<String>(py).unwrap(), "red");
        });
    }
}
