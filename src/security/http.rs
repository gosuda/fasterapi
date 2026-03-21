use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use super::{
    header_value, http_exception, http_exception_obj, openapi_model, parse_authorization, py_none,
};

#[pyclass(frozen)]
pub struct HTTPBasicCredentials {
    #[pyo3(get)]
    pub username: String,
    #[pyo3(get)]
    pub password: String,
}

#[pyclass(frozen)]
pub struct HTTPAuthorizationCredentials {
    #[pyo3(get)]
    pub scheme: String,
    #[pyo3(get)]
    pub credentials: String,
}

#[pyclass(subclass)]
pub struct HTTPBase {
    #[pyo3(get)]
    pub model: Py<PyAny>,
    #[pyo3(get)]
    pub scheme_name: String,
    auto_error: bool,
}

impl HTTPBase {
    fn build(
        py: Python<'_>,
        scheme: &str,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
        class_name: &str,
    ) -> PyResult<Self> {
        let model = openapi_model(py, "HTTPBase", |kwargs| {
            kwargs.set_item("scheme", scheme)?;
            if let Some(description) = &description {
                kwargs.set_item("description", description)?;
            }
            Ok(())
        })?;
        Ok(Self {
            model,
            scheme_name: scheme_name.unwrap_or_else(|| class_name.to_owned()),
            auto_error,
        })
    }
}

#[pymethods]
impl HTTPBase {
    #[new]
    #[pyo3(signature = (*, scheme, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        scheme: String,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<Self> {
        Self::build(
            py,
            &scheme,
            scheme_name,
            description,
            auto_error,
            "HTTPBase",
        )
    }

    fn make_not_authenticated_error(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scheme: String = self.model.bind(py).getattr("scheme")?.extract()?;
        http_exception_obj(py, 401, "Not authenticated", &authenticate_value(&scheme))
    }

    fn __call__<'py>(&self, py: Python<'py>, request: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self.auto_error;
        let authenticate = self
            .model
            .bind(py)
            .getattr("scheme")?
            .extract::<String>()
            .map(|scheme| authenticate_value(&scheme))?;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| {
                let authorization = header_value(py, &request, "Authorization")?;
                let (scheme, credentials) = parse_authorization(authorization.as_deref());
                if authorization.is_none() || scheme.is_empty() || credentials.is_empty() {
                    if auto_error {
                        Err(http_exception(py, 401, "Not authenticated", &authenticate)?)
                    } else {
                        Ok(py_none(py))
                    }
                } else {
                    Ok(Py::new(
                        py,
                        HTTPAuthorizationCredentials {
                            scheme,
                            credentials,
                        },
                    )?
                    .into_any())
                }
            })
        })
    }
}

#[pyclass(extends = HTTPBase)]
pub struct HTTPBasic {
    realm: Option<String>,
}

#[pymethods]
impl HTTPBasic {
    #[new]
    #[pyo3(signature = (*, scheme_name=None, realm=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        scheme_name: Option<String>,
        realm: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, HTTPBase)> {
        Ok((
            Self { realm },
            HTTPBase::build(
                py,
                "basic",
                scheme_name,
                description,
                auto_error,
                "HTTPBasic",
            )?,
        ))
    }

    fn make_not_authenticated_error(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        http_exception_obj(
            py,
            401,
            "Not authenticated",
            &basic_authenticate(self.realm.as_deref()),
        )
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self_.as_super().auto_error;
        let realm = self_.realm.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| {
                let authorization = header_value(py, &request, "Authorization")?;
                let (scheme, encoded) = parse_authorization(authorization.as_deref());
                if authorization.is_none() || !scheme.eq_ignore_ascii_case("basic") {
                    return missing_basic(py, auto_error, realm.as_deref());
                }
                let base64 = py.import("base64")?;
                let decoded = match base64.call_method1("b64decode", (&encoded,)) {
                    Ok(decoded) => decoded.extract::<Vec<u8>>(),
                    Err(_) => {
                        return Err(http_exception(
                            py,
                            401,
                            "Not authenticated",
                            &basic_authenticate(realm.as_deref()),
                        )?);
                    }
                };
                let Ok(decoded) =
                    decoded.map_err(|_| PyValueError::new_err("invalid basic auth payload"))
                else {
                    return Err(http_exception(
                        py,
                        401,
                        "Not authenticated",
                        &basic_authenticate(realm.as_deref()),
                    )?);
                };
                let Ok(decoded) = std::str::from_utf8(&decoded) else {
                    return Err(http_exception(
                        py,
                        401,
                        "Not authenticated",
                        &basic_authenticate(realm.as_deref()),
                    )?);
                };
                let (username, password) = match decoded.split_once(':') {
                    Some((username, password)) => (username.to_owned(), password.to_owned()),
                    None => {
                        return Err(http_exception(
                            py,
                            401,
                            "Not authenticated",
                            &basic_authenticate(realm.as_deref()),
                        )?);
                    }
                };
                Ok(Py::new(py, HTTPBasicCredentials { username, password })?.into_any())
            })
        })
    }
}

#[pyclass(extends = HTTPBase)]
pub struct HTTPBearer {}

#[pymethods]
impl HTTPBearer {
    #[new]
    #[allow(non_snake_case)]
    #[pyo3(signature = (*, bearerFormat=None, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        bearerFormat: Option<String>,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, HTTPBase)> {
        let model = openapi_model(py, "HTTPBearer", |kwargs| {
            if let Some(bearer_format) = &bearerFormat {
                kwargs.set_item("bearerFormat", bearer_format)?;
            }
            if let Some(description) = &description {
                kwargs.set_item("description", description)?;
            }
            Ok(())
        })?;
        Ok((
            Self {},
            HTTPBase {
                model,
                scheme_name: scheme_name.unwrap_or_else(|| String::from("HTTPBearer")),
                auto_error,
            },
        ))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self_.as_super().auto_error;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| {
                extract_http_credentials(py, &request, auto_error, "bearer", "Bearer")
            })
        })
    }
}

#[pyclass(extends = HTTPBase)]
pub struct HTTPDigest {}

#[pymethods]
impl HTTPDigest {
    #[new]
    #[pyo3(signature = (*, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, HTTPBase)> {
        Ok((
            Self {},
            HTTPBase::build(
                py,
                "digest",
                scheme_name,
                description,
                auto_error,
                "HTTPDigest",
            )?,
        ))
    }

    fn __call__<'py>(
        self_: PyRef<'py, Self>,
        py: Python<'py>,
        request: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self_.as_super().auto_error;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| {
                extract_http_credentials(py, &request, auto_error, "digest", "Digest")
            })
        })
    }
}

fn authenticate_value(scheme: &str) -> String {
    let mut chars = scheme.chars();
    match chars.next() {
        Some(first) => format!(
            "{}{}",
            first.to_ascii_uppercase(),
            chars.as_str().to_ascii_lowercase()
        ),
        None => String::from("HTTP"),
    }
}

fn basic_authenticate(realm: Option<&str>) -> String {
    realm.map_or_else(
        || String::from("Basic"),
        |realm| format!("Basic realm=\"{realm}\""),
    )
}

fn missing_basic(py: Python<'_>, auto_error: bool, realm: Option<&str>) -> PyResult<Py<PyAny>> {
    if auto_error {
        Err(http_exception(
            py,
            401,
            "Not authenticated",
            &basic_authenticate(realm),
        )?)
    } else {
        Ok(py_none(py))
    }
}

fn extract_http_credentials(
    py: Python<'_>,
    request: &Py<PyAny>,
    auto_error: bool,
    expected_scheme: &str,
    authenticate: &str,
) -> PyResult<Py<PyAny>> {
    let authorization = header_value(py, request, "Authorization")?;
    let (scheme, credentials) = parse_authorization(authorization.as_deref());
    if authorization.is_none()
        || scheme.is_empty()
        || credentials.is_empty()
        || !scheme.eq_ignore_ascii_case(expected_scheme)
    {
        if auto_error {
            Err(http_exception(py, 401, "Not authenticated", authenticate)?)
        } else {
            Ok(py_none(py))
        }
    } else {
        Ok(Py::new(
            py,
            HTTPAuthorizationCredentials {
                scheme,
                credentials,
            },
        )?
        .into_any())
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<HTTPBasicCredentials>()?;
    m.add_class::<HTTPAuthorizationCredentials>()?;
    m.add_class::<HTTPBase>()?;
    m.add_class::<HTTPBasic>()?;
    m.add_class::<HTTPBearer>()?;
    m.add_class::<HTTPDigest>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- Pure Rust tests: no Python needed ---

    #[test]
    fn authenticate_value_bearer() {
        assert_eq!(authenticate_value("bearer"), "Bearer");
    }

    #[test]
    fn authenticate_value_basic() {
        assert_eq!(authenticate_value("basic"), "Basic");
    }

    #[test]
    fn authenticate_value_digest() {
        assert_eq!(authenticate_value("digest"), "Digest");
    }

    #[test]
    fn authenticate_value_all_uppercase() {
        // "BEARER" → first.to_ascii_uppercase() = 'B', rest.to_ascii_lowercase() = "earer"
        assert_eq!(authenticate_value("BEARER"), "Bearer");
    }

    #[test]
    fn authenticate_value_mixed_case() {
        assert_eq!(authenticate_value("Other"), "Other");
    }

    #[test]
    fn authenticate_value_empty() {
        assert_eq!(authenticate_value(""), "HTTP");
    }

    #[test]
    fn authenticate_value_single_char() {
        assert_eq!(authenticate_value("a"), "A");
    }

    #[test]
    fn authenticate_value_single_uppercase_char() {
        assert_eq!(authenticate_value("B"), "B");
    }

    #[test]
    fn basic_authenticate_no_realm() {
        assert_eq!(basic_authenticate(None), "Basic");
    }

    #[test]
    fn basic_authenticate_with_realm() {
        assert_eq!(basic_authenticate(Some("simple")), "Basic realm=\"simple\"");
    }

    #[test]
    fn basic_authenticate_empty_realm() {
        assert_eq!(basic_authenticate(Some("")), "Basic realm=\"\"");
    }

    #[test]
    fn http_basic_credentials_fields() {
        let creds = HTTPBasicCredentials {
            username: String::from("john"),
            password: String::from("secret"),
        };
        assert_eq!(creds.username, "john");
        assert_eq!(creds.password, "secret");
    }

    #[test]
    fn http_authorization_credentials_fields() {
        let creds = HTTPAuthorizationCredentials {
            scheme: String::from("Bearer"),
            credentials: String::from("token123"),
        };
        assert_eq!(creds.scheme, "Bearer");
        assert_eq!(creds.credentials, "token123");
    }

    // --- Python-backed tests ---

    #[cfg(feature = "testing")]
    use pyo3::types::PyDict;

    #[cfg(feature = "testing")]
    fn request(py: Python<'_>, headers: &[(&str, &str)]) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        let headers_dict = PyDict::new(py);
        for (key, value) in headers {
            headers_dict.set_item(key, value)?;
        }
        let kwargs = PyDict::new(py);
        kwargs.set_item("headers", headers_dict)?;
        kwargs.set_item("query_params", PyDict::new(py))?;
        kwargs.set_item("cookies", PyDict::new(py))?;
        Ok(types
            .getattr("SimpleNamespace")?
            .call((), Some(&kwargs))?
            .unbind())
    }

    #[cfg(feature = "testing")]
    fn dummy_model(py: Python<'_>, scheme: &str) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("scheme", scheme)?;
        Ok(types
            .getattr("SimpleNamespace")?
            .call((), Some(&kwargs))?
            .unbind())
    }

    #[cfg(feature = "testing")]
    fn awaitable_result(py: Python<'_>, awaitable: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        Ok(py
            .import("asyncio")?
            .call_method1("run", (&awaitable,))?
            .unbind())
    }

    // Construction tests use direct struct creation with dummy_model (SimpleNamespace)
    // because ::new() calls openapi_model() which requires the full fastapi Python package.
    // We're testing field layout and defaults, not the OpenAPI model creation.

    #[test]
    #[cfg(feature = "testing")]
    fn http_base_scheme_name_and_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = HTTPBase {
                model: dummy_model(py, "bearer")?,
                scheme_name: String::from("HTTPBase"),
                auto_error: true,
            };
            assert_eq!(base.scheme_name, "HTTPBase");
            assert!(base.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_base_auto_error_false() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = HTTPBase {
                model: dummy_model(py, "bearer")?,
                scheme_name: String::from("Custom"),
                auto_error: false,
            };
            assert_eq!(base.scheme_name, "Custom");
            assert!(!base.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_base_model_accessible() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let base = HTTPBase {
                model: dummy_model(py, "bearer")?,
                scheme_name: String::from("HTTPBase"),
                auto_error: true,
            };
            let scheme: String = base.model.bind(py).getattr("scheme")?.extract()?;
            assert_eq!(scheme, "bearer");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_bearer_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "bearer")?,
                scheme_name: String::from("HTTPBearer"),
                auto_error: true,
            };
            // HTTPBearer is a unit struct extending HTTPBase
            let _scheme = Py::new(py, (HTTPBearer {}, parent))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_basic_with_realm() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "basic")?,
                scheme_name: String::from("HTTPBasic"),
                auto_error: true,
            };
            let basic = HTTPBasic {
                realm: Some(String::from("simple")),
            };
            assert_eq!(basic.realm.as_deref(), Some("simple"));
            assert_eq!(parent.scheme_name, "HTTPBasic");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_basic_no_realm() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "basic")?,
                scheme_name: String::from("HTTPBasic"),
                auto_error: false,
            };
            let basic = HTTPBasic { realm: None };
            assert!(basic.realm.is_none());
            assert!(!parent.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn http_digest_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "digest")?,
                scheme_name: String::from("HTTPDigest"),
                auto_error: true,
            };
            // HTTPDigest is a unit struct extending HTTPBase
            let _scheme = Py::new(py, (HTTPDigest {}, parent))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_bearer_valid() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[("Authorization", "Bearer mytoken123")])?;
            let result = extract_http_credentials(py, &req, true, "bearer", "Bearer")?;
            let creds = result.bind(py);
            assert_eq!(creds.getattr("scheme")?.extract::<String>()?, "Bearer");
            assert_eq!(
                creds.getattr("credentials")?.extract::<String>()?,
                "mytoken123"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_wrong_scheme_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[("Authorization", "Basic notbearer")])?;
            let result = extract_http_credentials(py, &req, true, "bearer", "Bearer");
            assert!(result.is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_missing_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[])?;
            let result = extract_http_credentials(py, &req, false, "bearer", "Bearer")?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_wrong_scheme_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[("Authorization", "Basic notbearer")])?;
            let result = extract_http_credentials(py, &req, false, "bearer", "Bearer")?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_digest_valid() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[("Authorization", "Digest foobar")])?;
            let result = extract_http_credentials(py, &req, true, "digest", "Digest")?;
            let creds = result.bind(py);
            assert_eq!(creds.getattr("scheme")?.extract::<String>()?, "Digest");
            assert_eq!(creds.getattr("credentials")?.extract::<String>()?, "foobar");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_http_credentials_trims_whitespace() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, &[("Authorization", "Bearer  mytoken ")])?;
            let result = extract_http_credentials(py, &req, true, "bearer", "Bearer")?;
            let creds = result.bind(py);
            assert_eq!(
                creds.getattr("credentials")?.extract::<String>()?,
                "mytoken"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn http_basic_decodes_credentials() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "basic")?,
                scheme_name: String::from("HTTPBasic"),
                auto_error: true,
            };
            let scheme = Py::new(
                py,
                (
                    HTTPBasic {
                        realm: Some(String::from("simple")),
                    },
                    parent,
                ),
            )?;
            let request = request(py, &[("Authorization", "Basic am9objpzZWNyZXQ=")])?;
            let result =
                awaitable_result(py, scheme.bind(py).call_method1("__call__", (request,))?)?;
            assert_eq!(
                result.bind(py).getattr("username")?.extract::<String>()?,
                "john"
            );
            assert_eq!(
                result.bind(py).getattr("password")?.extract::<String>()?,
                "secret"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn http_bearer_optional_returns_none() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = HTTPBase {
                model: dummy_model(py, "bearer")?,
                scheme_name: String::from("HTTPBearer"),
                auto_error: false,
            };
            let scheme = Py::new(py, (HTTPBearer {}, parent))?;
            let request = request(py, &[])?;
            let result =
                awaitable_result(py, scheme.bind(py).call_method1("__call__", (request,))?)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }
}
