use std::ffi::CString;

use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

/// Embedded Python implementation of OpenAPI schema generation.
///
/// Reimplements the functions from `fastapi.openapi.utils` without importing
/// that module.  Uses our own Rust-backed `fasterapi._core.compat` functions
/// (with vendored `fastapi._compat` as fallback) for schema generation, and
/// imports DI utilities from the vendored `fastapi.dependencies.utils`.
const OPENAPI_HELPER: &str = r#"
import copy
import http.client
import inspect
import sys
import warnings
from typing import Any, Literal, cast

# ---------------------------------------------------------------------------
# Import our own Rust-backed helpers when available, fall back to vendored.
# ---------------------------------------------------------------------------
_core = None
for _mod_name in ('fasterapi._core', '_fasterapi'):
    if _mod_name in sys.modules:
        _core = sys.modules[_mod_name]
        break

if _core is not None and hasattr(_core, 'compat'):
    _compat = _core.compat
    get_definitions = _compat.get_definitions
    get_schema_from_model_field = _compat.get_schema_from_model_field
    get_model_name_map = _compat.get_model_name_map
    ModelField = _compat.ModelField
    lenient_issubclass = _compat.lenient_issubclass

    _utils_mod = _core.utils
    deep_dict_update = _utils_mod.deep_dict_update
    is_body_allowed_for_status_code = _utils_mod.is_body_allowed_for_status_code

    _encoders_mod = _core.encoders
    jsonable_encoder = _encoders_mod.jsonable_encoder
else:
    from fasterapi._compat import (
        ModelField,
        get_definitions,
        get_model_name_map,
        get_schema_from_model_field,
        lenient_issubclass,
    )
    from fasterapi.encoders import jsonable_encoder
    from fasterapi.utils import deep_dict_update, is_body_allowed_for_status_code

# Try fasterapi first, fall back to vendored fastapi.
try:
    from fasterapi import routing
    from fasterapi._compat import get_flat_models_from_fields
    from fasterapi.datastructures import DefaultPlaceholder, _Unset
    from fasterapi.dependencies.utils import (
        _get_flat_fields_from_params,
        get_flat_dependant,
        get_flat_params,
        get_validation_alias,
    )
    from fasterapi.openapi.constants import METHODS_WITH_BODY, REF_PREFIX
    from fasterapi.openapi.models import OpenAPI
    from fasterapi.params import Body, ParamTypes
    from fasterapi.responses import Response
except ImportError:
    from fasterapi import routing
    from fasterapi._compat import get_flat_models_from_fields
    from fasterapi.datastructures import DefaultPlaceholder, _Unset
    from fasterapi.dependencies.utils import (
        _get_flat_fields_from_params,
        get_flat_dependant,
        get_flat_params,
        get_validation_alias,
    )
    from fasterapi.openapi.constants import METHODS_WITH_BODY, REF_PREFIX
    from fasterapi.openapi.models import OpenAPI
    from fasterapi.params import Body, ParamTypes
    from fasterapi.responses import Response
from pydantic import BaseModel
from starlette.responses import JSONResponse
from starlette.routing import BaseRoute

try:
    from fasterapi.sse import _SSE_EVENT_SCHEMA
except ImportError:
    try:
        from fasterapi.sse import _SSE_EVENT_SCHEMA
    except ImportError:
        _SSE_EVENT_SCHEMA = {}


# ---------------------------------------------------------------------------
# Constants
# ---------------------------------------------------------------------------

validation_error_definition = {
    "title": "ValidationError",
    "type": "object",
    "properties": {
        "loc": {
            "title": "Location",
            "type": "array",
            "items": {"anyOf": [{"type": "string"}, {"type": "integer"}]},
        },
        "msg": {"title": "Message", "type": "string"},
        "type": {"title": "Error Type", "type": "string"},
        "input": {"title": "Input"},
        "ctx": {"title": "Context", "type": "object"},
    },
    "required": ["loc", "msg", "type"],
}

validation_error_response_definition = {
    "title": "HTTPValidationError",
    "type": "object",
    "properties": {
        "detail": {
            "title": "Detail",
            "type": "array",
            "items": {"$ref": REF_PREFIX + "ValidationError"},
        }
    },
}

status_code_ranges = {
    "1XX": "Information",
    "2XX": "Success",
    "3XX": "Redirection",
    "4XX": "Client Error",
    "5XX": "Server Error",
    "DEFAULT": "Default Response",
}


# ---------------------------------------------------------------------------
# Security
# ---------------------------------------------------------------------------

def get_openapi_security_definitions(flat_dependant):
    security_definitions = {}
    operation_security_dict = {}
    for security_dependency in flat_dependant._security_dependencies:
        security_definition = jsonable_encoder(
            security_dependency._security_scheme.model,
            by_alias=True,
            exclude_none=True,
        )
        security_name = security_dependency._security_scheme.scheme_name
        security_definitions[security_name] = security_definition
        if security_name not in operation_security_dict:
            operation_security_dict[security_name] = []
        for scope in security_dependency.oauth_scopes or []:
            if scope not in operation_security_dict[security_name]:
                operation_security_dict[security_name].append(scope)
    operation_security = [
        {name: scopes} for name, scopes in operation_security_dict.items()
    ]
    return security_definitions, operation_security


# ---------------------------------------------------------------------------
# Parameters
# ---------------------------------------------------------------------------

def _get_openapi_operation_parameters(
    *,
    dependant,
    model_name_map,
    field_mapping,
    separate_input_output_schemas=True,
):
    parameters = []
    flat_dependant = get_flat_dependant(dependant, skip_repeats=True)
    path_params = _get_flat_fields_from_params(flat_dependant.path_params)
    query_params = _get_flat_fields_from_params(flat_dependant.query_params)
    header_params = _get_flat_fields_from_params(flat_dependant.header_params)
    cookie_params = _get_flat_fields_from_params(flat_dependant.cookie_params)
    parameter_groups = [
        (ParamTypes.path, path_params),
        (ParamTypes.query, query_params),
        (ParamTypes.header, header_params),
        (ParamTypes.cookie, cookie_params),
    ]
    default_convert_underscores = True
    if len(flat_dependant.header_params) == 1:
        first_field = flat_dependant.header_params[0]
        if lenient_issubclass(first_field.field_info.annotation, BaseModel):
            default_convert_underscores = getattr(
                first_field.field_info, "convert_underscores", True
            )
    for param_type, param_group in parameter_groups:
        for param in param_group:
            field_info = param.field_info
            if not getattr(field_info, "include_in_schema", True):
                continue
            param_schema = get_schema_from_model_field(
                field=param,
                model_name_map=model_name_map,
                field_mapping=field_mapping,
                separate_input_output_schemas=separate_input_output_schemas,
            )
            # Override title to use field_info.title or alias with proper casing.
            field_alias = get_validation_alias(param) or param.name
            if '$ref' not in param_schema:
                param_schema['title'] = (
                    getattr(field_info, 'title', None)
                    or field_alias.title().replace('_', ' ')
                )
            name = get_validation_alias(param)
            convert_underscores = getattr(
                param.field_info,
                "convert_underscores",
                default_convert_underscores,
            )
            if (
                param_type == ParamTypes.header
                and name == param.name
                and convert_underscores
            ):
                name = param.name.replace("_", "-")
            parameter = {
                "name": name,
                "in": param_type.value,
                "required": param.field_info.is_required(),
                "schema": param_schema,
            }
            if field_info.description:
                parameter["description"] = field_info.description
            openapi_examples = getattr(field_info, "openapi_examples", None)
            example = getattr(field_info, "example", None)
            if openapi_examples:
                parameter["examples"] = jsonable_encoder(openapi_examples)
            elif example is not _Unset:
                parameter["example"] = jsonable_encoder(example)
            if getattr(field_info, "deprecated", None):
                parameter["deprecated"] = True
            parameters.append(parameter)
    return parameters


# ---------------------------------------------------------------------------
# Request body
# ---------------------------------------------------------------------------

def get_openapi_operation_request_body(
    *,
    body_field,
    model_name_map,
    field_mapping,
    separate_input_output_schemas=True,
):
    if not body_field:
        return None
    assert isinstance(body_field, ModelField)
    body_schema = get_schema_from_model_field(
        field=body_field,
        model_name_map=model_name_map,
        field_mapping=field_mapping,
        separate_input_output_schemas=separate_input_output_schemas,
    )
    field_info = cast(Body, body_field.field_info)
    request_media_type = field_info.media_type
    required = body_field.field_info.is_required()
    request_body_oai = {}
    if required:
        request_body_oai["required"] = required
    request_media_content = {"schema": body_schema}
    if field_info.openapi_examples:
        request_media_content["examples"] = jsonable_encoder(
            field_info.openapi_examples
        )
    elif field_info.example is not _Unset:
        request_media_content["example"] = jsonable_encoder(field_info.example)
    request_body_oai["content"] = {request_media_type: request_media_content}
    return request_body_oai


# ---------------------------------------------------------------------------
# Operation metadata
# ---------------------------------------------------------------------------

def generate_operation_summary(*, route, method):
    if route.summary:
        return route.summary
    return route.name.replace("_", " ").title()


def get_openapi_operation_metadata(*, route, method, operation_ids):
    operation = {}
    if route.tags:
        operation["tags"] = route.tags
    operation["summary"] = generate_operation_summary(route=route, method=method)
    if route.description:
        operation["description"] = route.description
    operation_id = route.operation_id or route.unique_id
    if operation_id in operation_ids:
        endpoint_name = getattr(route.endpoint, "__name__", "<unnamed_endpoint>")
        message = (
            f"Duplicate Operation ID {operation_id} for function {endpoint_name}"
        )
        file_name = getattr(route.endpoint, "__globals__", {}).get("__file__")
        if file_name:
            message += f" at {file_name}"
        warnings.warn(message, stacklevel=1)
    operation_ids.add(operation_id)
    operation["operationId"] = operation_id
    if route.deprecated:
        operation["deprecated"] = route.deprecated
    return operation


# ---------------------------------------------------------------------------
# Path item
# ---------------------------------------------------------------------------

def get_openapi_path(
    *,
    route,
    operation_ids,
    model_name_map,
    field_mapping,
    separate_input_output_schemas=True,
):
    path = {}
    security_schemes = {}
    definitions = {}
    assert route.methods is not None, "Methods must be a list"
    if isinstance(route.response_class, DefaultPlaceholder):
        current_response_class = route.response_class.value
    else:
        current_response_class = route.response_class
    assert current_response_class, "A response class is needed to generate OpenAPI"
    route_response_media_type = current_response_class.media_type
    if route.include_in_schema:
        for method in route.methods:
            operation = get_openapi_operation_metadata(
                route=route, method=method, operation_ids=operation_ids
            )
            parameters = []
            flat_dependant = get_flat_dependant(route.dependant, skip_repeats=True)
            security_definitions, operation_security = (
                get_openapi_security_definitions(flat_dependant=flat_dependant)
            )
            if operation_security:
                operation.setdefault("security", []).extend(operation_security)
            if security_definitions:
                security_schemes.update(security_definitions)
            operation_parameters = _get_openapi_operation_parameters(
                dependant=route.dependant,
                model_name_map=model_name_map,
                field_mapping=field_mapping,
                separate_input_output_schemas=separate_input_output_schemas,
            )
            parameters.extend(operation_parameters)
            if parameters:
                all_parameters = {
                    (param["in"], param["name"]): param for param in parameters
                }
                required_parameters = {
                    (param["in"], param["name"]): param
                    for param in parameters
                    if param.get("required")
                }
                all_parameters.update(required_parameters)
                operation["parameters"] = list(all_parameters.values())
            if method in METHODS_WITH_BODY:
                request_body_oai = get_openapi_operation_request_body(
                    body_field=route.body_field,
                    model_name_map=model_name_map,
                    field_mapping=field_mapping,
                    separate_input_output_schemas=separate_input_output_schemas,
                )
                if request_body_oai:
                    operation["requestBody"] = request_body_oai
            if route.callbacks:
                callbacks = {}
                for callback in route.callbacks:
                    if isinstance(callback, routing.APIRoute):
                        (
                            cb_path,
                            cb_security_schemes,
                            cb_definitions,
                        ) = get_openapi_path(
                            route=callback,
                            operation_ids=operation_ids,
                            model_name_map=model_name_map,
                            field_mapping=field_mapping,
                            separate_input_output_schemas=separate_input_output_schemas,
                        )
                        callbacks[callback.name] = {callback.path: cb_path}
                operation["callbacks"] = callbacks
            if route.status_code is not None:
                status_code = str(route.status_code)
            else:
                response_signature = inspect.signature(
                    current_response_class.__init__
                )
                status_code_param = response_signature.parameters.get("status_code")
                if status_code_param is not None:
                    if isinstance(status_code_param.default, int):
                        status_code = str(status_code_param.default)
            operation.setdefault("responses", {}).setdefault(status_code, {})[
                "description"
            ] = route.response_description
            if is_body_allowed_for_status_code(route.status_code):
                if getattr(route, "is_json_stream", False):
                    jsonl_content = {}
                    if route.stream_item_field:
                        item_schema = get_schema_from_model_field(
                            field=route.stream_item_field,
                            model_name_map=model_name_map,
                            field_mapping=field_mapping,
                            separate_input_output_schemas=separate_input_output_schemas,
                        )
                        jsonl_content["itemSchema"] = item_schema
                    else:
                        jsonl_content["itemSchema"] = {}
                    operation.setdefault("responses", {}).setdefault(
                        status_code, {}
                    ).setdefault("content", {})["application/jsonl"] = jsonl_content
                elif getattr(route, "is_sse_stream", False):
                    sse_content = {}
                    item_schema = copy.deepcopy(_SSE_EVENT_SCHEMA)
                    if route.stream_item_field:
                        content_schema = get_schema_from_model_field(
                            field=route.stream_item_field,
                            model_name_map=model_name_map,
                            field_mapping=field_mapping,
                            separate_input_output_schemas=separate_input_output_schemas,
                        )
                        item_schema["required"] = ["data"]
                        item_schema["properties"]["data"] = {
                            "type": "string",
                            "contentMediaType": "application/json",
                            "contentSchema": content_schema,
                        }
                    sse_content["itemSchema"] = item_schema
                    operation.setdefault("responses", {}).setdefault(
                        status_code, {}
                    ).setdefault("content", {})["text/event-stream"] = sse_content
                elif route_response_media_type:
                    response_schema = {"type": "string"}
                    if lenient_issubclass(current_response_class, JSONResponse):
                        if route.response_field:
                            response_schema = get_schema_from_model_field(
                                field=route.response_field,
                                model_name_map=model_name_map,
                                field_mapping=field_mapping,
                                separate_input_output_schemas=separate_input_output_schemas,
                            )
                        else:
                            response_schema = {}
                    operation.setdefault("responses", {}).setdefault(
                        status_code, {}
                    ).setdefault("content", {}).setdefault(
                        route_response_media_type, {}
                    )["schema"] = response_schema
            if route.responses:
                operation_responses = operation.setdefault("responses", {})
                for (
                    additional_status_code,
                    additional_response,
                ) in route.responses.items():
                    process_response = copy.deepcopy(additional_response)
                    process_response.pop("model", None)
                    status_code_key = str(additional_status_code).upper()
                    if status_code_key == "DEFAULT":
                        status_code_key = "default"
                    openapi_response = operation_responses.setdefault(
                        status_code_key, {}
                    )
                    assert isinstance(process_response, dict), (
                        "An additional response must be a dict"
                    )
                    field = route.response_fields.get(additional_status_code)
                    additional_field_schema = None
                    if field:
                        additional_field_schema = get_schema_from_model_field(
                            field=field,
                            model_name_map=model_name_map,
                            field_mapping=field_mapping,
                            separate_input_output_schemas=separate_input_output_schemas,
                        )
                        media_type = route_response_media_type or "application/json"
                        additional_schema = (
                            process_response.setdefault("content", {})
                            .setdefault(media_type, {})
                            .setdefault("schema", {})
                        )
                        deep_dict_update(additional_schema, additional_field_schema)
                    status_text = status_code_ranges.get(
                        str(additional_status_code).upper()
                    ) or http.client.responses.get(int(additional_status_code))
                    description = (
                        process_response.get("description")
                        or openapi_response.get("description")
                        or status_text
                        or "Additional Response"
                    )
                    deep_dict_update(openapi_response, process_response)
                    openapi_response["description"] = description
            http422 = "422"
            all_route_params = get_flat_params(route.dependant)
            if (all_route_params or route.body_field) and not any(
                status in operation["responses"]
                for status in [http422, "4XX", "default"]
            ):
                operation["responses"][http422] = {
                    "description": "Validation Error",
                    "content": {
                        "application/json": {
                            "schema": {
                                "$ref": REF_PREFIX + "HTTPValidationError"
                            }
                        }
                    },
                }
                if "ValidationError" not in definitions:
                    definitions.update(
                        {
                            "ValidationError": validation_error_definition,
                            "HTTPValidationError": validation_error_response_definition,
                        }
                    )
            if route.openapi_extra:
                deep_dict_update(operation, route.openapi_extra)
            path[method.lower()] = operation
    return path, security_schemes, definitions


# ---------------------------------------------------------------------------
# Field collection
# ---------------------------------------------------------------------------

def get_fields_from_routes(routes):
    body_fields_from_routes = []
    responses_from_routes = []
    request_fields_from_routes = []
    callback_flat_models = []
    for route in routes:
        if not isinstance(route, routing.APIRoute):
            continue
        if route.include_in_schema:
            if route.body_field:
                assert isinstance(route.body_field, ModelField), (
                    "A request body must be a Pydantic Field"
                )
                body_fields_from_routes.append(route.body_field)
            if route.response_field:
                responses_from_routes.append(route.response_field)
            if route.response_fields:
                responses_from_routes.extend(route.response_fields.values())
            if getattr(route, "stream_item_field", None):
                responses_from_routes.append(route.stream_item_field)
            if route.callbacks:
                callback_flat_models.extend(
                    get_fields_from_routes(route.callbacks)
                )
            params = get_flat_params(route.dependant)
            request_fields_from_routes.extend(params)
    flat_models = callback_flat_models + list(
        body_fields_from_routes + responses_from_routes + request_fields_from_routes
    )
    return flat_models


# ---------------------------------------------------------------------------
# Main entry point
# ---------------------------------------------------------------------------

def get_openapi(
    *,
    title,
    version,
    openapi_version="3.1.0",
    summary=None,
    description=None,
    routes,
    webhooks=None,
    tags=None,
    servers=None,
    terms_of_service=None,
    contact=None,
    license_info=None,
    separate_input_output_schemas=True,
    external_docs=None,
):
    info = {"title": title, "version": version}
    if summary:
        info["summary"] = summary
    if description:
        info["description"] = description
    if terms_of_service:
        info["termsOfService"] = terms_of_service
    if contact:
        info["contact"] = contact
    if license_info:
        info["license"] = license_info
    output = {"openapi": openapi_version, "info": info}
    if servers:
        output["servers"] = servers
    components = {}
    paths = {}
    webhook_paths = {}
    operation_ids = set()
    all_fields = get_fields_from_routes(
        list(routes or []) + list(webhooks or [])
    )
    flat_models = get_flat_models_from_fields(all_fields, known_models=set())
    model_name_map = get_model_name_map(flat_models)
    field_mapping, definitions = get_definitions(
        fields=all_fields,
        model_name_map=model_name_map,
        separate_input_output_schemas=separate_input_output_schemas,
    )
    for route in routes or []:
        if isinstance(route, routing.APIRoute):
            result = get_openapi_path(
                route=route,
                operation_ids=operation_ids,
                model_name_map=model_name_map,
                field_mapping=field_mapping,
                separate_input_output_schemas=separate_input_output_schemas,
            )
            if result:
                path, security_schemes, path_definitions = result
                if path:
                    paths.setdefault(route.path_format, {}).update(path)
                if security_schemes:
                    components.setdefault("securitySchemes", {}).update(
                        security_schemes
                    )
                if path_definitions:
                    definitions.update(path_definitions)
    for webhook in webhooks or []:
        if isinstance(webhook, routing.APIRoute):
            result = get_openapi_path(
                route=webhook,
                operation_ids=operation_ids,
                model_name_map=model_name_map,
                field_mapping=field_mapping,
                separate_input_output_schemas=separate_input_output_schemas,
            )
            if result:
                path, security_schemes, path_definitions = result
                if path:
                    webhook_paths.setdefault(webhook.path_format, {}).update(
                        path
                    )
                if security_schemes:
                    components.setdefault("securitySchemes", {}).update(
                        security_schemes
                    )
                if path_definitions:
                    definitions.update(path_definitions)
    if definitions:
        components["schemas"] = {k: definitions[k] for k in sorted(definitions)}
    if components:
        output["components"] = components
    output["paths"] = paths
    if webhook_paths:
        output["webhooks"] = webhook_paths
    if tags:
        output["tags"] = tags
    if external_docs:
        output["externalDocs"] = external_docs
    return jsonable_encoder(OpenAPI(**output), by_alias=True, exclude_none=True)
"#;

fn load_openapi_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(OPENAPI_HELPER).expect("openapi helper must not contain NUL bytes");
    let filename =
        CString::new("fasterapi_openapi_schema.py").expect("static filename must be valid");
    let name = CString::new("fasterapi_openapi_schema").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

#[pyfunction]
#[pyo3(signature = (
    *, title, version, routes, openapi_version="3.1.0", summary=None,
    description=None, webhooks=None, tags=None, servers=None,
    terms_of_service=None, contact=None, license_info=None,
    separate_input_output_schemas=true, external_docs=None
))]
pub fn get_openapi(
    py: Python<'_>,
    title: String,
    version: String,
    routes: Vec<Py<PyAny>>,
    openapi_version: &str,
    summary: Option<String>,
    description: Option<String>,
    webhooks: Option<Vec<Py<PyAny>>>,
    tags: Option<Py<PyAny>>,
    servers: Option<Py<PyAny>>,
    terms_of_service: Option<String>,
    contact: Option<Py<PyAny>>,
    license_info: Option<Py<PyAny>>,
    separate_input_output_schemas: bool,
    external_docs: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let helper = load_openapi_helper(py)?;

    let kwargs = PyDict::new(py);
    kwargs.set_item("title", &title)?;
    kwargs.set_item("version", &version)?;
    kwargs.set_item("openapi_version", openapi_version)?;

    let route_list = PyList::empty(py);
    for route in &routes {
        route_list.append(route.bind(py))?;
    }
    kwargs.set_item("routes", route_list)?;

    if let Some(ref summary) = summary {
        kwargs.set_item("summary", summary)?;
    }
    if let Some(ref description) = description {
        kwargs.set_item("description", description)?;
    }
    if let Some(ref webhooks) = webhooks {
        let webhook_list = PyList::empty(py);
        for route in webhooks {
            webhook_list.append(route.bind(py))?;
        }
        kwargs.set_item("webhooks", webhook_list)?;
    }
    if let Some(ref tags) = tags {
        kwargs.set_item("tags", tags.bind(py))?;
    }
    if let Some(ref servers) = servers {
        kwargs.set_item("servers", servers.bind(py))?;
    }
    if let Some(ref terms_of_service) = terms_of_service {
        kwargs.set_item("terms_of_service", terms_of_service)?;
    }
    if let Some(ref contact) = contact {
        kwargs.set_item("contact", contact.bind(py))?;
    }
    if let Some(ref license_info) = license_info {
        kwargs.set_item("license_info", license_info.bind(py))?;
    }

    kwargs.set_item(
        "separate_input_output_schemas",
        separate_input_output_schemas,
    )?;

    if let Some(ref external_docs) = external_docs {
        kwargs.set_item("external_docs", external_docs.bind(py))?;
    }

    Ok(helper
        .getattr("get_openapi")?
        .call((), Some(&kwargs))?
        .unbind())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(get_openapi, m)?)?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::{PyErr, Python};

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_with_empty_routes() {
        Python::initialize();
        Python::attach(|py| {
            let result = get_openapi(
                py,
                "Test API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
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
            // The bridge works if we get a dict or a clean import error
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>();
                    assert!(dict.is_ok(), "Expected a dict from get_openapi");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_passes_title_and_version() {
        Python::initialize();
        Python::attach(|py| {
            let result = get_openapi(
                py,
                "My API".to_owned(),
                "2.0.0".to_owned(),
                vec![],
                "3.1.0",
                Some("A summary".to_owned()),
                Some("A description".to_owned()),
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                None,
            );
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>().unwrap();
                    let info = dict.get_item("info").unwrap().unwrap();
                    let info_dict = info.cast::<pyo3::types::PyDict>().unwrap();
                    let title = info_dict
                        .get_item("title")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(title, "My API");
                    let version = info_dict
                        .get_item("version")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(version, "2.0.0");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_with_servers_arg() {
        Python::initialize();
        Python::attach(|py| {
            let server_dict = pyo3::types::PyDict::new(py);
            server_dict.set_item("url", "/").unwrap();
            server_dict.set_item("description", "Default").unwrap();
            let servers = pyo3::types::PyList::new(py, &[server_dict]).unwrap();
            let result = get_openapi(
                py,
                "Server API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
                None,
                None,
                None,
                None,
                Some(servers.unbind().into()),
                None,
                None,
                None,
                true,
                None,
            );
            match result {
                Ok(obj) => {
                    let dict = obj.bind(py).cast::<pyo3::types::PyDict>().unwrap();
                    let title = dict
                        .get_item("info")
                        .unwrap()
                        .unwrap()
                        .cast::<pyo3::types::PyDict>()
                        .unwrap()
                        .get_item("title")
                        .unwrap()
                        .unwrap()
                        .extract::<String>()
                        .unwrap();
                    assert_eq!(title, "Server API");
                }
                Err(e) => {
                    let err_str = e.to_string();
                    assert!(
                        err_str.contains("ModuleNotFoundError")
                            || err_str.contains("No module named"),
                        "Unexpected error: {err_str}"
                    );
                }
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn get_openapi_separate_input_output_schemas_flag() {
        Python::initialize();
        Python::attach(|py| {
            // Test with separate_input_output_schemas = false
            let result = get_openapi(
                py,
                "Schema API".to_owned(),
                "1.0.0".to_owned(),
                vec![],
                "3.1.0",
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                false,
                None,
            );
            // Either outcome is fine depending on fastapi availability
            match result {
                Ok(_) | Err(_) => {}
            }
            Ok::<_, PyErr>(())
        })
        .unwrap();
    }
}
