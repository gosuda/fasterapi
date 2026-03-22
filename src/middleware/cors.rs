use super::{
    HeaderPair, add_vary_header, call_asgi_app, call_async_callable, get_header, has_header,
    make_message_collector, message_headers, message_status, message_type, messages_to_vec,
    scope_headers, scope_method, scope_type, send_body, send_start, upsert_header,
};
use pyo3::prelude::*;

const ALL_METHODS: [&str; 7] = ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"];
const SAFELISTED_HEADERS: [&str; 4] = [
    "Accept",
    "Accept-Language",
    "Content-Language",
    "Content-Type",
];

#[pyclass]
pub struct CORSMiddleware {
    app: Py<PyAny>,
    allow_origins: Vec<String>,
    allow_methods: Vec<String>,
    allow_headers: Vec<String>,
    allow_credentials: bool,
    compiled_origin_regex: Option<Py<PyAny>>,
    expose_headers: Vec<String>,
    max_age: u32,
    allow_all_origins: bool,
    allow_all_headers: bool,
}

#[pymethods]
impl CORSMiddleware {
    #[new]
    #[pyo3(signature = (
        app,
        allow_origins=Vec::new(),
        allow_methods=vec!["GET".to_owned()],
        allow_headers=Vec::new(),
        allow_credentials=false,
        allow_origin_regex=None,
        expose_headers=Vec::new(),
        max_age=600
    ))]
    fn new(
        py: Python<'_>,
        app: Py<PyAny>,
        allow_origins: Vec<String>,
        allow_methods: Vec<String>,
        allow_headers: Vec<String>,
        allow_credentials: bool,
        allow_origin_regex: Option<String>,
        expose_headers: Vec<String>,
        max_age: u32,
    ) -> PyResult<Self> {
        let allow_all_origins = allow_origins.iter().any(|origin| origin == "*");
        let allow_all_headers = allow_headers.iter().any(|header| header == "*");
        let allow_methods = if allow_methods.iter().any(|method| method == "*") {
            ALL_METHODS
                .iter()
                .map(|method| (*method).to_owned())
                .collect()
        } else {
            allow_methods
        };
        let mut allowed_headers = SAFELISTED_HEADERS
            .iter()
            .map(|header| header.to_ascii_lowercase())
            .collect::<Vec<_>>();
        allowed_headers.extend(
            allow_headers
                .into_iter()
                .map(|header| header.to_ascii_lowercase()),
        );
        allowed_headers.sort();
        allowed_headers.dedup();
        let compiled_origin_regex = if let Some(pattern) = allow_origin_regex.as_deref() {
            Some(
                py.import("re")?
                    .call_method1("compile", (pattern,))?
                    .unbind(),
            )
        } else {
            None
        };

        Ok(Self {
            app,
            allow_origins,
            allow_methods,
            allow_headers: allowed_headers,
            allow_credentials,
            compiled_origin_regex,
            expose_headers,
            max_age,
            allow_all_origins,
            allow_all_headers,
        })
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let allow_origins = self.allow_origins.clone();
        let allow_methods = self.allow_methods.clone();
        let allow_headers = self.allow_headers.clone();
        let allow_credentials = self.allow_credentials;
        let compiled_origin_regex = self
            .compiled_origin_regex
            .as_ref()
            .map(|pattern| pattern.clone_ref(py));
        let expose_headers = self.expose_headers.clone();
        let max_age = self.max_age;
        let allow_all_origins = self.allow_all_origins;
        let allow_all_headers = self.allow_all_headers;

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if Python::attach(|py| scope_type(py, &scope))?.ne("http") {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let request_method = Python::attach(|py| scope_method(py, &scope))?;
            let request_headers = Python::attach(|py| scope_headers(py, &scope))?;
            let Some(origin) = get_header(&request_headers, "origin") else {
                return call_asgi_app(&app, scope, receive, send).await;
            };

            let state = CorsState {
                allow_origins,
                allow_methods,
                allow_headers,
                allow_credentials,
                compiled_origin_regex,
                expose_headers,
                max_age,
                allow_all_origins,
                allow_all_headers,
            };

            if request_method.eq_ignore_ascii_case("OPTIONS")
                && get_header(&request_headers, "access-control-request-method").is_some()
            {
                let (status, headers, body) = state.preflight_response(&request_headers)?;
                send_start(&send, status, &headers).await?;
                send_body(&send, body.as_bytes(), false).await?;
                return Ok(());
            }

            let (capture_send, messages) = Python::attach(make_message_collector)?;
            call_asgi_app(&app, scope, receive, capture_send).await?;

            let captured = Python::attach(|py| messages_to_vec(py, &messages))?;
            if captured.is_empty() {
                return Ok(());
            }

            let mut replayed_start = false;
            for message in &captured {
                let kind = Python::attach(|py| message_type(py, message))?;
                if !replayed_start && kind == "http.response.start" {
                    let status = Python::attach(|py| message_status(py, message))?;
                    let mut headers = Python::attach(|py| message_headers(py, message))?;
                    state.apply_simple_headers(&request_headers, &origin, &mut headers)?;
                    send_start(&send, status, &headers).await?;
                    replayed_start = true;
                } else {
                    let cloned = Python::attach(|py| message.clone_ref(py));
                    call_async_callable(&send, cloned).await?;
                }
            }
            Ok(())
        })
    }
}

struct CorsState {
    allow_origins: Vec<String>,
    allow_methods: Vec<String>,
    allow_headers: Vec<String>,
    allow_credentials: bool,
    compiled_origin_regex: Option<Py<PyAny>>,
    expose_headers: Vec<String>,
    max_age: u32,
    allow_all_origins: bool,
    allow_all_headers: bool,
}

impl CorsState {
    fn is_allowed_origin(&self, origin: &str) -> PyResult<bool> {
        if self.allow_all_origins || self.allow_origins.iter().any(|allowed| allowed == origin) {
            return Ok(true);
        }
        let Some(pattern) = &self.compiled_origin_regex else {
            return Ok(false);
        };
        Python::attach(|py| {
            Ok(!pattern
                .bind(py)
                .call_method1("fullmatch", (origin,))?
                .is_none())
        })
    }

    fn preflight_response(
        &self,
        request_headers: &[HeaderPair],
    ) -> PyResult<(u16, Vec<HeaderPair>, String)> {
        let requested_origin = get_header(request_headers, "origin").unwrap_or_default();
        let requested_method =
            get_header(request_headers, "access-control-request-method").unwrap_or_default();
        let requested_headers = get_header(request_headers, "access-control-request-headers");

        let mut headers = Vec::new();
        if self.allow_credentials {
            add_vary_header(&mut headers, "Origin");
            upsert_header(&mut headers, "access-control-allow-credentials", "true");
        } else if self.allow_all_origins {
            upsert_header(&mut headers, "access-control-allow-origin", "*");
        } else {
            add_vary_header(&mut headers, "Origin");
        }
        upsert_header(
            &mut headers,
            "access-control-allow-methods",
            &self.allow_methods.join(", "),
        );
        upsert_header(
            &mut headers,
            "access-control-max-age",
            &self.max_age.to_string(),
        );
        if !self.allow_all_headers {
            upsert_header(
                &mut headers,
                "access-control-allow-headers",
                &self.allow_headers.join(", "),
            );
        }

        let mut failures = Vec::new();
        if self.is_allowed_origin(&requested_origin)? {
            if self.allow_credentials || !self.allow_all_origins {
                upsert_header(
                    &mut headers,
                    "access-control-allow-origin",
                    &requested_origin,
                );
            }
        } else {
            failures.push("origin");
        }

        if !self
            .allow_methods
            .iter()
            .any(|method| method == &requested_method)
        {
            failures.push("method");
        }

        if self.allow_all_headers {
            if let Some(requested_headers) = requested_headers.as_deref() {
                upsert_header(
                    &mut headers,
                    "access-control-allow-headers",
                    requested_headers,
                );
            }
        } else if let Some(requested_headers) = requested_headers.as_deref() {
            for header in requested_headers
                .split(',')
                .map(str::trim)
                .filter(|header| !header.is_empty())
            {
                if !self
                    .allow_headers
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(header))
                {
                    failures.push("headers");
                    break;
                }
            }
        }

        let body = if failures.is_empty() {
            "OK".to_owned()
        } else {
            format!("Disallowed CORS {}", failures.join(", "))
        };
        upsert_header(&mut headers, "content-type", "text/plain; charset=utf-8");
        upsert_header(&mut headers, "content-length", &body.len().to_string());
        Ok((if failures.is_empty() { 200 } else { 400 }, headers, body))
    }

    fn apply_simple_headers(
        &self,
        request_headers: &[HeaderPair],
        origin: &str,
        headers: &mut Vec<HeaderPair>,
    ) -> PyResult<()> {
        let origin_is_allowed = self.allow_all_origins || self.is_allowed_origin(origin)?;

        if self.allow_credentials {
            upsert_header(headers, "access-control-allow-credentials", "true");
            if origin_is_allowed {
                upsert_header(headers, "access-control-allow-origin", origin);
                add_vary_header(headers, "Origin");
            }
        } else if self.allow_all_origins {
            upsert_header(headers, "access-control-allow-origin", "*");
        } else if origin_is_allowed {
            upsert_header(headers, "access-control-allow-origin", origin);
            add_vary_header(headers, "Origin");
        }
        if !self.expose_headers.is_empty() {
            upsert_header(
                headers,
                "access-control-expose-headers",
                &self.expose_headers.join(", "),
            );
        }

        if has_header(request_headers, "cookie")
            && self.allow_all_origins
            && !self.allow_credentials
        {
            upsert_header(headers, "access-control-allow-origin", origin);
            add_vary_header(headers, "Origin");
        }
        Ok(())
    }
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<CORSMiddleware>()?;
    Ok(())
}

impl std::fmt::Debug for CORSMiddleware {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CORSMiddleware")
            .field("allow_origins", &self.allow_origins)
            .field("allow_methods", &self.allow_methods)
            .field("allow_headers", &self.allow_headers)
            .field("allow_credentials", &self.allow_credentials)
            .field("expose_headers", &self.expose_headers)
            .field("max_age", &self.max_age)
            .field("allow_all_origins", &self.allow_all_origins)
            .field("allow_all_headers", &self.allow_all_headers)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::PyDict;
    #[cfg(feature = "testing")]
    use pyo3::types::PyList;

    fn state() -> CorsState {
        CorsState {
            allow_origins: vec!["https://allowed.example".to_owned()],
            allow_methods: vec!["GET".to_owned(), "POST".to_owned()],
            allow_headers: vec!["accept".to_owned(), "x-token".to_owned()],
            allow_credentials: true,
            compiled_origin_regex: None,
            expose_headers: vec!["X-Trace".to_owned()],
            max_age: 600,
            allow_all_origins: false,
            allow_all_headers: false,
        }
    }

    #[test]
    fn cors_state_matches_explicit_origins_without_python() {
        assert!(
            state()
                .is_allowed_origin("https://allowed.example")
                .unwrap()
        );
        assert!(
            !state()
                .is_allowed_origin("https://blocked.example")
                .unwrap()
        );
    }

    #[test]
    fn cors_state_matches_compiled_regex() {
        Python::initialize();
        Python::attach(|py| {
            let compiled = py
                .import("re")
                .unwrap()
                .call_method1("compile", (r"https://.*\.example",))
                .unwrap()
                .unbind();
            let state = CorsState {
                allow_origins: vec![],
                allow_methods: vec![],
                allow_headers: vec![],
                allow_credentials: false,
                compiled_origin_regex: Some(compiled),
                expose_headers: vec![],
                max_age: 0,
                allow_all_origins: false,
                allow_all_headers: false,
            };

            assert!(state.is_allowed_origin("https://api.example").unwrap());
            assert!(!state.is_allowed_origin("https://api.example.evil").unwrap());
        });
    }

    #[test]
    fn cors_constructor_rejects_invalid_origin_regex() {
        Python::initialize();
        Python::attach(|py| {
            let app = PyDict::new(py).into_any().unbind();
            let err = CORSMiddleware::new(
                py,
                app,
                vec![],
                vec!["GET".to_owned()],
                vec![],
                false,
                Some("(".to_owned()),
                vec![],
                600,
            )
            .expect_err("invalid regex should fail during construction");

            assert!(err.is_instance_of::<pyo3::exceptions::PyException>(py));
        });
    }

    #[test]
    fn cors_preflight_rejects_disallowed_headers() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"POST".to_vec()),
            (
                b"access-control-request-headers".to_vec(),
                b"X-Token, X-Other".to_vec(),
            ),
        ];

        let (status, headers, body) = state().preflight_response(&request_headers).unwrap();

        assert_eq!(status, 400);
        assert_eq!(body, "Disallowed CORS headers");
        assert_eq!(
            get_header(&headers, "access-control-allow-origin").as_deref(),
            Some("https://allowed.example")
        );
    }

    #[test]
    fn cors_simple_response_mirrors_origin_when_credentials_are_enabled() {
        let request_headers = vec![(b"cookie".to_vec(), b"session=1".to_vec())];
        let mut headers = Vec::new();

        let mut state = state();
        state.allow_all_origins = true;
        state
            .apply_simple_headers(&request_headers, "https://allowed.example", &mut headers)
            .unwrap();

        assert_eq!(
            get_header(&headers, "access-control-allow-origin").as_deref(),
            Some("https://allowed.example")
        );
        assert_eq!(
            get_header(&headers, "access-control-allow-credentials").as_deref(),
            Some("true")
        );
        assert_eq!(
            get_header(&headers, "access-control-expose-headers").as_deref(),
            Some("X-Trace")
        );
    }

    #[test]
    fn cors_preflight_with_credentials_never_emits_wildcard_origin() {
        let mut state = state();
        state.allow_all_origins = true;
        let request_headers = vec![
            (b"origin".to_vec(), b"https://any.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];

        let (_status, headers, _body) = state.preflight_response(&request_headers).unwrap();

        assert_eq!(
            get_header(&headers, "access-control-allow-origin").as_deref(),
            Some("https://any.example")
        );
    }

    #[test]
    fn cors_simple_headers_with_credentials_never_emit_wildcard_origin() {
        let mut state = state();
        state.allow_all_origins = true;
        let mut headers = Vec::new();

        state
            .apply_simple_headers(&[], "https://any.example", &mut headers)
            .unwrap();

        assert_eq!(
            get_header(&headers, "access-control-allow-origin").as_deref(),
            Some("https://any.example")
        );
    }

    #[test]
    #[cfg(feature = "testing")]
    #[ignore = "requires a Python asyncio integration harness"]
    fn cors_preflight_sets_allow_origin_and_methods() {
        Python::initialize();
        Python::attach(|py| {
            let globals = PyDict::new(py);
            globals.set_item("messages", PyList::empty(py)).unwrap();
            py.import("builtins")
                .unwrap()
                .call_method1(
                    "exec",
                    (
                        r#"
async def receive():
    return {"type": "http.request", "body": b"", "more_body": False}

async def send(message):
    messages.append(dict(message))

async def app(scope, receive, send):
    raise AssertionError("app should not run for preflight")
"#,
                        &globals,
                    ),
                )
                .unwrap();

            let middleware = CORSMiddleware::new(
                py,
                globals.get_item("app").unwrap().unwrap().unbind(),
                vec!["https://allowed.example".to_owned()],
                vec!["GET".to_owned(), "POST".to_owned()],
                vec!["X-Token".to_owned()],
                true,
                None,
                vec![],
                600,
            )
            .unwrap();

            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            scope.set_item("method", "OPTIONS").unwrap();
            scope
                .set_item(
                    "headers",
                    vec![
                        (b"origin".to_vec(), b"https://allowed.example".to_vec()),
                        (b"access-control-request-method".to_vec(), b"POST".to_vec()),
                        (
                            b"access-control-request-headers".to_vec(),
                            b"X-Token".to_vec(),
                        ),
                    ],
                )
                .unwrap();

            let awaitable = middleware
                .__call__(
                    py,
                    scope.unbind().into_any(),
                    globals.get_item("receive").unwrap().unwrap().unbind(),
                    globals.get_item("send").unwrap().unwrap().unbind(),
                )
                .unwrap();
            py.import("asyncio")
                .unwrap()
                .call_method1("run", (&awaitable,))
                .unwrap();

            let messages = globals.get_item("messages").unwrap().unwrap();
            assert_eq!(messages.len().unwrap(), 2);
            let start = messages.get_item(0).unwrap();
            let status: u16 = start.get_item("status").unwrap().extract().unwrap();
            assert_eq!(status, 200);
            let headers: Vec<(Vec<u8>, Vec<u8>)> =
                start.get_item("headers").unwrap().extract().unwrap();
            assert_eq!(
                get_header(&headers, "access-control-allow-origin").unwrap(),
                "https://allowed.example"
            );
            assert_eq!(
                get_header(&headers, "access-control-allow-methods").unwrap(),
                "GET, POST"
            );
        });
    }

    // --- New pure-Rust tests ---

    #[test]
    fn cors_wildcard_origin_allows_any() {
        let mut s = state();
        s.allow_all_origins = true;
        assert!(s.is_allowed_origin("https://anything.example").unwrap());
        assert!(s.is_allowed_origin("").unwrap());
    }

    #[test]
    fn cors_origin_matching_is_case_sensitive() {
        assert!(
            !state()
                .is_allowed_origin("HTTPS://ALLOWED.EXAMPLE")
                .unwrap()
        );
    }

    #[test]
    fn cors_no_origin_no_regex_returns_false() {
        let s = CorsState {
            allow_origins: vec![],
            allow_methods: vec![],
            allow_headers: vec![],
            allow_credentials: false,
            compiled_origin_regex: None,
            expose_headers: vec![],
            max_age: 0,
            allow_all_origins: false,
            allow_all_headers: false,
        };
        assert!(!s.is_allowed_origin("https://any.example").unwrap());
    }

    #[test]
    fn cors_multiple_allowed_origins() {
        let s = CorsState {
            allow_origins: vec![
                "https://a.example".to_owned(),
                "https://b.example".to_owned(),
            ],
            allow_methods: vec!["GET".to_owned()],
            allow_headers: vec![],
            allow_credentials: false,
            compiled_origin_regex: None,
            expose_headers: vec![],
            max_age: 600,
            allow_all_origins: false,
            allow_all_headers: false,
        };
        assert!(s.is_allowed_origin("https://a.example").unwrap());
        assert!(s.is_allowed_origin("https://b.example").unwrap());
        assert!(!s.is_allowed_origin("https://c.example").unwrap());
    }

    #[test]
    fn cors_preflight_success_returns_200() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (status, _headers, body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(status, 200);
        assert_eq!(body, "OK");
    }

    #[test]
    fn cors_preflight_rejects_disallowed_method() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (
                b"access-control-request-method".to_vec(),
                b"DELETE".to_vec(),
            ),
        ];
        let (status, _headers, body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(status, 400);
        assert!(body.contains("method"));
    }

    #[test]
    fn cors_preflight_rejects_disallowed_origin() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://evil.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (status, _headers, body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(status, 400);
        assert!(body.contains("origin"));
    }

    #[test]
    fn cors_preflight_includes_max_age_header() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (_status, headers, _body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(
            get_header(&headers, "access-control-max-age").as_deref(),
            Some("600")
        );
    }

    #[test]
    fn cors_preflight_includes_allow_methods() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (_status, headers, _body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(
            get_header(&headers, "access-control-allow-methods").as_deref(),
            Some("GET, POST")
        );
    }

    #[test]
    fn cors_preflight_credentials_flag() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (_status, headers, _body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(
            get_header(&headers, "access-control-allow-credentials").as_deref(),
            Some("true")
        );
    }

    #[test]
    fn cors_preflight_no_credentials_omits_header() {
        let mut s = state();
        s.allow_credentials = false;
        s.allow_all_origins = true;
        let request_headers = vec![
            (b"origin".to_vec(), b"https://any.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (_status, headers, _body) = s.preflight_response(&request_headers).unwrap();
        assert!(get_header(&headers, "access-control-allow-credentials").is_none());
    }

    #[test]
    fn cors_preflight_wildcard_all_headers_echoes_requested() {
        let mut s = state();
        s.allow_all_headers = true;
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
            (
                b"access-control-request-headers".to_vec(),
                b"X-Custom, X-Other".to_vec(),
            ),
        ];
        let (status, headers, _body) = s.preflight_response(&request_headers).unwrap();
        assert_eq!(status, 200);
        assert_eq!(
            get_header(&headers, "access-control-allow-headers").as_deref(),
            Some("X-Custom, X-Other")
        );
    }

    #[test]
    fn cors_simple_headers_wildcard_origin() {
        let mut s = state();
        s.allow_all_origins = true;
        s.allow_credentials = false;
        let request_headers = vec![];
        let mut headers = Vec::new();
        s.apply_simple_headers(&request_headers, "https://any.example", &mut headers)
            .unwrap();
        assert_eq!(
            get_header(&headers, "access-control-allow-origin").as_deref(),
            Some("*")
        );
    }

    #[test]
    fn cors_simple_headers_expose_headers() {
        let request_headers = vec![];
        let mut headers = Vec::new();
        state()
            .apply_simple_headers(&request_headers, "https://allowed.example", &mut headers)
            .unwrap();
        assert_eq!(
            get_header(&headers, "access-control-expose-headers").as_deref(),
            Some("X-Trace")
        );
    }

    #[test]
    fn cors_simple_headers_no_expose_when_empty() {
        let mut s = state();
        s.expose_headers = vec![];
        let request_headers = vec![];
        let mut headers = Vec::new();
        s.apply_simple_headers(&request_headers, "https://allowed.example", &mut headers)
            .unwrap();
        assert!(get_header(&headers, "access-control-expose-headers").is_none());
    }

    #[test]
    fn cors_preflight_content_type_and_content_length() {
        let request_headers = vec![
            (b"origin".to_vec(), b"https://allowed.example".to_vec()),
            (b"access-control-request-method".to_vec(), b"GET".to_vec()),
        ];
        let (_status, headers, body) = state().preflight_response(&request_headers).unwrap();
        assert_eq!(
            get_header(&headers, "content-type").as_deref(),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(
            get_header(&headers, "content-length").as_deref(),
            Some(&body.len().to_string() as &str)
        );
    }
}
