#![allow(clippy::unsafe_derive_deserialize)]
#![allow(clippy::struct_field_names)]

use indexmap::IndexMap;
use pyo3::IntoPyObject;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyNone};
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn json_value_to_python(py: Python<'_>, value: &Value) -> PyResult<Py<PyAny>> {
    match value {
        Value::Null => Ok(PyNone::get(py).to_owned().into_any().unbind()),
        Value::Bool(value) => Ok(value.into_pyobject(py)?.to_owned().into_any().unbind()),
        Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                Ok(value.into_pyobject(py)?.into_any().unbind())
            } else if let Some(value) = value.as_u64() {
                Ok(value.into_pyobject(py)?.into_any().unbind())
            } else if let Some(value) = value.as_f64() {
                Ok(value.into_pyobject(py)?.into_any().unbind())
            } else {
                Err(PyValueError::new_err("unsupported JSON number"))
            }
        }
        Value::String(value) => Ok(value.into_pyobject(py)?.into_any().unbind()),
        Value::Array(items) => {
            let list = PyList::empty(py);
            for item in items {
                list.append(json_value_to_python(py, item)?.bind(py))?;
            }
            Ok(list.into_any().unbind())
        }
        Value::Object(entries) => {
            let dict = PyDict::new(py);
            for (key, item) in entries {
                dict.set_item(key, json_value_to_python(py, item)?.bind(py))?;
            }
            Ok(dict.into_any().unbind())
        }
    }
}

fn serde_to_python<T: Serialize>(py: Python<'_>, value: &T) -> PyResult<Py<PyAny>> {
    let json = serde_json::to_value(value).map_err(|err| PyValueError::new_err(err.to_string()))?;
    json_value_to_python(py, &json)
}

macro_rules! impl_py_dict_methods {
    ($($name:ty),+ $(,)?) => {
        $(
            #[pymethods]
            impl $name {
                #[new]
                fn py_new() -> Self {
                    Self::default()
                }

                fn to_dict(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
                    serde_to_python(py, self)
                }

                fn to_json(&self) -> PyResult<String> {
                    serde_json::to_string(self).map_err(|err| PyValueError::new_err(err.to_string()))
                }
            }
        )+
    };
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct License {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terms_of_service: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<License>,
    pub version: String,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ServerVariable {
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<Vec<String>>,
    pub default: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variables: Option<IndexMap<String, ServerVariable>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Reference {
    #[serde(rename = "$ref")]
    pub reference: String,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Discriminator {
    pub property_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping: Option<IndexMap<String, String>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct XML {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribute: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapped: Option<bool>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDocumentation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub url: String,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    #[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
    pub schema_uri: Option<String>,
    #[serde(rename = "$vocabulary", skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<String>,
    #[serde(rename = "$id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "$anchor", skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(rename = "$dynamicAnchor", skip_serializing_if = "Option::is_none")]
    pub dynamic_anchor: Option<String>,
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(rename = "$dynamicRef", skip_serializing_if = "Option::is_none")]
    pub dynamic_ref: Option<String>,
    #[serde(rename = "$defs", skip_serializing_if = "Option::is_none")]
    pub defs: Option<IndexMap<String, Value>>,
    #[serde(rename = "$comment", skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all_of: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_of: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_of: Option<Vec<Value>>,
    #[serde(rename = "not", skip_serializing_if = "Option::is_none")]
    pub not_schema: Option<Value>,
    #[serde(rename = "if", skip_serializing_if = "Option::is_none")]
    pub if_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub then: Option<Value>,
    #[serde(rename = "else", skip_serializing_if = "Option::is_none")]
    pub else_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependent_schemas: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix_items: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contains: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern_properties: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_properties: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property_names: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unevaluated_items: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unevaluated_properties: Option<Value>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_: Option<Value>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub enum_values: Option<Vec<Value>>,
    #[serde(rename = "const", skip_serializing_if = "Option::is_none")]
    pub const_value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multiple_of: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusive_maximum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusive_minimum: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_items: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_items: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_items: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_contains: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_contains: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_properties: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_properties: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependent_required: Option<IndexMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_encoding: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discriminator: Option<Discriminator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xml: Option<XML>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Example {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_value: Option<String>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Encoding {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Header>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaType {
    #[serde(rename = "schema", skip_serializing_if = "Option::is_none")]
    pub schema_: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<IndexMap<String, Example>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<IndexMap<String, Encoding>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "in")]
    pub in_: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_empty_value: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
    #[serde(rename = "schema", skip_serializing_if = "Option::is_none")]
    pub schema_: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<IndexMap<String, Example>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<IndexMap<String, MediaType>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_empty_value: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_reserved: Option<bool>,
    #[serde(rename = "schema", skip_serializing_if = "Option::is_none")]
    pub schema_: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<IndexMap<String, Example>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<IndexMap<String, MediaType>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct RequestBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<IndexMap<String, MediaType>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_body: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Header>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<IndexMap<String, MediaType>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<IndexMap<String, Link>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Callback {
    #[serde(flatten, default, skip_serializing_if = "IndexMap::is_empty")]
    pub paths: IndexMap<String, PathItem>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_body: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responses: Option<IndexMap<String, Response>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callbacks: Option<IndexMap<String, Callback>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deprecated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Vec<IndexMap<String, Vec<String>>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<Server>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct PathItem {
    #[serde(rename = "$ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub get: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<Server>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Vec<Value>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct OAuthFlow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scopes: Option<IndexMap<String, String>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct OAuthFlows {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implicit: Option<OAuthFlow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<OAuthFlow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_credentials: Option<OAuthFlow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization_code: Option<OAuthFlow>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SecurityScheme {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub in_: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bearer_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flows: Option<OAuthFlows>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_id_connect_url: Option<String>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Components {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schemas: Option<IndexMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub responses: Option<IndexMap<String, Response>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<IndexMap<String, Parameter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<IndexMap<String, Example>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_bodies: Option<IndexMap<String, RequestBody>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Header>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security_schemes: Option<IndexMap<String, SecurityScheme>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub links: Option<IndexMap<String, Link>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callbacks: Option<IndexMap<String, Callback>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_items: Option<IndexMap<String, PathItem>>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
}

#[pyclass(skip_from_py_object)]
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct OpenAPI {
    pub openapi: String,
    pub info: Info,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json_schema_dialect: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_docs: Option<ExternalDocumentation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<Server>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paths: Option<IndexMap<String, PathItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webhooks: Option<IndexMap<String, PathItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub components: Option<Components>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Vec<IndexMap<String, Vec<String>>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<Tag>>,
}

impl_py_dict_methods!(
    Contact,
    License,
    Info,
    ServerVariable,
    Server,
    Reference,
    Discriminator,
    XML,
    ExternalDocumentation,
    Schema,
    Example,
    Encoding,
    MediaType,
    Parameter,
    Header,
    RequestBody,
    Link,
    Response,
    Callback,
    Operation,
    PathItem,
    OAuthFlow,
    OAuthFlows,
    SecurityScheme,
    Components,
    Tag,
    OpenAPI,
);

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Contact>()?;
    m.add_class::<License>()?;
    m.add_class::<Info>()?;
    m.add_class::<ServerVariable>()?;
    m.add_class::<Server>()?;
    m.add_class::<Reference>()?;
    m.add_class::<Discriminator>()?;
    m.add_class::<XML>()?;
    m.add_class::<ExternalDocumentation>()?;
    m.add_class::<Schema>()?;
    m.add_class::<Example>()?;
    m.add_class::<Encoding>()?;
    m.add_class::<MediaType>()?;
    m.add_class::<Parameter>()?;
    m.add_class::<Header>()?;
    m.add_class::<RequestBody>()?;
    m.add_class::<Link>()?;
    m.add_class::<Response>()?;
    m.add_class::<Callback>()?;
    m.add_class::<Operation>()?;
    m.add_class::<PathItem>()?;
    m.add_class::<OAuthFlow>()?;
    m.add_class::<OAuthFlows>()?;
    m.add_class::<SecurityScheme>()?;
    m.add_class::<Components>()?;
    m.add_class::<Tag>()?;
    m.add_class::<OpenAPI>()?;
    Ok(())
}

#[cfg(test)]
mod pure_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn info_serialization_uses_openapi_field_names() {
        let info = Info {
            title: "Example API".to_owned(),
            summary: Some("Short summary".to_owned()),
            version: "1.0.0".to_owned(),
            ..Info::default()
        };

        assert_eq!(
            serde_json::to_value(&info).unwrap(),
            json!({
                "title": "Example API",
                "summary": "Short summary",
                "version": "1.0.0"
            })
        );
    }

    #[test]
    fn openapi_serialization_keeps_nested_info() {
        let spec = OpenAPI {
            openapi: "3.1.0".to_owned(),
            info: Info {
                title: "Example API".to_owned(),
                version: "1.0.0".to_owned(),
                ..Info::default()
            },
            ..OpenAPI::default()
        };

        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            json!({
                "openapi": "3.1.0",
                "info": {
                    "title": "Example API",
                    "version": "1.0.0"
                }
            })
        );
    }
    #[test]
    fn contact_default_serializes_empty() {
        let c = Contact::default();
        assert_eq!(serde_json::to_value(&c).unwrap(), json!({}));
    }

    #[test]
    fn contact_with_fields_omits_none() {
        let c = Contact {
            name: Some("Alice".to_owned()),
            email: Some("alice@example.com".to_owned()),
            ..Contact::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["name"], "Alice");
        assert_eq!(v["email"], "alice@example.com");
        assert!(v.get("url").is_none());
    }

    #[test]
    fn license_serialization() {
        let l = License {
            name: "MIT".to_owned(),
            url: Some("https://opensource.org/licenses/MIT".to_owned()),
            ..License::default()
        };
        assert_eq!(
            serde_json::to_value(&l).unwrap(),
            json!({ "name": "MIT", "url": "https://opensource.org/licenses/MIT" })
        );
    }

    #[test]
    fn server_variable_renames_enum_field() {
        let sv = ServerVariable {
            enum_values: Some(vec!["v1".to_owned(), "v2".to_owned()]),
            default: "v1".to_owned(),
            ..ServerVariable::default()
        };
        let v = serde_json::to_value(&sv).unwrap();
        // Field is renamed from enum_values to "enum"
        assert_eq!(v["enum"], json!(["v1", "v2"]));
        assert_eq!(v["default"], "v1");
        assert!(v.get("enum_values").is_none());
    }

    #[test]
    fn server_with_variables_preserves_indexmap_order() {
        let mut vars = IndexMap::new();
        vars.insert(
            "beta".to_owned(),
            ServerVariable {
                default: "b".to_owned(),
                ..ServerVariable::default()
            },
        );
        vars.insert(
            "alpha".to_owned(),
            ServerVariable {
                default: "a".to_owned(),
                ..ServerVariable::default()
            },
        );
        let s = Server {
            url: "https://api.example.com".to_owned(),
            variables: Some(vars),
            ..Server::default()
        };
        // Serialize to string to preserve IndexMap order (serde_json::Value uses BTreeMap)
        let json_str = serde_json::to_string(&s).unwrap();
        let beta_pos = json_str.find("\"beta\"").expect("beta key present");
        let alpha_pos = json_str.find("\"alpha\"").expect("alpha key present");
        assert!(
            beta_pos < alpha_pos,
            "IndexMap must preserve insertion order: beta before alpha"
        );
    }

    #[test]
    fn reference_uses_dollar_ref_key() {
        let r = Reference {
            reference: "#/components/schemas/Foo".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({ "$ref": "#/components/schemas/Foo" })
        );
    }

    #[test]
    fn schema_ref_and_type_renames() {
        let s = Schema {
            reference: Some("#/components/schemas/Bar".to_owned()),
            type_: Some(json!("string")),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["$ref"], "#/components/schemas/Bar");
        assert_eq!(v["type"], "string");
        assert!(v.get("reference").is_none());
        assert!(v.get("type_").is_none());
    }

    #[test]
    fn schema_enum_and_const_renames() {
        let s = Schema {
            enum_values: Some(vec![json!("a"), json!("b")]),
            const_value: Some(json!("a")),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["enum"], json!(["a", "b"]));
        assert_eq!(v["const"], "a");
    }

    #[test]
    fn schema_skip_serializing_none_fields() {
        let s = Schema::default();
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(
            v,
            json!({}),
            "Default schema should serialize as empty object"
        );
    }

    #[test]
    fn parameter_in_field_rename() {
        let p = Parameter {
            name: "q".to_owned(),
            in_: "query".to_owned(),
            required: Some(true),
            ..Parameter::default()
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(v["in"], "query");
        assert_eq!(v["name"], "q");
        assert_eq!(v["required"], true);
        assert!(v.get("in_").is_none());
    }

    #[test]
    fn operation_with_tags_and_responses() {
        let mut responses = IndexMap::new();
        responses.insert(
            "200".to_owned(),
            Response {
                description: "Successful Response".to_owned(),
                ..Response::default()
            },
        );
        let op = Operation {
            tags: Some(vec!["items".to_owned()]),
            operation_id: Some("get_items".to_owned()),
            responses: Some(responses),
            ..Operation::default()
        };
        let v = serde_json::to_value(&op).unwrap();
        assert_eq!(v["tags"], json!(["items"]));
        assert_eq!(v["operationId"], "get_items");
        assert_eq!(v["responses"]["200"]["description"], "Successful Response");
    }

    #[test]
    fn path_item_with_get_operation() {
        let op = Operation {
            summary: Some("List things".to_owned()),
            ..Operation::default()
        };
        let pi = PathItem {
            get: Some(op),
            ..PathItem::default()
        };
        let v = serde_json::to_value(&pi).unwrap();
        assert_eq!(v["get"]["summary"], "List things");
        assert!(v.get("post").is_none());
        assert!(v.get("put").is_none());
    }

    #[test]
    fn security_scheme_type_rename() {
        let ss = SecurityScheme {
            type_: "http".to_owned(),
            scheme: Some("bearer".to_owned()),
            bearer_format: Some("JWT".to_owned()),
            ..SecurityScheme::default()
        };
        let v = serde_json::to_value(&ss).unwrap();
        assert_eq!(v["type"], "http");
        assert_eq!(v["scheme"], "bearer");
        assert_eq!(v["bearerFormat"], "JWT");
        assert!(v.get("type_").is_none());
    }

    #[test]
    fn components_with_schemas_map() {
        let mut schemas = IndexMap::new();
        schemas.insert(
            "Item".to_owned(),
            json!({ "type": "object", "properties": {} }),
        );
        let c = Components {
            schemas: Some(schemas),
            ..Components::default()
        };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["schemas"]["Item"]["type"], "object");
        assert!(v.get("responses").is_none());
    }

    #[test]
    fn tag_with_description() {
        let t = Tag {
            name: "users".to_owned(),
            description: Some("User operations".to_owned()),
            ..Tag::default()
        };
        assert_eq!(
            serde_json::to_value(&t).unwrap(),
            json!({ "name": "users", "description": "User operations" })
        );
    }

    #[test]
    fn discriminator_with_mapping() {
        let mut mapping = IndexMap::new();
        mapping.insert("dog".to_owned(), "#/components/schemas/Dog".to_owned());
        mapping.insert("cat".to_owned(), "#/components/schemas/Cat".to_owned());
        let d = Discriminator {
            property_name: "pet_type".to_owned(),
            mapping: Some(mapping),
        };
        let v = serde_json::to_value(&d).unwrap();
        assert_eq!(v["propertyName"], "pet_type");
        assert_eq!(v["mapping"]["dog"], "#/components/schemas/Dog");
    }

    #[test]
    fn callback_flattened_paths() {
        let mut paths = IndexMap::new();
        paths.insert(
            "{$request.body#/callbackUrl}".to_owned(),
            PathItem::default(),
        );
        let cb = Callback { paths };
        let v = serde_json::to_value(&cb).unwrap();
        assert!(v["{$request.body#/callbackUrl}"].is_object());
    }

    #[test]
    fn xml_serialization() {
        let x = XML {
            name: Some("item".to_owned()),
            attribute: Some(true),
            ..XML::default()
        };
        assert_eq!(
            serde_json::to_value(&x).unwrap(),
            json!({ "name": "item", "attribute": true })
        );
    }

    #[test]
    fn openapi_with_servers_list() {
        let spec = OpenAPI {
            openapi: "3.1.0".to_owned(),
            info: Info {
                title: "API".to_owned(),
                version: "1.0".to_owned(),
                ..Info::default()
            },
            servers: Some(vec![
                Server {
                    url: "/".to_owned(),
                    description: Some("Default".to_owned()),
                    ..Server::default()
                },
                Server {
                    url: "https://prod.example.com".to_owned(),
                    ..Server::default()
                },
            ]),
            ..OpenAPI::default()
        };
        let v = serde_json::to_value(&spec).unwrap();
        assert_eq!(v["servers"][0]["url"], "/");
        assert_eq!(v["servers"][0]["description"], "Default");
        assert_eq!(v["servers"][1]["url"], "https://prod.example.com");
        assert!(v["servers"][1].get("description").is_none());
    }

    #[test]
    fn indexmap_preserves_path_order() {
        let mut paths = IndexMap::new();
        paths.insert("/zebra".to_owned(), PathItem::default());
        paths.insert("/alpha".to_owned(), PathItem::default());
        paths.insert("/middle".to_owned(), PathItem::default());
        let spec = OpenAPI {
            openapi: "3.1.0".to_owned(),
            info: Info {
                title: "T".to_owned(),
                version: "1".to_owned(),
                ..Info::default()
            },
            paths: Some(paths),
            ..OpenAPI::default()
        };
        // Serialize to string to preserve IndexMap order
        let json_str = serde_json::to_string(&spec).unwrap();
        let zebra_pos = json_str.find("\"/zebra\"").expect("zebra key present");
        let alpha_pos = json_str.find("\"/alpha\"").expect("alpha key present");
        let middle_pos = json_str.find("\"/middle\"").expect("middle key present");
        assert!(zebra_pos < alpha_pos, "zebra before alpha");
        assert!(alpha_pos < middle_pos, "alpha before middle");
    }

    #[test]
    fn openapi_round_trip_serialize_deserialize() {
        let mut schemas = IndexMap::new();
        schemas.insert("Item".to_owned(), json!({ "type": "object" }));
        let spec = OpenAPI {
            openapi: "3.1.0".to_owned(),
            info: Info {
                title: "Round Trip API".to_owned(),
                version: "2.0.0".to_owned(),
                description: Some("A test".to_owned()),
                ..Info::default()
            },
            components: Some(Components {
                schemas: Some(schemas),
                ..Components::default()
            }),
            ..OpenAPI::default()
        };
        let json_str = serde_json::to_string(&spec).unwrap();
        let roundtripped: OpenAPI = serde_json::from_str(&json_str).unwrap();
        assert_eq!(
            serde_json::to_value(&spec).unwrap(),
            serde_json::to_value(&roundtripped).unwrap()
        );
    }

    #[test]
    fn oauth_flow_serialization() {
        let mut scopes = IndexMap::new();
        scopes.insert("read".to_owned(), "Read access".to_owned());
        let flow = OAuthFlow {
            authorization_url: Some("https://example.com/auth".to_owned()),
            scopes: Some(scopes),
            ..OAuthFlow::default()
        };
        let v = serde_json::to_value(&flow).unwrap();
        assert_eq!(v["authorizationUrl"], "https://example.com/auth");
        assert_eq!(v["scopes"]["read"], "Read access");
    }

    #[test]
    fn schema_all_of_serialization() {
        let s = Schema {
            all_of: Some(vec![json!({"type": "string"}), json!({"minLength": 1})]),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["allOf"][0]["type"], "string");
        assert_eq!(v["allOf"][1]["minLength"], 1);
    }

    #[test]
    fn schema_any_of_serialization() {
        let s = Schema {
            any_of: Some(vec![json!({"type": "string"}), json!({"type": "integer"})]),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["anyOf"][0]["type"], "string");
        assert_eq!(v["anyOf"][1]["type"], "integer");
    }

    #[test]
    fn schema_one_of_serialization() {
        let s = Schema {
            one_of: Some(vec![json!({"type": "string"})]),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert!(v["oneOf"].is_array());
        assert_eq!(v["oneOf"][0]["type"], "string");
    }

    #[test]
    fn schema_items_serialization() {
        let s = Schema {
            type_: Some(json!("array")),
            items: Some(json!({"type": "integer"})),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["type"], "array");
        assert_eq!(v["items"]["type"], "integer");
    }

    #[test]
    fn media_type_with_schema() {
        let mt = MediaType {
            schema_: Some(json!({"type": "object"})),
            ..MediaType::default()
        };
        let v = serde_json::to_value(&mt).unwrap();
        assert_eq!(v["schema"]["type"], "object");
    }

    #[test]
    fn request_body_serialization() {
        let mut content = IndexMap::new();
        content.insert(
            "application/json".to_owned(),
            MediaType {
                schema_: Some(json!({"type": "object"})),
                ..MediaType::default()
            },
        );
        let rb = RequestBody {
            required: Some(true),
            content: Some(content),
            ..RequestBody::default()
        };
        let v = serde_json::to_value(&rb).unwrap();
        assert_eq!(v["required"], true);
        assert_eq!(v["content"]["application/json"]["schema"]["type"], "object");
    }

    #[test]
    fn encoding_content_type_rename() {
        let e = Encoding {
            content_type: Some("application/xml".to_owned()),
            ..Encoding::default()
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["contentType"], "application/xml");
        assert!(v.get("content_type").is_none());
    }

    #[test]
    fn link_operation_id_rename() {
        let l = Link {
            operation_id: Some("getUser".to_owned()),
            description: Some("Get user by ID".to_owned()),
            ..Link::default()
        };
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["operationId"], "getUser");
        assert_eq!(v["description"], "Get user by ID");
        assert!(v.get("operation_id").is_none());
    }

    #[test]
    fn schema_not_and_if_renames() {
        let s = Schema {
            not_schema: Some(json!({"type": "string"})),
            if_schema: Some(json!({"type": "integer"})),
            ..Schema::default()
        };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["not"]["type"], "string");
        assert_eq!(v["if"]["type"], "integer");
        assert!(v.get("not_schema").is_none());
        assert!(v.get("if_schema").is_none());
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    #[test]
    fn openapi_to_dict_preserves_nested_fields() {
        Python::initialize();
        Python::attach(|py| {
            let spec = OpenAPI {
                openapi: "3.1.0".to_owned(),
                info: Info {
                    title: "Example API".to_owned(),
                    version: "1.0.0".to_owned(),
                    ..Info::default()
                },
                ..OpenAPI::default()
            };

            let dict = spec.to_dict(py).expect("to_dict should succeed");
            let dict = dict.bind(py).cast::<PyDict>().expect("top-level dict");
            let info_binding = dict
                .get_item("info")
                .expect("lookup should succeed")
                .expect("info field");
            let info = info_binding.cast::<PyDict>().expect("info dict");

            assert_eq!(
                dict.get_item("openapi")
                    .expect("lookup should succeed")
                    .expect("openapi field")
                    .extract::<String>()
                    .expect("openapi string"),
                "3.1.0"
            );
            assert_eq!(
                info.get_item("title")
                    .expect("lookup should succeed")
                    .expect("title field")
                    .extract::<String>()
                    .expect("title string"),
                "Example API"
            );
        });
    }
}
