//! Port of `fastapi._compat.shared` — annotation predicates.
//!
//! These functions introspect Python typing annotations. They are implemented
//! as `#[pyfunction]`s that call Python's `typing.get_origin`/`get_args` and
//! `issubclass` via PyO3, since annotation introspection is inherently a
//! Python-level operation.

use pyo3::prelude::*;
use pyo3::types::PyTuple;

/// Safe `issubclass` that returns `False` instead of raising `TypeError`.
#[pyfunction]
#[pyo3(signature = (cls, class_or_tuple))]
fn lenient_issubclass(
    py: Python<'_>,
    cls: &Bound<'_, PyAny>,
    class_or_tuple: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let builtins = py.import("builtins")?;
    let isinstance_fn = builtins.getattr("isinstance")?;
    let is_type: bool = isinstance_fn
        .call1((cls, builtins.getattr("type")?))?
        .extract()?;
    if !is_type {
        return Ok(false);
    }
    match builtins.getattr("issubclass")?.call1((cls, class_or_tuple)) {
        Ok(result) => result.extract(),
        Err(_) => Ok(false),
    }
}

#[pyfunction]
fn field_annotation_is_sequence(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;

    let origin = get_origin.call1((annotation,))?;

    // Check for Union types
    let types_mod = py.import("types")?;
    let union_type = typing.getattr("Union")?;
    let py_union_type = types_mod.getattr("UnionType")?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if is_sequence_annotation(py, &arg)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }

    Ok(is_annotation_sequence(py, annotation)? || is_annotation_sequence(py, &origin)?)
}

#[pyfunction]
fn field_annotation_is_scalar(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    let ellipsis = py.import("builtins")?.getattr("Ellipsis")?;
    if annotation.is(&ellipsis) {
        return Ok(true);
    }
    let is_complex = field_annotation_is_complex_impl(py, annotation)?;
    Ok(!is_complex)
}

#[pyfunction]
fn field_annotation_is_scalar_sequence(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let mut at_least_one = false;
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if field_annotation_is_scalar_sequence_impl(py, &arg)? {
                at_least_one = true;
                continue;
            }
            if !field_annotation_is_scalar_impl(py, &arg)? {
                return Ok(false);
            }
        }
        return Ok(at_least_one);
    }

    if !is_sequence_annotation(py, annotation)? {
        return Ok(false);
    }

    let args = get_args.call1((annotation,))?;
    for sub in args.try_iter()? {
        let sub = sub?;
        if !field_annotation_is_scalar_impl(py, &sub)? {
            return Ok(false);
        }
    }
    Ok(true)
}

#[pyfunction]
fn value_is_sequence(py: Python<'_>, value: &Bound<'_, PyAny>) -> PyResult<bool> {
    let builtins = py.import("builtins")?;
    let isinstance = builtins.getattr("isinstance")?;
    let seq_types = get_sequence_types(py)?;
    let is_seq: bool = isinstance.call1((value, seq_types))?.extract()?;
    if !is_seq {
        return Ok(false);
    }
    let str_bytes = PyTuple::new(py, [builtins.getattr("str")?, builtins.getattr("bytes")?])?;
    let is_str_bytes: bool = isinstance.call1((value, str_bytes))?.extract()?;
    Ok(!is_str_bytes)
}

#[pyfunction]
fn is_bytes_or_nonable_bytes_annotation(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let builtins = py.import("builtins")?;
    let bytes_cls = builtins.getattr("bytes")?;

    if lenient_issubclass_impl(py, annotation, &bytes_cls)? {
        return Ok(true);
    }

    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, &bytes_cls)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[pyfunction]
fn is_uploadfile_or_nonable_uploadfile_annotation(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let upload_file = get_upload_file_class(py)?;
    if lenient_issubclass_impl(py, annotation, &upload_file)? {
        return Ok(true);
    }

    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, &upload_file)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[pyfunction]
fn is_bytes_sequence_annotation(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    is_bytes_sequence_annotation_impl(py, annotation)
}

#[pyfunction]
fn is_uploadfile_sequence_annotation(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    is_uploadfile_sequence_annotation_impl(py, annotation)
}

#[pyfunction]
fn is_pydantic_v1_model_instance(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    match py.import("pydantic.v1") {
        Ok(v1) => {
            let base = v1.getattr("BaseModel")?;
            let builtins = py.import("builtins")?;
            builtins
                .getattr("isinstance")?
                .call1((obj, base))?
                .extract()
        }
        Err(_) => Ok(false),
    }
}

#[pyfunction]
fn annotation_is_pydantic_v1(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    let v1_model = match py.import("pydantic.v1") {
        Ok(v1) => v1.getattr("BaseModel")?,
        Err(_) => return Ok(false),
    };

    if lenient_issubclass_impl(py, annotation, &v1_model)? {
        return Ok(true);
    }

    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, &v1_model)? {
                return Ok(true);
            }
        }
    }

    if is_sequence_annotation(py, annotation)? {
        let args = get_args.call1((annotation,))?;
        for sub in args.try_iter()? {
            let sub = sub?;
            if annotation_is_pydantic_v1_impl(py, &sub, &v1_model)? {
                return Ok(true);
            }
        }
    }

    Ok(false)
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn lenient_issubclass_impl(
    py: Python<'_>,
    cls: &Bound<'_, PyAny>,
    class_or_tuple: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let builtins = py.import("builtins")?;
    let is_type: bool = builtins
        .getattr("isinstance")?
        .call1((cls, builtins.getattr("type")?))?
        .extract()?;
    if !is_type {
        return Ok(false);
    }
    match builtins.getattr("issubclass")?.call1((cls, class_or_tuple)) {
        Ok(result) => result.extract(),
        Err(_) => Ok(false),
    }
}

fn get_sequence_types(py: Python<'_>) -> PyResult<Bound<'_, PyTuple>> {
    let collections_abc = py.import("collections.abc")?;
    PyTuple::new(
        py,
        [
            collections_abc.getattr("Sequence")?,
            py.import("builtins")?.getattr("list")?,
            py.import("builtins")?.getattr("tuple")?,
            py.import("builtins")?.getattr("set")?,
            py.import("builtins")?.getattr("frozenset")?,
            py.import("collections")?.getattr("deque")?,
        ],
    )
}

fn is_annotation_sequence(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    if annotation.is_none() {
        return Ok(false);
    }
    let builtins = py.import("builtins")?;
    let str_cls = builtins.getattr("str")?;
    let bytes_cls = builtins.getattr("bytes")?;
    if lenient_issubclass_impl(
        py,
        annotation,
        &PyTuple::new(py, [&str_cls, &bytes_cls])?.into_any(),
    )? {
        return Ok(false);
    }
    let seq_types = get_sequence_types(py)?;
    lenient_issubclass_impl(py, annotation, &seq_types.into_any())
}

fn is_sequence_annotation(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let origin = get_origin.call1((annotation,))?;

    Ok(is_annotation_sequence(py, annotation)? || is_annotation_sequence(py, &origin)?)
}

fn field_annotation_is_complex_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let annotated_type = typing.getattr("Annotated")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;

    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if field_annotation_is_complex_impl(py, &arg)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }

    if origin.is(&annotated_type) {
        let args = get_args.call1((annotation,))?;
        let first = args.get_item(0)?;
        return field_annotation_is_complex_impl(py, &first);
    }

    // Check against complex types
    let pydantic = py.import("pydantic")?;
    let base_model = pydantic.getattr("BaseModel")?;
    let mapping = py.import("collections.abc")?.getattr("Mapping")?;
    let upload_file = get_upload_file_class(py)?;

    let complex_types = PyTuple::new(py, [&base_model, &mapping, &upload_file])?;
    if lenient_issubclass_impl(py, annotation, &complex_types.into_any())? {
        return Ok(true);
    }
    if is_annotation_sequence(py, annotation)? {
        return Ok(true);
    }
    let dataclasses = py.import("dataclasses")?;
    if dataclasses
        .call_method1("is_dataclass", (annotation,))?
        .extract::<bool>()
        .unwrap_or(false)
    {
        return Ok(true);
    }

    // Check origin for complex types
    if !origin.is_none() {
        if lenient_issubclass_impl(
            py,
            &origin,
            &PyTuple::new(py, [&base_model, &mapping, &upload_file])?.into_any(),
        )? {
            return Ok(true);
        }
        if is_annotation_sequence(py, &origin)? {
            return Ok(true);
        }
        if origin.hasattr("__pydantic_core_schema__")? {
            return Ok(true);
        }
        if origin.hasattr("__get_pydantic_core_schema__")? {
            return Ok(true);
        }
    }

    Ok(false)
}

fn field_annotation_is_scalar_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let ellipsis = py.import("builtins")?.getattr("Ellipsis")?;
    if annotation.is(&ellipsis) {
        return Ok(true);
    }
    let is_complex = field_annotation_is_complex_impl(py, annotation)?;
    Ok(!is_complex)
}

fn field_annotation_is_scalar_sequence_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let mut at_least_one = false;
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if field_annotation_is_scalar_sequence_impl(py, &arg)? {
                at_least_one = true;
                continue;
            }
            if !field_annotation_is_scalar_impl(py, &arg)? {
                return Ok(false);
            }
        }
        return Ok(at_least_one);
    }

    if !is_sequence_annotation(py, annotation)? {
        return Ok(false);
    }

    let args = get_args.call1((annotation,))?;
    for sub in args.try_iter()? {
        let sub = sub?;
        if !field_annotation_is_scalar_impl(py, &sub)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_bytes_sequence_annotation_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if is_bytes_sequence_annotation_impl(py, &arg)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }

    if !is_sequence_annotation(py, annotation)? {
        return Ok(false);
    }

    let args = get_args.call1((annotation,))?;
    for sub in args.try_iter()? {
        let sub = sub?;
        let builtins = py.import("builtins")?;
        let bytes_cls = builtins.getattr("bytes")?;
        if !is_bytes_or_nonable_impl(py, &sub, &bytes_cls)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_bytes_or_nonable_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    bytes_cls: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    if lenient_issubclass_impl(py, annotation, bytes_cls)? {
        return Ok(true);
    }
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, bytes_cls)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn is_uploadfile_sequence_annotation_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if is_uploadfile_sequence_annotation_impl(py, &arg)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }

    if !is_sequence_annotation(py, annotation)? {
        return Ok(false);
    }

    let upload_file = get_upload_file_class(py)?;
    let args = get_args.call1((annotation,))?;
    for sub in args.try_iter()? {
        let sub = sub?;
        if !is_uploadfile_or_nonable_impl(py, &sub, &upload_file)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_uploadfile_or_nonable_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    upload_file: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    if lenient_issubclass_impl(py, annotation, upload_file)? {
        return Ok(true);
    }
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, upload_file)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn annotation_is_pydantic_v1_impl(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    v1_model: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    if lenient_issubclass_impl(py, annotation, v1_model)? {
        return Ok(true);
    }
    let typing = py.import("typing")?;
    let get_origin = typing.getattr("get_origin")?;
    let get_args = typing.getattr("get_args")?;
    let union_type = typing.getattr("Union")?;
    let types_mod = py.import("types")?;
    let py_union_type = types_mod.getattr("UnionType")?;

    let origin = get_origin.call1((annotation,))?;
    if origin.is(&union_type) || origin.is(&py_union_type) {
        let args = get_args.call1((annotation,))?;
        for arg in args.try_iter()? {
            let arg = arg?;
            if lenient_issubclass_impl(py, &arg, v1_model)? {
                return Ok(true);
            }
        }
    }
    if is_sequence_annotation(py, annotation)? {
        let args = get_args.call1((annotation,))?;
        for sub in args.try_iter()? {
            let sub = sub?;
            if annotation_is_pydantic_v1_impl(py, &sub, v1_model)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn get_upload_file_class(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    // Try fasterapi's own UploadFile first, fall back to starlette
    if let Ok(ds) = py.import("fasterapi.datastructures") {
        if let Ok(uf) = ds.getattr("UploadFile") {
            return Ok(uf);
        }
    }
    let starlette_ds = py.import("starlette.datastructures")?;
    starlette_ds.getattr("UploadFile")
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(lenient_issubclass, m)?)?;
    m.add_function(wrap_pyfunction!(field_annotation_is_sequence, m)?)?;
    m.add_function(wrap_pyfunction!(field_annotation_is_scalar, m)?)?;
    m.add_function(wrap_pyfunction!(field_annotation_is_scalar_sequence, m)?)?;
    m.add_function(wrap_pyfunction!(value_is_sequence, m)?)?;
    m.add_function(wrap_pyfunction!(is_bytes_or_nonable_bytes_annotation, m)?)?;
    m.add_function(wrap_pyfunction!(
        is_uploadfile_or_nonable_uploadfile_annotation,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(is_bytes_sequence_annotation, m)?)?;
    m.add_function(wrap_pyfunction!(is_uploadfile_sequence_annotation, m)?)?;
    m.add_function(wrap_pyfunction!(is_pydantic_v1_model_instance, m)?)?;
    m.add_function(wrap_pyfunction!(annotation_is_pydantic_v1, m)?)?;

    // Export PYDANTIC_VERSION_MINOR_TUPLE
    let py = m.py();
    let pydantic_version = py.import("pydantic.version")?;
    let version_str: String = pydantic_version.getattr("VERSION")?.extract()?;
    let parts: Vec<i32> = version_str
        .split('.')
        .take(2)
        .filter_map(|s| s.parse().ok())
        .collect();
    let tuple = PyTuple::new(py, parts)?;
    m.add("PYDANTIC_VERSION_MINOR_TUPLE", tuple)?;

    // Export sequence_types
    let seq_types = get_sequence_types(py)?;
    m.add("sequence_types", seq_types)?;

    Ok(())
}
