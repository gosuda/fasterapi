use std::collections::HashSet;
use std::ffi::CString;

use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{IntoPyDict, PyDict, PyList, PyModule, PyTuple};

use crate::di::models::Dependant;
use crate::params::param::ParamTypes;

const SOLVER_HELPER: &str = r#"
import inspect
from typing import Annotated, get_args, get_origin

from pydantic import TypeAdapter


SCALAR_TYPES = (str, int, float, bool, bytes)
SEQUENCE_ORIGINS = (list, tuple, set, frozenset)


def _is_sequence_annotation(annotation):
    origin = get_origin(annotation)
    return origin in SEQUENCE_ORIGINS


def _lookup_value(container, alias, annotation):
    if container is None:
        return None
    getter = getattr(container, "getlist", None)
    if getter is not None and _is_sequence_annotation(annotation):
        values = getter(alias)
        return values if values else None
    getter = getattr(container, "get", None)
    if getter is not None:
        return getter(alias)
    if isinstance(container, dict):
        return container.get(alias)
    return None


async def _resolve_body(request, body):
    if body is not None:
        return body
    if hasattr(request, "json"):
        candidate = request.json()
        if inspect.isawaitable(candidate):
            return await candidate
        return candidate
    if hasattr(request, "body"):
        candidate = request.body()
        if inspect.isawaitable(candidate):
            return await candidate
        return candidate
    return None


def _validate_field(field, raw_value):
    if raw_value is None:
        if field["required"]:
            raise ValueError(f"Missing required parameter '{field['name']}'")
        return field["default"]

    annotation = field["annotation"]
    if annotation is inspect._empty:
        return raw_value
    return TypeAdapter(annotation).validate_python(raw_value)


def _cache_key(dependant):
    scopes = tuple(dependant.security_scopes or ())
    if dependant.call is None:
        return (None, dependant.name, scopes)
    return (id(dependant.call), dependant.name, scopes)


async def _call_dependency(dependant, values, cleanup_stack=None):
    from contextlib import asynccontextmanager, contextmanager
    result = dependant.call(**values) if dependant.call is not None else None
    if inspect.isgenerator(result):
        # Wrap sync generator: yield first value, schedule cleanup via stack.
        # contextmanager expects exactly one yield, which matches FastAPI's
        # convention of yielding exactly once from a dependency generator.
        cm = contextmanager(dependant.call)(**values)
        if cleanup_stack is not None:
            @asynccontextmanager
            async def _wrap_sync_cm(cm):
                try:
                    yield cm.__enter__()
                except Exception:
                    if not cm.__exit__(*__import__('sys').exc_info()):
                        raise
                else:
                    cm.__exit__(None, None, None)
            return await cleanup_stack.enter_async_context(_wrap_sync_cm(cm))
        else:
            return cm.__enter__()
    if inspect.isasyncgen(result):
        cm = asynccontextmanager(dependant.call)(**values)
        if cleanup_stack is not None:
            return await cleanup_stack.enter_async_context(cm)
        else:
            return await cm.__aenter__()
    if inspect.isawaitable(result):
        return await result
    return result


async def solve_dependencies_impl(request, dependant, body=None, dependency_cache=None):
    from contextlib import AsyncExitStack
    if dependency_cache is None:
        dependency_cache = {}

    cleanup_stack = AsyncExitStack()
    async with cleanup_stack:
        values = {}
        resolved_body = body
        if dependant.body_params:
            resolved_body = await _resolve_body(request, body)

        for sub_dependant in dependant.dependencies:
            sub_values = await solve_dependencies_impl(
                request,
                sub_dependant,
                body=resolved_body,
                dependency_cache=dependency_cache,
            )
            cache_key = _cache_key(sub_dependant)
            if sub_dependant.use_cache and cache_key in dependency_cache:
                solved = dependency_cache[cache_key]
            else:
                solved = await _call_dependency(sub_dependant, sub_values, cleanup_stack)
                if sub_dependant.use_cache:
                    dependency_cache[cache_key] = solved
            if sub_dependant.name is not None:
                values[sub_dependant.name] = solved

        for field in dependant.path_params:
            raw = _lookup_value(request.path_params, field["alias"], field["annotation"])
            values[field["name"]] = _validate_field(field, raw)
        for field in dependant.query_params:
            raw = _lookup_value(request.query_params, field["alias"], field["annotation"])
            values[field["name"]] = _validate_field(field, raw)
        for field in dependant.header_params:
            raw = _lookup_value(request.headers, field["alias"], field["annotation"])
            values[field["name"]] = _validate_field(field, raw)
        for field in dependant.cookie_params:
            raw = _lookup_value(request.cookies, field["alias"], field["annotation"])
            values[field["name"]] = _validate_field(field, raw)
        for field in dependant.body_params:
            if isinstance(resolved_body, dict):
                raw = resolved_body.get(field["alias"])
            else:
                raw = resolved_body
            values[field["name"]] = _validate_field(field, raw)

        return values
"#;

fn py_none(py: Python<'_>) -> Py<PyAny> {
    py.None()
}

fn load_solver_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(SOLVER_HELPER).expect("solver helper must not contain NUL bytes");
    let filename = CString::new("fasterapi_di_solver.py").expect("static filename must be valid");
    let name = CString::new("fasterapi_di_solver").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

pub(crate) fn path_param_names(path: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut current = String::new();
    let mut inside = false;

    for ch in path.chars() {
        match ch {
            '{' => {
                inside = true;
                current.clear();
            }
            '}' if inside => {
                if !current.is_empty() {
                    names.insert(current.clone());
                }
                inside = false;
            }
            ':' if inside => {
                inside = false;
                if !current.is_empty() {
                    names.insert(current.clone());
                }
                current.clear();
            }
            _ if inside => current.push(ch),
            _ => {}
        }
    }

    names
}

fn is_dependency_marker(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    Ok(obj.hasattr("dependency")? && obj.hasattr("use_cache")?)
}

fn is_field_descriptor(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    Ok(obj.hasattr("in_")? || obj.hasattr("media_type")? || obj.hasattr("embed")?)
}

fn clone_py_any(obj: &Py<PyAny>) -> Py<PyAny> {
    Python::attach(|py| obj.clone_ref(py))
}

fn get_typed_globalns<'py>(
    py: Python<'py>,
    call: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let inspect = py.import("inspect")?;
    let unwrapped = inspect.call_method1("unwrap", (call,))?;
    match unwrapped.getattr("__globals__") {
        Ok(value) => Ok(value),
        Err(_) => Ok(PyDict::new(py).into_any()),
    }
}

fn annotation_is_empty(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    let inspect = py.import("inspect")?;
    Ok(annotation.is(&inspect.getattr("_empty")?))
}

struct AnalysedParam {
    annotation: Py<PyAny>,
    depends: Option<Py<PyAny>>,
    descriptor: Option<Py<PyAny>>,
    default: Option<Py<PyAny>>,
    required: bool,
}

fn analyse_parameter(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    default: &Bound<'_, PyAny>,
) -> PyResult<AnalysedParam> {
    let typing = py.import("typing")?;
    let any = typing.getattr("Any")?;
    let annotated = typing.getattr("Annotated")?;
    let origin = typing.call_method1("get_origin", (annotation,))?;

    let mut resolved_annotation = if annotation_is_empty(py, annotation)? {
        any.unbind().into_any()
    } else {
        annotation.clone().unbind()
    };
    let mut depends = None;
    let mut descriptor = None;
    let mut direct_default = if annotation_is_empty(py, default)? {
        None
    } else {
        Some(default.clone().unbind())
    };
    let mut required = direct_default.is_none();

    if origin.is(&annotated) {
        let args = typing.call_method1("get_args", (annotation,))?;
        let tuple = args.cast::<PyTuple>()?;
        if let Ok(first) = tuple.get_item(0) {
            resolved_annotation = first.unbind();
        }
        for index in (1..tuple.len()).rev() {
            let item = tuple.get_item(index)?;
            if depends.is_none() && is_dependency_marker(&item)? {
                depends = Some(item.unbind());
                direct_default = None;
                required = false;
                continue;
            }
            if descriptor.is_none() && is_field_descriptor(&item)? {
                descriptor = Some(item.unbind());
                direct_default = None;
                required = false;
            }
        }
    }

    if let Some(value) = &direct_default {
        let bound = value.bind(py);
        if depends.is_none() && is_dependency_marker(bound)? {
            depends = Some(bound.clone().unbind());
            direct_default = None;
            required = false;
        } else if descriptor.is_none() && is_field_descriptor(bound)? {
            descriptor = Some(bound.clone().unbind());
            direct_default = None;
            required = false;
        }
    }

    Ok(AnalysedParam {
        annotation: resolved_annotation,
        depends,
        descriptor,
        default: direct_default,
        required,
    })
}

fn param_source(py: Python<'_>, descriptor: Option<&Py<PyAny>>) -> PyResult<Option<&'static str>> {
    let Some(descriptor) = descriptor else {
        return Ok(None);
    };
    let descriptor = descriptor.bind(py);
    if descriptor.hasattr("in_")? {
        let location = descriptor.getattr("in_")?.extract::<ParamTypes>()?;
        let source = match location {
            ParamTypes::Path => "path",
            ParamTypes::Query => "query",
            ParamTypes::Header => "header",
            ParamTypes::Cookie => "cookie",
        };
        return Ok(Some(source));
    }
    if descriptor.hasattr("media_type")? || descriptor.hasattr("embed")? {
        return Ok(Some("body"));
    }
    Ok(None)
}

fn is_scalar_annotation(py: Python<'_>, annotation: &Bound<'_, PyAny>) -> PyResult<bool> {
    if annotation_is_empty(py, annotation)? {
        return Ok(true);
    }

    let builtins = py.import("builtins")?;
    for type_name in ["str", "int", "float", "bool", "bytes"] {
        if annotation.is(&builtins.getattr(type_name)?) {
            return Ok(true);
        }
    }

    let typing = py.import("typing")?;
    let origin = typing.call_method1("get_origin", (annotation,))?;
    if !origin.is_none() {
        let args = typing.call_method1("get_args", (annotation,))?;
        let tuple = args.cast::<PyTuple>()?;
        let mut is_sequence_origin = false;
        for type_name in ["list", "tuple", "set", "frozenset"] {
            if origin.is(&builtins.getattr(type_name)?) {
                is_sequence_origin = true;
                break;
            }
        }
        if is_sequence_origin {
            for item in tuple.iter() {
                if !is_scalar_annotation(py, &item)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        if origin.repr()?.to_string().contains("Union") {
            for item in tuple.iter() {
                if item.is_none() {
                    continue;
                }
                if !is_scalar_annotation(py, &item)? {
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        return Ok(false);
    }

    let inspect = py.import("inspect")?;
    if inspect
        .call_method1("isclass", (annotation,))?
        .extract::<bool>()?
    {
        let pydantic = py.import("pydantic")?;
        let issubclass = builtins.getattr("issubclass")?;
        if issubclass
            .call1((annotation, pydantic.getattr("BaseModel")?))?
            .extract::<bool>()?
        {
            return Ok(false);
        }
        if annotation.getattr("__module__")?.extract::<String>()? == "builtins" {
            return Ok(true);
        }
    }

    Ok(false)
}

fn field_alias(
    py: Python<'_>,
    name: &str,
    source: &str,
    descriptor: Option<&Py<PyAny>>,
) -> PyResult<String> {
    let mut alias = name.to_owned();
    if let Some(descriptor) = descriptor {
        let descriptor = descriptor.bind(py);
        if let Ok(value) = descriptor.getattr("alias") {
            if !value.is_none() {
                alias = value.extract::<String>()?;
            }
        }
        if source == "header" && alias == name {
            let convert_underscores = match descriptor.getattr("convert_underscores") {
                Ok(value) => value.extract::<bool>()?,
                Err(_) => true,
            };
            if convert_underscores {
                alias = name.replace('_', "-");
            }
        }
    }
    Ok(alias)
}

fn build_field(
    py: Python<'_>,
    name: &str,
    alias: &str,
    source: &str,
    annotation: &Py<PyAny>,
    default: Option<&Py<PyAny>>,
    required: bool,
) -> PyResult<Py<PyAny>> {
    let field = PyDict::new(py);
    field.set_item("name", name)?;
    field.set_item("alias", alias)?;
    field.set_item("source", source)?;
    field.set_item("annotation", annotation.bind(py))?;
    field.set_item("required", required)?;
    if let Some(default) = default {
        field.set_item("default", default.bind(py))?;
    } else {
        field.set_item("default", py.None())?;
    }
    Ok(field.into_any().unbind())
}

fn append_field(dependant: &mut Dependant, source: &str, field: Py<PyAny>) {
    match source {
        "path" => dependant.path_params.push(field),
        "query" => dependant.query_params.push(field),
        "header" => dependant.header_params.push(field),
        "cookie" => dependant.cookie_params.push(field),
        _ => dependant.body_params.push(field),
    }
}

fn dependency_scopes(py: Python<'_>, depends: &Py<PyAny>) -> PyResult<Option<Vec<String>>> {
    let depends = depends.bind(py);
    match depends.getattr("scopes") {
        Ok(value) if !value.is_none() => value.extract::<Vec<String>>().map(Some),
        Ok(_) | Err(_) => Ok(None),
    }
}

fn internal_get_param_sub_dependant(
    py: Python<'_>,
    param_name: String,
    depends: Py<PyAny>,
    path: String,
    security_scopes: Option<Vec<String>>,
) -> PyResult<Dependant> {
    let depends_bound = depends.bind(py);
    let dependency = depends_bound.getattr("dependency")?;
    if dependency.is_none() {
        return Err(PyTypeError::new_err(format!(
            "Dependency for parameter {param_name:?} must be callable",
        )));
    }

    let mut combined_scopes = security_scopes.unwrap_or_default();
    if let Some(scopes) = dependency_scopes(py, &depends)? {
        combined_scopes.extend(scopes);
    }
    let use_cache = depends_bound.getattr("use_cache")?.extract::<bool>()?;

    internal_get_dependant(
        py,
        path,
        dependency.unbind(),
        Some(param_name),
        (!combined_scopes.is_empty()).then_some(combined_scopes),
        use_cache,
    )
}

fn internal_get_dependant(
    py: Python<'_>,
    path: String,
    call: Py<PyAny>,
    name: Option<String>,
    security_scopes: Option<Vec<String>>,
    use_cache: bool,
) -> PyResult<Dependant> {
    let inspect = py.import("inspect")?;
    let signature = get_typed_signature(py, clone_py_any(&call))?;
    let params = signature
        .bind(py)
        .getattr("parameters")?
        .call_method0("values")?;
    let mut dependant = Dependant::new(
        Some(path.clone()),
        Some(clone_py_any(&call)),
        name,
        security_scopes,
        use_cache,
    );
    let path_names = path_param_names(&path);

    for param in params.try_iter()? {
        let param = param?;
        let param_name = param.getattr("name")?.extract::<String>()?;
        let annotation = param.getattr("annotation")?;
        let default = param.getattr("default")?;
        let analysed = analyse_parameter(py, &annotation, &default)?;

        if let Some(depends) = analysed.depends {
            let sub_dependant = internal_get_param_sub_dependant(
                py,
                param_name.clone(),
                depends.clone_ref(py),
                path.clone(),
                dependant.security_scopes.clone(),
            )?;
            if let Some(scopes) = dependency_scopes(py, &depends)? {
                let requirement = PyDict::new(py);
                requirement.set_item("name", &param_name)?;
                requirement.set_item("scopes", scopes)?;
                dependant
                    .security_requirements
                    .push(requirement.into_any().unbind());
            }
            dependant.dependencies.push(Py::new(py, sub_dependant)?);
            continue;
        }

        let mut source = param_source(py, analysed.descriptor.as_ref())?.unwrap_or(
            if path_names.contains(&param_name) {
                "path"
            } else if is_scalar_annotation(py, analysed.annotation.bind(py))? {
                "query"
            } else {
                "body"
            },
        );
        let alias = field_alias(py, &param_name, source, analysed.descriptor.as_ref())?;
        let mut required = analysed.required;
        let mut default_value = analysed.default;
        if source == "path" {
            required = true;
            default_value = None;
        }
        if source == "query" && analysed.descriptor.is_some() && path_names.contains(&param_name) {
            source = "path";
        }

        let field = build_field(
            py,
            &param_name,
            &alias,
            source,
            &analysed.annotation,
            default_value.as_ref(),
            required,
        )?;
        append_field(&mut dependant, source, field);
    }

    let _ = inspect;
    Ok(dependant)
}

#[pyfunction]
fn get_typed_annotation(
    py: Python<'_>,
    annotation: Py<PyAny>,
    globalns: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    if annotation.bind(py).extract::<String>().is_ok() {
        let builtins = py.import("builtins")?;
        let resolved = builtins.getattr("eval")?.call1((
            annotation.bind(py),
            globalns.bind(py),
            globalns.bind(py),
        ))?;
        return Ok(resolved.unbind());
    }
    Ok(annotation)
}

#[pyfunction]
fn get_typed_signature(py: Python<'_>, call: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let inspect = py.import("inspect")?;
    let signature = inspect.call_method1("signature", (call.bind(py),))?;
    let globalns = get_typed_globalns(py, call.bind(py))?;
    let parameter_type = inspect.getattr("Parameter")?;
    let list = PyList::empty(py);

    for param in signature
        .getattr("parameters")?
        .call_method0("values")?
        .try_iter()?
    {
        let param = param?;
        let resolved_annotation = get_typed_annotation(
            py,
            param.getattr("annotation")?.unbind(),
            globalns.clone().unbind(),
        )?;
        let typed = parameter_type.call(
            (),
            Some(
                &[
                    ("name", param.getattr("name")?),
                    ("kind", param.getattr("kind")?),
                    ("default", param.getattr("default")?),
                    ("annotation", resolved_annotation.bind(py).clone()),
                ]
                .into_py_dict(py)?,
            ),
        )?;
        list.append(typed)?;
    }

    Ok(inspect.getattr("Signature")?.call1((list,))?.unbind())
}

#[pyfunction]
#[pyo3(signature = (*, path=String::new(), call, name=None, security_scopes=None, use_cache=true))]
fn get_dependant(
    py: Python<'_>,
    path: String,
    call: Py<PyAny>,
    name: Option<String>,
    security_scopes: Option<Vec<String>>,
    use_cache: bool,
) -> PyResult<Dependant> {
    internal_get_dependant(py, path, call, name, security_scopes, use_cache)
}

#[pyfunction]
#[pyo3(signature = (*, param_name, depends, path, security_scopes=None))]
fn get_param_sub_dependant(
    py: Python<'_>,
    param_name: String,
    depends: Py<PyAny>,
    path: String,
    security_scopes: Option<Vec<String>>,
) -> PyResult<Dependant> {
    internal_get_param_sub_dependant(py, param_name, depends, path, security_scopes)
}

#[pyfunction]
#[pyo3(signature = (request, dependant, body=None, dependency_cache=None))]
fn solve_dependencies(
    py: Python<'_>,
    request: Py<PyAny>,
    dependant: Py<Dependant>,
    body: Option<Py<PyAny>>,
    dependency_cache: Option<Py<PyAny>>,
) -> PyResult<Bound<'_, PyAny>> {
    let helper = load_solver_helper(py)?;
    let solve = helper.getattr("solve_dependencies_impl")?.unbind();
    let body = body.unwrap_or_else(|| py_none(py));
    let dependency_cache = dependency_cache.unwrap_or_else(|| PyDict::new(py).into_any().unbind());

    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
            let result = solve.bind(py).call1((
                request.bind(py),
                dependant.bind(py),
                body.bind(py),
                dependency_cache.bind(py),
            ))?;
            Ok(result.unbind())
        })?;
        let future = Python::attach(|py| {
            pyo3_async_runtimes::tokio::into_future(awaitable.bind(py).clone())
        })?;
        future.await
    })
}

// ---------------------------------------------------------------------------
// get_flat_dependant — recursively flatten a Dependant's dependency tree
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (dependant, *, skip_repeats=false))]
fn get_flat_dependant(
    py: Python<'_>,
    dependant: &Bound<'_, Dependant>,
    skip_repeats: bool,
) -> PyResult<Dependant> {
    // Track visited callables by Python id to guard against cycles.
    let visited = PyList::empty(py);
    get_flat_dependant_inner(py, dependant, skip_repeats, &visited)
}

fn get_flat_dependant_inner(
    py: Python<'_>,
    dependant: &Bound<'_, Dependant>,
    skip_repeats: bool,
    visited: &Bound<'_, PyList>,
) -> PyResult<Dependant> {
    let d = dependant.borrow();

    // Record this node's identity so we can skip it on re-encounter.
    let cache_key = dependant_cache_key(py, &d)?;
    visited.append(&cache_key)?;

    let mut flat = Dependant::new(
        d.path.clone(),
        d.call.as_ref().map(|c| c.clone_ref(py)),
        d.name.clone(),
        d.security_scopes.clone(),
        d.use_cache,
    );
    // Copy own params (clone each Py reference).
    flat.path_params = d.path_params.iter().map(|p| p.clone_ref(py)).collect();
    flat.query_params = d.query_params.iter().map(|p| p.clone_ref(py)).collect();
    flat.header_params = d.header_params.iter().map(|p| p.clone_ref(py)).collect();
    flat.cookie_params = d.cookie_params.iter().map(|p| p.clone_ref(py)).collect();
    flat.body_params = d.body_params.iter().map(|p| p.clone_ref(py)).collect();

    for sub_dep_py in &d.dependencies {
        let sub_dep = sub_dep_py.bind(py);
        if skip_repeats {
            let sub_key = dependant_cache_key(py, &sub_dep.borrow())?;
            if visited.contains(&sub_key)? {
                continue;
            }
        }
        let flat_sub = get_flat_dependant_inner(py, sub_dep, skip_repeats, visited)?;
        // Merge sub's params into flat.
        flat.path_params
            .extend(flat_sub.path_params.iter().map(|p| p.clone_ref(py)));
        flat.query_params
            .extend(flat_sub.query_params.iter().map(|p| p.clone_ref(py)));
        flat.header_params
            .extend(flat_sub.header_params.iter().map(|p| p.clone_ref(py)));
        flat.cookie_params
            .extend(flat_sub.cookie_params.iter().map(|p| p.clone_ref(py)));
        flat.body_params
            .extend(flat_sub.body_params.iter().map(|p| p.clone_ref(py)));
    }

    Ok(flat)
}

/// Build a hashable cache key for cycle detection: `(id(call), name, scopes)`.
fn dependant_cache_key(py: Python<'_>, d: &Dependant) -> PyResult<Py<PyAny>> {
    let call_id: Py<PyAny> = match &d.call {
        Some(call) => {
            let builtins = py.import("builtins")?;
            builtins.call_method1("id", (call.bind(py),))?.unbind()
        }
        None => py.None(),
    };
    let name: Py<PyAny> = match &d.name {
        Some(n) => n.into_pyobject(py)?.into_any().unbind(),
        None => py.None(),
    };
    let scopes = match &d.security_scopes {
        Some(s) => PyTuple::new(py, s)?.into_any().unbind(),
        None => PyTuple::empty(py).into_any().unbind(),
    };
    Ok(
        PyTuple::new(py, [call_id.bind(py), name.bind(py), scopes.bind(py)])?
            .into_any()
            .unbind(),
    )
}

// ---------------------------------------------------------------------------
// get_flat_params — flat dependant → combined param list
// ---------------------------------------------------------------------------

#[pyfunction]
fn get_flat_params(py: Python<'_>, dependant: &Bound<'_, Dependant>) -> PyResult<Py<PyAny>> {
    let flat = get_flat_dependant(py, dependant, true)?;
    let result = PyList::empty(py);
    for p in &flat.path_params {
        result.append(p.bind(py))?;
    }
    for p in &flat.query_params {
        result.append(p.bind(py))?;
    }
    for p in &flat.header_params {
        result.append(p.bind(py))?;
    }
    for p in &flat.cookie_params {
        result.append(p.bind(py))?;
    }
    for p in &flat.body_params {
        result.append(p.bind(py))?;
    }
    Ok(result.into_any().unbind())
}

// ---------------------------------------------------------------------------
// _should_embed_body_fields
// ---------------------------------------------------------------------------

#[pyfunction]
fn _should_embed_body_fields(py: Python<'_>, fields: &Bound<'_, PyList>) -> PyResult<bool> {
    if fields.is_empty() {
        return Ok(false);
    }

    // Collect unique field names — multiple deps may share the same field.
    let name_set = PyList::empty(py);
    for field_any in fields.try_iter()? {
        let field_any = field_any?;
        let name = field_any.getattr("name")?;
        if !name_set.contains(&name)? {
            name_set.append(&name)?;
        }
    }
    if name_set.len() > 1 {
        return Ok(true);
    }

    let first_field = fields.get_item(0)?;
    let field_info = first_field.getattr("field_info")?;

    // If it explicitly specifies embed=True, it must be embedded.
    if let Ok(embed) = field_info.getattr("embed") {
        if embed.extract::<bool>().unwrap_or(false) {
            return Ok(true);
        }
    }

    // If it's a Form (not a BaseModel or union of BaseModels), embed.
    let params_mod = crate::import_core(py)?.getattr("params")?;
    let form_cls = params_mod.getattr("Form")?;
    let builtins = py.import("builtins")?;
    let isinstance = builtins.getattr("isinstance")?;
    if isinstance
        .call1((&field_info, &form_cls))?
        .extract::<bool>()?
    {
        let annotation = field_info.getattr("annotation")?;
        let pydantic = py.import("pydantic")?;
        let base_model = pydantic.getattr("BaseModel")?;
        let shared = crate::import_core(py)?.getattr("compat")?;
        let lenient_issubclass = shared.getattr("lenient_issubclass")?;
        let is_base = lenient_issubclass.call1((&annotation, &base_model))?;
        if !is_base.extract::<bool>()? {
            return Ok(true);
        }
    }

    Ok(false)
}

// ---------------------------------------------------------------------------
// get_body_field — compute the single body field from body_params
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (*, flat_dependant, name, embed_body_fields))]
fn get_body_field(
    py: Python<'_>,
    flat_dependant: &Bound<'_, Dependant>,
    name: &str,
    embed_body_fields: bool,
) -> PyResult<Py<PyAny>> {
    let d = flat_dependant.borrow();
    if d.body_params.is_empty() {
        return Ok(py.None());
    }

    if !embed_body_fields {
        return Ok(d.body_params[0].clone_ref(py));
    }

    // Create a composite body model.
    let model_name = format!("Body_{name}");
    let body_params_list = PyList::new(py, d.body_params.iter().map(|p| p.bind(py)))?;

    let compat = crate::import_core(py)?.getattr("compat")?;
    let create_body_model = compat.getattr("create_body_model")?;
    let body_model = create_body_model.call(
        (),
        Some(
            &[
                ("fields", body_params_list.as_any()),
                (
                    "model_name",
                    model_name.into_pyobject(py)?.into_any().as_any(),
                ),
            ]
            .into_py_dict(py)?,
        ),
    )?;

    // Determine if any body param is required.
    let mut required = false;
    for p in &d.body_params {
        let fi = p.bind(py).getattr("field_info")?;
        if fi.call_method0("is_required")?.extract::<bool>()? {
            required = true;
            break;
        }
    }

    // Determine field info class: File > Form > Body.
    let params_mod = crate::import_core(py)?.getattr("params")?;
    let file_cls = params_mod.getattr("File")?;
    let form_cls = params_mod.getattr("Form")?;
    let body_cls = params_mod.getattr("Body")?;
    let builtins = py.import("builtins")?;
    let isinstance = builtins.getattr("isinstance")?;

    let mut has_file = false;
    let mut has_form = false;
    for p in &d.body_params {
        let fi = p.bind(py).getattr("field_info")?;
        if isinstance.call1((&fi, &file_cls))?.extract::<bool>()? {
            has_file = true;
            break;
        }
        if isinstance.call1((&fi, &form_cls))?.extract::<bool>()? {
            has_form = true;
        }
    }

    let kwargs = PyDict::new(py);
    kwargs.set_item("annotation", &body_model)?;
    kwargs.set_item("alias", "body")?;
    if !required {
        kwargs.set_item("default", py.None())?;
    }

    let field_info_instance = if has_file {
        file_cls.call((), Some(&kwargs))?
    } else if has_form {
        form_cls.call((), Some(&kwargs))?
    } else {
        // For Body, check if all body params share the same media_type.
        let mut media_types: Vec<String> = Vec::new();
        for p in &d.body_params {
            let fi = p.bind(py).getattr("field_info")?;
            if isinstance.call1((&fi, &body_cls))?.extract::<bool>()? {
                if let Ok(mt) = fi.getattr("media_type") {
                    if let Ok(s) = mt.extract::<String>() {
                        media_types.push(s);
                    }
                }
            }
        }
        let unique: HashSet<&str> = media_types.iter().map(String::as_str).collect();
        if unique.len() == 1 {
            kwargs.set_item("media_type", media_types[0].as_str())?;
        }
        body_cls.call((), Some(&kwargs))?
    };

    let utils_mod = crate::import_core(py)?.getattr("utils")?;
    let create_mf = utils_mod.getattr("create_model_field")?;
    let mf_kwargs = PyDict::new(py);
    mf_kwargs.set_item("name", "body")?;
    mf_kwargs.set_item("type_", &body_model)?;
    mf_kwargs.set_item("alias", "body")?;
    mf_kwargs.set_item("field_info", &field_info_instance)?;
    let result = create_mf.call((), Some(&mf_kwargs))?;
    Ok(result.unbind())
}

// ---------------------------------------------------------------------------
// get_typed_return_annotation
// ---------------------------------------------------------------------------

#[pyfunction]
fn get_typed_return_annotation(py: Python<'_>, call: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let inspect = py.import("inspect")?;
    let signature = inspect.call_method1("signature", (call.bind(py),))?;
    let annotation = signature.getattr("return_annotation")?;

    if annotation.is(&inspect.getattr("Signature")?.getattr("empty")?) {
        return Ok(py.None());
    }

    let globalns = get_typed_globalns(py, call.bind(py))?;
    get_typed_annotation(py, annotation.unbind(), globalns.unbind())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(get_typed_annotation, m)?)?;
    m.add_function(wrap_pyfunction!(get_typed_signature, m)?)?;
    m.add_function(wrap_pyfunction!(get_dependant, m)?)?;
    m.add_function(wrap_pyfunction!(get_param_sub_dependant, m)?)?;
    m.add_function(wrap_pyfunction!(solve_dependencies, m)?)?;
    m.add_function(wrap_pyfunction!(get_flat_dependant, m)?)?;
    m.add_function(wrap_pyfunction!(get_flat_params, m)?)?;
    m.add_function(wrap_pyfunction!(_should_embed_body_fields, m)?)?;
    m.add_function(wrap_pyfunction!(get_body_field, m)?)?;
    m.add_function(wrap_pyfunction!(get_typed_return_annotation, m)?)?;
    Ok(())
}

// Pure-Rust tests (no Python interpreter needed).
#[cfg(test)]
mod pure_tests {
    use super::*;

    // -------------------------------------------------------------------
    // path_param_names
    // -------------------------------------------------------------------

    #[test]
    fn path_param_names_single() {
        let names = path_param_names("/items/{item_id}");
        assert_eq!(names.len(), 1);
        assert!(names.contains("item_id"));
    }

    #[test]
    fn path_param_names_multiple() {
        let names = path_param_names("/users/{user_id}/posts/{post_id}");
        assert_eq!(names.len(), 2);
        assert!(names.contains("user_id"));
        assert!(names.contains("post_id"));
    }

    #[test]
    fn path_param_names_no_params() {
        let names = path_param_names("/items/all");
        assert!(names.is_empty());
    }

    #[test]
    fn path_param_names_empty_path() {
        let names = path_param_names("");
        assert!(names.is_empty());
    }

    #[test]
    fn path_param_names_with_type_hint_colon() {
        // "/items/{item_id:int}" — colon terminates the name.
        let names = path_param_names("/items/{item_id:int}");
        assert_eq!(names.len(), 1);
        assert!(names.contains("item_id"));
    }

    #[test]
    fn path_param_names_empty_braces_skipped() {
        let names = path_param_names("/items/{}");
        assert!(names.is_empty());
    }

    #[test]
    fn path_param_names_adjacent_params() {
        let names = path_param_names("/{a}{b}");
        assert_eq!(names.len(), 2);
        assert!(names.contains("a"));
        assert!(names.contains("b"));
    }

    #[test]
    fn path_param_names_trailing_text() {
        let names = path_param_names("/files/{path}.json");
        assert_eq!(names.len(), 1);
        assert!(names.contains("path"));
    }

    #[test]
    fn path_param_names_duplicate_name_deduped() {
        // Same param name appears twice — HashSet deduplicates.
        let names = path_param_names("/{id}/sub/{id}");
        assert_eq!(names.len(), 1);
        assert!(names.contains("id"));
    }

    #[test]
    fn path_param_names_unclosed_brace_ignored() {
        // Malformed: opening brace without closing.
        let names = path_param_names("/items/{broken");
        assert!(names.is_empty());
    }

    // -------------------------------------------------------------------
    // append_field — routing to the correct vec
    // -------------------------------------------------------------------

    // append_field needs Py<PyAny>, tested below in Python-backed block.
}

// Python-backed tests.
#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::exceptions::PyValueError;
    use pyo3::types::PyString;

    fn module_from_code<'py>(
        py: Python<'py>,
        name: &str,
        code: &str,
    ) -> PyResult<Bound<'py, PyModule>> {
        let code = CString::new(code).expect("test code must not contain NUL bytes");
        let filename =
            CString::new(format!("{name}.py")).expect("filename must not contain NUL bytes");
        let name = CString::new(name).expect("module name must not contain NUL bytes");
        PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
    }

    // -------------------------------------------------------------------
    // get_typed_annotation
    // -------------------------------------------------------------------

    #[test]
    fn get_typed_annotation_resolves_forward_ref() {
        Python::initialize();
        Python::attach(|py| {
            let module =
                module_from_code(py, "typed_annotation_test", "class User:\n    pass\n").unwrap();
            let globals = module.dict();
            let annotation = PyString::new(py, "User").into_any().unbind();
            let resolved =
                get_typed_annotation(py, annotation, globals.clone().into_any().unbind()).unwrap();
            assert_eq!(
                resolved
                    .bind(py)
                    .getattr("__name__")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "User"
            );
        });
    }

    #[test]
    fn get_typed_annotation_resolves_none_string_to_none_type() {
        Python::initialize();
        Python::attach(|py| {
            let globals = pyo3::types::PyDict::new(py);
            let annotation = PyString::new(py, "None").into_any().unbind();
            let resolved =
                get_typed_annotation(py, annotation, globals.into_any().unbind()).unwrap();
            // "None" evaluates to Python's None; its type is NoneType.
            assert!(resolved.bind(py).is_none());
        });
    }

    #[test]
    fn get_typed_annotation_passes_through_non_string() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            let int_type = builtins.getattr("int").unwrap().unbind();
            let globals = pyo3::types::PyDict::new(py).into_any().unbind();
            let resolved = get_typed_annotation(py, int_type, globals).unwrap();
            assert_eq!(
                resolved
                    .bind(py)
                    .getattr("__name__")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "int"
            );
        });
    }

    // -------------------------------------------------------------------
    // is_dependency_marker
    // -------------------------------------------------------------------

    #[test]
    fn is_dependency_marker_recognises_depends() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(
                py,
                "marker_test",
                "class Marker:\n    dependency = None\n    use_cache = True\n",
            )
            .unwrap();
            let marker = module.getattr("Marker").unwrap().call0().unwrap();
            assert!(is_dependency_marker(&marker).unwrap());
        });
    }

    #[test]
    fn is_dependency_marker_rejects_plain_object() {
        Python::initialize();
        Python::attach(|py| {
            let obj = py.eval(c"42", None, None).unwrap();
            assert!(!is_dependency_marker(&obj).unwrap());
        });
    }

    #[test]
    fn is_dependency_marker_rejects_partial_attrs() {
        Python::initialize();
        Python::attach(|py| {
            let module =
                module_from_code(py, "partial_marker", "class Half:\n    dependency = None\n")
                    .unwrap();
            let obj = module.getattr("Half").unwrap().call0().unwrap();
            assert!(!is_dependency_marker(&obj).unwrap());
        });
    }

    // -------------------------------------------------------------------
    // is_field_descriptor
    // -------------------------------------------------------------------

    #[test]
    fn is_field_descriptor_with_in_attr() {
        Python::initialize();
        Python::attach(|py| {
            let module =
                module_from_code(py, "descriptor_test", "class Desc:\n    in_ = 'query'\n")
                    .unwrap();
            let desc = module.getattr("Desc").unwrap().call0().unwrap();
            assert!(is_field_descriptor(&desc).unwrap());
        });
    }

    #[test]
    fn is_field_descriptor_with_media_type() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(
                py,
                "body_desc",
                "class BodyDesc:\n    media_type = 'application/json'\n",
            )
            .unwrap();
            let desc = module.getattr("BodyDesc").unwrap().call0().unwrap();
            assert!(is_field_descriptor(&desc).unwrap());
        });
    }

    #[test]
    fn is_field_descriptor_rejects_plain_object() {
        Python::initialize();
        Python::attach(|py| {
            let obj = py.eval(c"'hello'", None, None).unwrap();
            assert!(!is_field_descriptor(&obj).unwrap());
        });
    }

    // -------------------------------------------------------------------
    // is_scalar_annotation
    // -------------------------------------------------------------------

    #[test]
    fn is_scalar_annotation_basic_types() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            for type_name in ["str", "int", "float", "bool", "bytes"] {
                let ann = builtins.getattr(type_name).unwrap();
                assert!(
                    is_scalar_annotation(py, &ann).unwrap(),
                    "{type_name} should be scalar",
                );
            }
        });
    }

    #[test]
    fn is_scalar_annotation_empty_is_scalar() {
        // inspect._empty annotation is considered scalar.
        Python::initialize();
        Python::attach(|py| {
            let inspect = py.import("inspect").unwrap();
            let empty = inspect.getattr("_empty").unwrap();
            assert!(is_scalar_annotation(py, &empty).unwrap());
        });
    }

    #[test]
    fn is_scalar_annotation_tuple_of_int_is_scalar() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(py, "tuple_ann", "ann = tuple[int, str]\n").unwrap();
            let ann = module.getattr("ann").unwrap();
            assert!(is_scalar_annotation(py, &ann).unwrap());
        });
    }

    #[test]
    fn is_scalar_annotation_dict_is_not_scalar() {
        // dict[str, int] has get_origin != None, but origin is not a sequence type.
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(py, "dict_ann", "ann = dict[str, int]\n").unwrap();
            let ann = module.getattr("ann").unwrap();
            assert!(!is_scalar_annotation(py, &ann).unwrap());
        });
    }

    // -------------------------------------------------------------------
    // field_alias
    // -------------------------------------------------------------------

    #[test]
    fn field_alias_default_is_name() {
        Python::initialize();
        Python::attach(|py| {
            let alias = field_alias(py, "my_param", "query", None).unwrap();
            assert_eq!(alias, "my_param");
        });
    }

    #[test]
    fn field_alias_header_converts_underscores() {
        Python::initialize();
        Python::attach(|py| {
            // With no descriptor but header source, default still returns name as-is.
            // (convert_underscores only applies when descriptor is present.)
            let alias = field_alias(py, "x_custom_header", "header", None).unwrap();
            assert_eq!(alias, "x_custom_header");
        });
    }

    #[test]
    fn field_alias_header_with_descriptor_converts_underscores() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(
                py, "header_desc",
                "class Desc:\n    alias = None\n    convert_underscores = True\n    in_ = 'header'\n",
            ).unwrap();
            let desc = module.getattr("Desc").unwrap().call0().unwrap().unbind();
            let alias = field_alias(py, "x_custom_header", "header", Some(&desc)).unwrap();
            assert_eq!(alias, "x-custom-header");
        });
    }

    // -------------------------------------------------------------------
    // build_field
    // -------------------------------------------------------------------

    #[test]
    fn build_field_creates_dict_with_all_keys() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            let int_type = builtins.getattr("int").unwrap().unbind();
            let field =
                build_field(py, "item_id", "item_id", "path", &int_type, None, true).unwrap();
            let dict = field.bind(py).cast::<pyo3::types::PyDict>().unwrap();
            assert_eq!(
                dict.get_item("name")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "item_id"
            );
            assert_eq!(
                dict.get_item("alias")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "item_id"
            );
            assert_eq!(
                dict.get_item("source")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "path"
            );
            assert!(
                dict.get_item("required")
                    .unwrap()
                    .unwrap()
                    .extract::<bool>()
                    .unwrap()
            );
            assert!(dict.get_item("default").unwrap().unwrap().is_none());
        });
    }

    #[test]
    fn build_field_with_default_value() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            let str_type = builtins.getattr("str").unwrap().unbind();
            let default_val = PyString::new(py, "hello").into_any().unbind();
            let field =
                build_field(py, "q", "q", "query", &str_type, Some(&default_val), false).unwrap();
            let dict = field.bind(py).cast::<pyo3::types::PyDict>().unwrap();
            assert!(
                !dict
                    .get_item("required")
                    .unwrap()
                    .unwrap()
                    .extract::<bool>()
                    .unwrap()
            );
            assert_eq!(
                dict.get_item("default")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "hello"
            );
        });
    }

    // -------------------------------------------------------------------
    // append_field
    // -------------------------------------------------------------------

    #[test]
    fn append_field_routes_to_correct_vec() {
        Python::initialize();
        Python::attach(|py| {
            let mut d = Dependant::new(None, None, None, None, true);

            let sources = ["path", "query", "header", "cookie", "body"];
            for source in sources {
                let obj = py.eval(c"42", None, None).unwrap().unbind();
                append_field(&mut d, source, obj);
            }

            assert_eq!(d.path_params.len(), 1);
            assert_eq!(d.query_params.len(), 1);
            assert_eq!(d.header_params.len(), 1);
            assert_eq!(d.cookie_params.len(), 1);
            assert_eq!(d.body_params.len(), 1);
        });
    }

    #[test]
    fn append_field_unknown_source_falls_to_body() {
        Python::initialize();
        Python::attach(|py| {
            let mut d = Dependant::new(None, None, None, None, true);
            let obj = py.eval(c"99", None, None).unwrap().unbind();
            append_field(&mut d, "unknown", obj);
            assert_eq!(d.body_params.len(), 1);
            assert!(d.path_params.is_empty());
        });
    }

    // -------------------------------------------------------------------
    // get_typed_signature
    // -------------------------------------------------------------------

    #[test]
    fn get_typed_signature_basic_function() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(
                py,
                "sig_test",
                "def greet(name: str, count: int = 1):\n    pass\n",
            )
            .unwrap();
            let func = module.getattr("greet").unwrap().unbind();
            let sig = get_typed_signature(py, func).unwrap();
            let params: Vec<String> = sig
                .bind(py)
                .getattr("parameters")
                .unwrap()
                .call_method0("keys")
                .unwrap()
                .try_iter()
                .unwrap()
                .map(|p| p.unwrap().extract::<String>().unwrap())
                .collect();
            assert_eq!(params, vec!["name", "count"]);
        });
    }

    #[test]
    fn get_typed_signature_resolves_string_annotations() {
        Python::initialize();
        Python::attach(|py| {
            let module = module_from_code(
                py,
                "forward_sig",
                "class Foo:\n    pass\n\ndef bar(x: 'Foo') -> None:\n    pass\n",
            )
            .unwrap();
            let func = module.getattr("bar").unwrap().unbind();
            let sig = get_typed_signature(py, func).unwrap();
            let params = sig.bind(py).getattr("parameters").unwrap();
            let x_param = params.get_item("x").unwrap();
            let ann = x_param.getattr("annotation").unwrap();
            // Should be the class Foo, not the string "Foo".
            assert_eq!(
                ann.getattr("__name__")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "Foo"
            );
        });
    }

    // -------------------------------------------------------------------
    // analyse_parameter
    // -------------------------------------------------------------------

    #[test]
    fn analyse_parameter_plain_typed() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            let inspect = py.import("inspect").unwrap();
            let int_type = builtins.getattr("int").unwrap();
            let empty = inspect.getattr("_empty").unwrap();

            let result = analyse_parameter(py, &int_type, &empty).unwrap();
            assert!(result.depends.is_none());
            assert!(result.descriptor.is_none());
            assert!(result.required);
            // Annotation should be `int`.
            assert_eq!(
                result
                    .annotation
                    .bind(py)
                    .getattr("__name__")
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "int"
            );
        });
    }

    #[test]
    fn analyse_parameter_with_default_value() {
        Python::initialize();
        Python::attach(|py| {
            let builtins = py.import("builtins").unwrap();
            let str_type = builtins.getattr("str").unwrap();
            let default = PyString::new(py, "hello").into_any();

            let result = analyse_parameter(py, &str_type, &default).unwrap();
            assert!(!result.required);
            assert!(result.default.is_some());
            assert_eq!(
                result.default.unwrap().extract::<String>(py).unwrap(),
                "hello"
            );
        });
    }

    // -------------------------------------------------------------------
    // get_dependant (retained from original — ignored)
    // -------------------------------------------------------------------

    #[test]
    #[ignore = "requires the Python params facade wiring"]
    fn get_dependant_builds_dependency_graph() {
        Python::initialize();
        Python::attach(|py| {
            let params_module = PyModule::new(py, "params").unwrap();
            crate::params::register(&params_module).unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item("Depends", params_module.getattr("Depends").unwrap())
                .unwrap();
            let module = module_from_code(
                py,
                "dependant_test",
                "def dep(page: int):\n    return page\n\ndef endpoint(item_id: int, search: str = 'ok', dep_value=Depends(dep)):\n    return dep_value\n",
            )
            .unwrap();
            for (key, value) in module.dict().iter() {
                globals.set_item(key, value).unwrap();
            }
            let endpoint = globals.get_item("endpoint").unwrap().unwrap().unbind();
            let dependant = get_dependant(
                py,
                "/items/{item_id}".to_owned(),
                endpoint,
                None,
                None,
                true,
            )
            .unwrap();

            assert_eq!(dependant.path_params.len(), 1);
            assert_eq!(dependant.query_params.len(), 1);
            assert_eq!(dependant.dependencies.len(), 1);
            assert_eq!(dependant.name, None);
        });
    }

    #[test]
    #[ignore = "requires the Python params facade wiring"]
    fn solve_dependencies_resolves_request_values() {
        Python::initialize();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
                let params_module = PyModule::new(py, "params").unwrap();
                crate::params::register(&params_module)?;
                let request_module = PyModule::new(py, "request_module").unwrap();
                crate::asgi::request::register(&request_module)?;

                let globals = PyDict::new(py);
                globals.set_item("Depends", params_module.getattr("Depends")?)?;
                let code = module_from_code(
                    py,
                    "solve_dependencies_test",
                    "def dep(page: int):\n    return page + 1\n\ndef endpoint(item_id: int, dep_value=Depends(dep)):\n    return dep_value\n\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\n",
                )?;
                for (key, value) in code.dict().iter() {
                    globals.set_item(key, value)?;
                }

                let endpoint = globals
                    .get_item("endpoint")?
                    .ok_or_else(|| PyValueError::new_err("missing endpoint"))?
                    .unbind();
                let dependant = get_dependant(
                    py,
                    "/items/{item_id}".to_owned(),
                    endpoint,
                    None,
                    None,
                    true,
                )?;
                let dependant = Py::new(py, dependant)?;

                let scope = PyDict::new(py);
                scope.set_item("type", "http")?;
                scope.set_item("path", "/items/7")?;
                scope.set_item("query_string", b"page=2".as_slice())?;
                scope.set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())?;
                let path_params = PyDict::new(py);
                path_params.set_item("item_id", "7")?;
                scope.set_item("path_params", path_params)?;

                let request = request_module.getattr("Request")?.call1((
                    scope,
                    globals
                        .get_item("receive")?
                        .ok_or_else(|| PyValueError::new_err("missing receive"))?,
                    py.None(),
                ))?;

                Ok(solve_dependencies(py, request.unbind(), dependant, None, None)?.unbind())
            })
            .unwrap();

            let future = Python::attach(|py| {
                pyo3_async_runtimes::tokio::into_future(awaitable.bind(py).clone())
            })
            .unwrap();
            let resolved = future.await.unwrap();

            Python::attach(|py| {
                let values = resolved.bind(py).cast::<PyDict>().unwrap();
                let item_id = values.get_item("item_id").unwrap().unwrap().extract::<i32>().unwrap();
                let dep_value = values.get_item("dep_value").unwrap().unwrap().extract::<i32>().unwrap();
                assert_eq!(item_id, 7);
                assert_eq!(dep_value, 3);
            });
        });
    }
}
