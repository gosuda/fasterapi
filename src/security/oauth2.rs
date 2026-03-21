use pyo3::prelude::*;
use pyo3::types::PyDict;

use super::{
    header_value, http_exception, http_exception_obj, openapi_model, parse_authorization, py_none,
    py_string,
};

#[pyclass(subclass)]
pub struct OAuth2 {
    #[pyo3(get)]
    pub model: Py<PyAny>,
    #[pyo3(get)]
    pub scheme_name: String,
    auto_error: bool,
}

impl OAuth2 {
    fn build(
        py: Python<'_>,
        flows: Py<PyAny>,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
        class_name: &str,
    ) -> PyResult<Self> {
        let model = openapi_model(py, "OAuth2", |kwargs| {
            kwargs.set_item("flows", flows.bind(py))?;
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
impl OAuth2 {
    #[new]
    #[pyo3(signature = (*, flows=None, scheme_name=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        flows: Option<Py<PyAny>>,
        scheme_name: Option<String>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<Self> {
        let flows = match flows {
            Some(flows) => flows,
            None => openapi_model(py, "OAuthFlows", |_| Ok(()))?,
        };
        Self::build(py, flows, scheme_name, description, auto_error, "OAuth2")
    }

    fn make_not_authenticated_error(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        http_exception_obj(py, 401, "Not authenticated", "Bearer")
    }

    fn __call__<'py>(&self, py: Python<'py>, request: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let auto_error = self.auto_error;
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            Python::attach(|py| match header_value(py, &request, "Authorization")? {
                Some(value) => Ok(py_string(py, &value)),
                None if auto_error => Err(http_exception(py, 401, "Not authenticated", "Bearer")?),
                None => Ok(py_none(py)),
            })
        })
    }
}

#[pyclass(extends = OAuth2)]
pub struct OAuth2PasswordBearer {}

#[pymethods]
impl OAuth2PasswordBearer {
    #[new]
    #[allow(non_snake_case)]
    #[pyo3(signature = (*, tokenUrl, scheme_name=None, scopes=None, description=None, auto_error=true, refreshUrl=None))]
    fn new(
        py: Python<'_>,
        tokenUrl: String,
        scheme_name: Option<String>,
        scopes: Option<Py<PyAny>>,
        description: Option<String>,
        auto_error: bool,
        refreshUrl: Option<String>,
    ) -> PyResult<(Self, OAuth2)> {
        let scopes = scopes.unwrap_or_else(|| PyDict::new(py).into_any().unbind());
        let flows = openapi_model(py, "OAuthFlows", |kwargs| {
            let password = PyDict::new(py);
            password.set_item("tokenUrl", &tokenUrl)?;
            if let Some(refresh_url) = &refreshUrl {
                password.set_item("refreshUrl", refresh_url)?;
            }
            password.set_item("scopes", scopes.bind(py))?;
            kwargs.set_item("password", password)?;
            Ok(())
        })?;
        Ok((
            Self {},
            OAuth2::build(
                py,
                flows,
                scheme_name,
                description,
                auto_error,
                "OAuth2PasswordBearer",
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
            Python::attach(|py| extract_bearer_token(py, &request, auto_error))
        })
    }
}

#[pyclass(extends = OAuth2)]
pub struct OAuth2AuthorizationCodeBearer {}

#[pymethods]
impl OAuth2AuthorizationCodeBearer {
    #[new]
    #[allow(non_snake_case)]
    #[pyo3(signature = (*, authorizationUrl, tokenUrl, refreshUrl=None, scheme_name=None, scopes=None, description=None, auto_error=true))]
    fn new(
        py: Python<'_>,
        authorizationUrl: String,
        tokenUrl: String,
        refreshUrl: Option<String>,
        scheme_name: Option<String>,
        scopes: Option<Py<PyAny>>,
        description: Option<String>,
        auto_error: bool,
    ) -> PyResult<(Self, OAuth2)> {
        let scopes = scopes.unwrap_or_else(|| PyDict::new(py).into_any().unbind());
        let flows = openapi_model(py, "OAuthFlows", |kwargs| {
            let authorization_code = PyDict::new(py);
            authorization_code.set_item("authorizationUrl", &authorizationUrl)?;
            authorization_code.set_item("tokenUrl", &tokenUrl)?;
            if let Some(refresh_url) = &refreshUrl {
                authorization_code.set_item("refreshUrl", refresh_url)?;
            }
            authorization_code.set_item("scopes", scopes.bind(py))?;
            kwargs.set_item("authorizationCode", authorization_code)?;
            Ok(())
        })?;
        Ok((
            Self {},
            OAuth2::build(
                py,
                flows,
                scheme_name,
                description,
                auto_error,
                "OAuth2AuthorizationCodeBearer",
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
            Python::attach(|py| extract_bearer_token(py, &request, auto_error))
        })
    }
}

#[pyclass(subclass)]
pub struct OAuth2PasswordRequestForm {
    #[pyo3(get)]
    pub grant_type: Option<String>,
    #[pyo3(get)]
    pub username: String,
    #[pyo3(get)]
    pub password: String,
    #[pyo3(get)]
    pub scopes: Vec<String>,
    #[pyo3(get)]
    pub client_id: Option<String>,
    #[pyo3(get)]
    pub client_secret: Option<String>,
}

#[pymethods]
impl OAuth2PasswordRequestForm {
    #[new]
    #[pyo3(signature = (*, grant_type=None, username, password, scope=None, client_id=None, client_secret=None))]
    fn new(
        grant_type: Option<String>,
        username: String,
        password: String,
        scope: Option<String>,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> Self {
        Self {
            grant_type,
            username,
            password,
            scopes: scope
                .unwrap_or_default()
                .split_whitespace()
                .map(ToOwned::to_owned)
                .collect(),
            client_id,
            client_secret,
        }
    }
}

#[pyclass(extends = OAuth2PasswordRequestForm)]
pub struct OAuth2PasswordRequestFormStrict {}

#[pymethods]
impl OAuth2PasswordRequestFormStrict {
    #[new]
    #[pyo3(signature = (*, grant_type, username, password, scope=None, client_id=None, client_secret=None))]
    fn new(
        grant_type: String,
        username: String,
        password: String,
        scope: Option<String>,
        client_id: Option<String>,
        client_secret: Option<String>,
    ) -> (Self, OAuth2PasswordRequestForm) {
        (
            Self {},
            OAuth2PasswordRequestForm::new(
                Some(grant_type),
                username,
                password,
                scope,
                client_id,
                client_secret,
            ),
        )
    }
}

#[pyclass]
pub struct SecurityScopes {
    #[pyo3(get)]
    pub scopes: Vec<String>,
    #[pyo3(get)]
    pub scope_str: String,
}

#[pymethods]
impl SecurityScopes {
    #[new]
    #[pyo3(signature = (scopes=None))]
    fn new(scopes: Option<Vec<String>>) -> Self {
        let scopes = scopes.unwrap_or_default();
        let scope_str = scopes.join(" ");
        Self { scopes, scope_str }
    }
}

fn extract_bearer_token(
    py: Python<'_>,
    request: &Py<PyAny>,
    auto_error: bool,
) -> PyResult<Py<PyAny>> {
    let authorization = header_value(py, request, "Authorization")?;
    let (scheme, token) = parse_authorization(authorization.as_deref());
    if authorization.is_none() || !scheme.eq_ignore_ascii_case("bearer") {
        if auto_error {
            Err(http_exception(py, 401, "Not authenticated", "Bearer")?)
        } else {
            Ok(py_none(py))
        }
    } else {
        Ok(py_string(py, &token))
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<OAuth2>()?;
    m.add_class::<OAuth2PasswordBearer>()?;
    m.add_class::<OAuth2AuthorizationCodeBearer>()?;
    m.add_class::<OAuth2PasswordRequestForm>()?;
    m.add_class::<OAuth2PasswordRequestFormStrict>()?;
    m.add_class::<SecurityScopes>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "testing")]
    use pyo3::types::PyDict;

    #[cfg(feature = "testing")]
    fn request(py: Python<'_>, authorization: Option<&str>) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        let headers = PyDict::new(py);
        if let Some(authorization) = authorization {
            headers.set_item("Authorization", authorization)?;
        }
        let kwargs = PyDict::new(py);
        kwargs.set_item("headers", headers)?;
        kwargs.set_item("query_params", PyDict::new(py))?;
        kwargs.set_item("cookies", PyDict::new(py))?;
        Ok(types
            .getattr("SimpleNamespace")?
            .call((), Some(&kwargs))?
            .unbind())
    }

    #[cfg(feature = "testing")]
    fn dummy_model(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let types = py.import("types")?;
        Ok(types.getattr("SimpleNamespace")?.call0()?.unbind())
    }

    #[cfg(feature = "testing")]
    fn awaitable_result(py: Python<'_>, awaitable: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        Ok(py
            .import("asyncio")?
            .call_method1("run", (&awaitable,))?
            .unbind())
    }

    // --- Pure Rust tests ---

    #[test]
    fn oauth2_password_request_form_splits_scopes() {
        let form = OAuth2PasswordRequestForm::new(
            Some(String::from("password")),
            String::from("alice"),
            String::from("secret"),
            Some(String::from("read write")),
            None,
            None,
        );
        assert_eq!(form.scopes, vec!["read", "write"]);
    }

    #[test]
    fn oauth2_password_request_form_no_scope() {
        let form = OAuth2PasswordRequestForm::new(
            None,
            String::from("bob"),
            String::from("pass"),
            None,
            None,
            None,
        );
        assert!(form.scopes.is_empty());
        assert!(form.grant_type.is_none());
    }

    #[test]
    fn oauth2_password_request_form_empty_scope() {
        let form = OAuth2PasswordRequestForm::new(
            None,
            String::from("u"),
            String::from("p"),
            Some(String::new()),
            None,
            None,
        );
        assert!(form.scopes.is_empty());
    }

    #[test]
    fn oauth2_password_request_form_single_scope() {
        let form = OAuth2PasswordRequestForm::new(
            None,
            String::from("u"),
            String::from("p"),
            Some(String::from("admin")),
            None,
            None,
        );
        assert_eq!(form.scopes, vec!["admin"]);
    }

    #[test]
    fn oauth2_password_request_form_preserves_fields() {
        let form = OAuth2PasswordRequestForm::new(
            Some(String::from("password")),
            String::from("alice"),
            String::from("s3cret"),
            Some(String::from("read")),
            Some(String::from("client1")),
            Some(String::from("clientsecret")),
        );
        assert_eq!(form.grant_type.as_deref(), Some("password"));
        assert_eq!(form.username, "alice");
        assert_eq!(form.password, "s3cret");
        assert_eq!(form.scopes, vec!["read"]);
        assert_eq!(form.client_id.as_deref(), Some("client1"));
        assert_eq!(form.client_secret.as_deref(), Some("clientsecret"));
    }

    #[test]
    fn oauth2_password_request_form_whitespace_scopes() {
        let form = OAuth2PasswordRequestForm::new(
            None,
            String::from("u"),
            String::from("p"),
            Some(String::from("  a  b   c  ")),
            None,
            None,
        );
        assert_eq!(form.scopes, vec!["a", "b", "c"]);
    }

    #[test]
    fn oauth2_password_request_form_strict_sets_grant_type() {
        let (_, parent) = OAuth2PasswordRequestFormStrict::new(
            String::from("password"),
            String::from("alice"),
            String::from("secret"),
            None,
            None,
            None,
        );
        assert_eq!(parent.grant_type, Some(String::from("password")));
        assert_eq!(parent.username, "alice");
        assert_eq!(parent.password, "secret");
        assert!(parent.scopes.is_empty());
    }

    #[test]
    fn oauth2_password_request_form_strict_with_scopes() {
        let (_, parent) = OAuth2PasswordRequestFormStrict::new(
            String::from("password"),
            String::from("bob"),
            String::from("pw"),
            Some(String::from("read write")),
            Some(String::from("cid")),
            Some(String::from("csec")),
        );
        assert_eq!(parent.scopes, vec!["read", "write"]);
        assert_eq!(parent.client_id.as_deref(), Some("cid"));
        assert_eq!(parent.client_secret.as_deref(), Some("csec"));
    }

    #[test]
    fn security_scopes_builds_scope_str() {
        let scopes = SecurityScopes::new(Some(vec![
            String::from("items:read"),
            String::from("users:write"),
        ]));
        assert_eq!(scopes.scope_str, "items:read users:write");
    }

    #[test]
    fn security_scopes_none() {
        let scopes = SecurityScopes::new(None);
        assert!(scopes.scopes.is_empty());
        assert_eq!(scopes.scope_str, "");
    }

    #[test]
    fn security_scopes_empty_vec() {
        let scopes = SecurityScopes::new(Some(vec![]));
        assert!(scopes.scopes.is_empty());
        assert_eq!(scopes.scope_str, "");
    }

    #[test]
    fn security_scopes_single() {
        let scopes = SecurityScopes::new(Some(vec![String::from("admin")]));
        assert_eq!(scopes.scopes, vec!["admin"]);
        assert_eq!(scopes.scope_str, "admin");
    }

    // --- Python-backed tests ---

    // Construction tests use direct struct creation with dummy_model (SimpleNamespace)
    // because ::new() calls openapi_model() which requires the full fastapi Python package.

    #[test]
    #[cfg(feature = "testing")]
    fn oauth2_scheme_name_and_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let oauth = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("OAuth2"),
                auto_error: true,
            };
            assert_eq!(oauth.scheme_name, "OAuth2");
            assert!(oauth.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn oauth2_auto_error_false() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let oauth = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("MyOAuth"),
                auto_error: false,
            };
            assert_eq!(oauth.scheme_name, "MyOAuth");
            assert!(!oauth.auto_error);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn oauth2_password_bearer_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("OAuth2PasswordBearer"),
                auto_error: true,
            };
            let _scheme = Py::new(py, (OAuth2PasswordBearer {}, parent))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn oauth2_auth_code_bearer_struct_layout() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("OAuth2AuthorizationCodeBearer"),
                auto_error: true,
            };
            let _scheme = Py::new(py, (OAuth2AuthorizationCodeBearer {}, parent))?;
            assert_eq!(
                _scheme
                    .bind(py)
                    .getattr("scheme_name")?
                    .extract::<String>()?,
                "OAuth2AuthorizationCodeBearer"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_bearer_token_valid() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, Some("Bearer testtoken"))?;
            let result = extract_bearer_token(py, &req, true)?;
            assert_eq!(result.bind(py).extract::<String>()?, "testtoken");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_bearer_token_trims_whitespace() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, Some("Bearer  testtoken "))?;
            let result = extract_bearer_token(py, &req, true)?;
            assert_eq!(result.bind(py).extract::<String>()?, "testtoken");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_bearer_token_wrong_scheme_auto_error() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, Some("Basic something"))?;
            let result = extract_bearer_token(py, &req, true);
            assert!(result.is_err());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_bearer_token_missing_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, None)?;
            let result = extract_bearer_token(py, &req, false)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn extract_bearer_token_wrong_scheme_optional() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let req = request(py, Some("Other token"))?;
            let result = extract_bearer_token(py, &req, false)?;
            assert!(result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn oauth2_returns_raw_authorization_header() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let scheme = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("OAuth2"),
                auto_error: true,
            };
            let request = request(py, Some("Other token"))?;
            let result = awaitable_result(py, scheme.__call__(py, request)?)?;
            assert_eq!(result.bind(py).extract::<String>()?, "Other token");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn oauth2_password_bearer_extracts_token() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let parent = OAuth2 {
                model: dummy_model(py)?,
                scheme_name: String::from("OAuth2PasswordBearer"),
                auto_error: true,
            };
            let scheme = Py::new(py, (OAuth2PasswordBearer {}, parent))?;
            let request = request(py, Some("Bearer  testtoken "))?;
            let result =
                awaitable_result(py, scheme.bind(py).call_method1("__call__", (request,))?)?;
            assert_eq!(result.bind(py).extract::<String>()?, "testtoken");
            Ok(())
        })
        .unwrap();
    }
}
