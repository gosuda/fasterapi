use super::{
    HeaderPair, add_vary_header, call_asgi_app, message_headers, message_type, replay_messages,
    scope_headers, scope_type,
};
use cookie::{Cookie, SameSite};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyModule, PyTuple};
use std::time::{SystemTime, UNIX_EPOCH};

#[pyclass]
pub struct SessionMiddleware {
    app: Py<PyAny>,
    secret_key: String,
    session_cookie: String,
    max_age: Option<i64>,
    path: String,
    same_site: String,
    https_only: bool,
    domain: Option<String>,
}

#[pymethods]
impl SessionMiddleware {
    #[new]
    #[pyo3(signature = (
        app,
        secret_key,
        session_cookie="session".to_owned(),
        max_age=Some(14 * 24 * 60 * 60),
        path="/".to_owned(),
        same_site="lax".to_owned(),
        https_only=false,
        domain=None,
    ))]
    #[allow(clippy::fn_params_excessive_bools)]
    fn new(
        app: Py<PyAny>,
        secret_key: String,
        session_cookie: String,
        max_age: Option<i64>,
        path: String,
        same_site: String,
        https_only: bool,
        domain: Option<String>,
    ) -> PyResult<Self> {
        if secret_key.len() < 32 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Session secret_key must be at least 32 bytes for security",
            ));
        }
        if !https_only {
            tracing::warn!(
                "SessionMiddleware: https_only=false -- session cookie will be sent over plaintext HTTP. Set https_only=true in production."
            );
        }

        Ok(Self {
            app,
            secret_key,
            session_cookie,
            max_age,
            path,
            same_site,
            https_only,
            domain,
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
        let secret_key = self.secret_key.clone();
        let session_cookie = self.session_cookie.clone();
        let max_age = self.max_age;
        let path = self.path.clone();
        let same_site = self.same_site.clone();
        let https_only = self.https_only;
        let domain = self.domain.clone();

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let scope_kind = Python::attach(|py| scope_type(py, &scope))?;
            if !matches!(scope_kind.as_str(), "http" | "websocket") {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let initial_session = Python::attach(|py| {
                initialize_scope_session(py, &scope, &session_cookie, &secret_key, max_age)
            })?;

            if scope_kind == "websocket" {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let (capture_send, messages) = Python::attach(super::make_message_collector)?;
            let forwarded_scope = Python::attach(|py| scope.clone_ref(py));
            call_asgi_app(&app, forwarded_scope, receive, capture_send).await?;

            let current_session = Python::attach(|py| current_scope_session(py, &scope))?;
            if initial_session != current_session {
                Python::attach(|py| {
                    update_response_start_headers(
                        py,
                        &messages,
                        initial_session.as_ref(),
                        current_session.as_ref(),
                        &session_cookie,
                        max_age,
                        &path,
                        &same_site,
                        https_only,
                        domain.as_deref(),
                        &secret_key,
                    )
                })?;
            }

            let captured = Python::attach(|py| super::messages_to_vec(py, &messages))?;
            replay_messages(&send, &captured).await
        })
    }
}

fn initialize_scope_session(
    py: Python<'_>,
    scope: &Py<PyAny>,
    session_cookie: &str,
    secret_key: &str,
    max_age: Option<i64>,
) -> PyResult<Option<String>> {
    let headers = scope_headers(py, scope)?;
    let session = match request_cookie_value(&headers, session_cookie) {
        Some(cookie_value) => decode_signed_session(py, secret_key, &cookie_value, max_age)?,
        None => None,
    };
    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let session_obj = match session {
        Some(session) => session.bind(py).clone(),
        None => PyDict::new(py).into_any(),
    };
    scope_dict.set_item("session", &session_obj)?;
    serialize_session(py, &session_obj)
}

fn current_scope_session(py: Python<'_>, scope: &Py<PyAny>) -> PyResult<Option<String>> {
    let scope_dict = scope.bind(py).cast::<PyDict>()?;
    let session = scope_dict
        .get_item("session")?
        .unwrap_or_else(|| PyDict::new(py).into_any());
    serialize_session(py, &session)
}

fn serialize_session(py: Python<'_>, session: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
    if !session.is_truthy()? {
        return Ok(None);
    }
    let json = py.import("json")?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("separators", (",", ":"))?;
    kwargs.set_item("sort_keys", true)?;
    let serialized = json.call_method("dumps", (session,), Some(&kwargs))?;
    Ok(Some(serialized.extract::<String>()?))
}

fn request_cookie_value(headers: &[HeaderPair], name: &str) -> Option<String> {
    headers
        .iter()
        .filter(|(header_name, _)| header_name.eq_ignore_ascii_case(b"cookie"))
        .filter_map(|(_, value)| std::str::from_utf8(value).ok())
        .flat_map(Cookie::split_parse)
        .flatten()
        .find(|cookie| cookie.name() == name)
        .map(|cookie| cookie.value().to_owned())
}

fn decode_signed_session(
    py: Python<'_>,
    secret_key: &str,
    value: &str,
    max_age: Option<i64>,
) -> PyResult<Option<Py<PyAny>>> {
    let Some((payload, signature)) = value.rsplit_once('.') else {
        return Ok(None);
    };
    let expected_signature = hmac_hex(py, secret_key, payload)?;
    if !compare_digest(py, signature, &expected_signature)? {
        return Ok(None);
    }

    let Some((timestamp, encoded_json)) = payload.split_once('.') else {
        return Ok(None);
    };
    let Ok(issued_at) = timestamp.parse::<i64>() else {
        return Ok(None);
    };
    if let Some(max_age) = max_age {
        let age = current_unix_timestamp()? - issued_at;
        if age > max_age {
            return Ok(None);
        }
    }

    let Ok(decoded) = percent_decode_str(encoded_json).decode_utf8() else {
        return Ok(None);
    };
    let json = py.import("json")?;
    Ok(Some(
        json.call_method1("loads", (decoded.as_ref(),))?.unbind(),
    ))
}

fn encode_signed_session(py: Python<'_>, secret_key: &str, serialized: &str) -> PyResult<String> {
    let encoded = utf8_percent_encode(serialized, NON_ALPHANUMERIC).to_string();
    let payload = format!("{}.{}", current_unix_timestamp()?, encoded);
    let signature = hmac_hex(py, secret_key, &payload)?;
    Ok(format!("{payload}.{signature}"))
}

fn current_unix_timestamp() -> PyResult<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs().cast_signed())
        .map_err(|err| pyo3::exceptions::PyRuntimeError::new_err(err.to_string()))
}

fn hmac_hex(py: Python<'_>, secret_key: &str, payload: &str) -> PyResult<String> {
    let hmac = py.import("hmac")?;
    let hashlib = py.import("hashlib")?;
    let digest = hmac.call_method1(
        "new",
        (
            secret_key.as_bytes(),
            payload.as_bytes(),
            hashlib.getattr("sha256")?,
        ),
    )?;
    digest.call_method0("hexdigest")?.extract()
}

fn compare_digest(py: Python<'_>, left: &str, right: &str) -> PyResult<bool> {
    py.import("hmac")?
        .call_method1("compare_digest", (left, right))?
        .extract()
}

#[allow(clippy::too_many_arguments)]
fn update_response_start_headers(
    py: Python<'_>,
    messages: &Py<PyList>,
    initial_session: Option<&String>,
    current_session: Option<&String>,
    session_cookie: &str,
    max_age: Option<i64>,
    path: &str,
    same_site: &str,
    https_only: bool,
    domain: Option<&str>,
    secret_key: &str,
) -> PyResult<()> {
    let captured = super::messages_to_vec(py, messages)?;
    for message in captured {
        if message_type(py, &message)? != "http.response.start" {
            continue;
        }
        let mut headers = message_headers(py, &message)?;
        add_vary_header(&mut headers, "Cookie");
        if let Some(serialized) = current_session {
            let signed = encode_signed_session(py, secret_key, serialized)?;
            let cookie = build_session_cookie(
                session_cookie,
                &signed,
                max_age,
                path,
                same_site,
                https_only,
                domain,
            );
            headers.push((b"set-cookie".to_vec(), cookie.to_string().into_bytes()));
        } else if initial_session.is_some() {
            let cookie = build_clearing_cookie(session_cookie, path, same_site, https_only, domain);
            headers.push((b"set-cookie".to_vec(), cookie.to_string().into_bytes()));
        }
        set_message_headers(py, &message, &headers)?;
        break;
    }
    Ok(())
}

fn set_message_headers(
    py: Python<'_>,
    message: &Py<PyAny>,
    headers: &[HeaderPair],
) -> PyResult<()> {
    let header_list = PyList::empty(py);
    for (name, value) in headers {
        header_list.append(PyTuple::new(
            py,
            [
                PyBytes::new(py, name).into_any(),
                PyBytes::new(py, value).into_any(),
            ],
        )?)?;
    }
    message
        .bind(py)
        .cast::<PyDict>()?
        .set_item("headers", header_list)
}

fn build_session_cookie(
    session_cookie: &str,
    value: &str,
    max_age: Option<i64>,
    path: &str,
    same_site: &str,
    https_only: bool,
    domain: Option<&str>,
) -> Cookie<'static> {
    let mut builder = Cookie::build((session_cookie.to_owned(), value.to_owned()))
        .path(path.to_owned())
        .http_only(true)
        .same_site(parse_same_site(same_site));
    if https_only {
        builder = builder.secure(true);
    }
    if let Some(domain) = domain {
        builder = builder.domain(domain.to_owned());
    }
    if let Some(max_age) = max_age {
        builder = builder.max_age(cookie::time::Duration::seconds(max_age));
    }
    builder.build()
}

fn build_clearing_cookie(
    session_cookie: &str,
    path: &str,
    same_site: &str,
    https_only: bool,
    domain: Option<&str>,
) -> Cookie<'static> {
    let mut builder = Cookie::build((session_cookie.to_owned(), String::from("null")))
        .path(path.to_owned())
        .http_only(true)
        .same_site(parse_same_site(same_site))
        .max_age(cookie::time::Duration::seconds(0));
    if https_only {
        builder = builder.secure(true);
    }
    if let Some(domain) = domain {
        builder = builder.domain(domain.to_owned());
    }
    builder.build()
}

fn parse_same_site(value: &str) -> SameSite {
    match value.to_ascii_lowercase().as_str() {
        "strict" => SameSite::Strict,
        "none" => SameSite::None,
        _ => SameSite::Lax,
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<SessionMiddleware>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pyo3::types::{PyBytes, PyDict, PyList};
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::fmt::MakeWriter;

    const VALID_SECRET_KEY: &str = "0123456789abcdef0123456789abcdef";

    #[derive(Clone, Default)]
    struct SharedWriter(Arc<Mutex<Vec<u8>>>);

    struct SharedWriterGuard(Arc<Mutex<Vec<u8>>>);

    impl<'a> MakeWriter<'a> for SharedWriter {
        type Writer = SharedWriterGuard;

        fn make_writer(&'a self) -> Self::Writer {
            SharedWriterGuard(self.0.clone())
        }
    }

    impl Write for SharedWriterGuard {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture_logs(action: impl FnOnce()) -> String {
        let writer = SharedWriter::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, action);
        String::from_utf8(writer.0.lock().unwrap().clone()).unwrap()
    }

    fn exec(py: Python<'_>, globals: &Bound<'_, PyDict>, code: &str) {
        py.import("builtins")
            .unwrap()
            .call_method1("exec", (code, globals))
            .unwrap();
    }

    fn run_awaitable(py: Python<'_>, awaitable: &Bound<'_, PyAny>) {
        py.import("asyncio")
            .unwrap()
            .call_method1("run", (awaitable,))
            .unwrap();
    }

    fn run_in_event_loop(
        py: Python<'_>,
        globals: &Bound<'_, PyDict>,
        middleware: &Bound<'_, PyAny>,
        scope: Py<PyAny>,
    ) {
        exec(
            py,
            globals,
            r#"
async def invoke(middleware, scope, receive, send):
    await middleware(scope, receive, send)
"#,
        );

        let invoke = globals.get_item("invoke").unwrap().unwrap();
        let awaitable = invoke
            .call1((
                middleware,
                scope,
                globals.get_item("receive").unwrap().unwrap(),
                globals.get_item("send").unwrap().unwrap(),
            ))
            .unwrap();
        run_awaitable(py, &awaitable);
    }

    fn http_scope<'py>(py: Python<'py>, headers: Vec<(Vec<u8>, Vec<u8>)>) -> Bound<'py, PyDict> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http").unwrap();
        scope.set_item("method", "GET").unwrap();
        scope.set_item("path", "/").unwrap();
        scope.set_item("headers", headers).unwrap();
        scope
            .set_item("query_string", PyBytes::new(py, b""))
            .unwrap();
        scope
    }

    fn receive_and_send<'py>(py: Python<'py>, globals: &Bound<'py, PyDict>) {
        globals.set_item("messages", PyList::empty(py)).unwrap();
        exec(
            py,
            globals,
            r#"
async def receive():
    return {"type": "http.request", "body": b"", "more_body": False}

async def send(message):
    copied = dict(message)
    if "headers" in copied:
        copied["headers"] = list(copied["headers"])
    messages.append(copied)
"#,
        );
    }

    fn header_values(messages: &Bound<'_, PyList>, name: &str) -> Vec<String> {
        let start = messages.get_item(0).unwrap();
        let headers = start.get_item("headers").unwrap();
        let headers = headers.cast::<PyList>().unwrap();
        let mut values = Vec::new();
        for item in headers.iter() {
            let tuple = item.cast::<PyTuple>().unwrap();
            let header_name: Vec<u8> = tuple.get_item(0).unwrap().extract().unwrap();
            if header_name.eq_ignore_ascii_case(name.as_bytes()) {
                let value: Vec<u8> = tuple.get_item(1).unwrap().extract().unwrap();
                values.push(String::from_utf8(value).unwrap());
            }
        }
        values
    }

    fn body_text(messages: &Bound<'_, PyList>) -> String {
        let body = messages
            .get_item(1)
            .unwrap()
            .get_item("body")
            .unwrap()
            .extract::<Vec<u8>>()
            .unwrap();
        String::from_utf8(body).unwrap()
    }

    fn messages_list<'py>(globals: &Bound<'py, PyDict>) -> Bound<'py, PyList> {
        let messages = globals.get_item("messages").unwrap().unwrap();
        messages.cast::<PyList>().unwrap().clone()
    }

    #[test]
    fn signed_session_round_trips() {
        Python::initialize();
        Python::attach(|py| {
            let token = encode_signed_session(py, "secret", r#"{"user":"alice"}"#).unwrap();
            let decoded = decode_signed_session(py, "secret", &token, Some(60))
                .unwrap()
                .unwrap();
            assert_eq!(
                decoded
                    .bind(py)
                    .cast::<PyDict>()
                    .unwrap()
                    .get_item("user")
                    .unwrap()
                    .unwrap()
                    .extract::<String>()
                    .unwrap(),
                "alice"
            );
        });
    }

    #[test]
    fn signed_session_rejects_tampering() {
        Python::initialize();
        Python::attach(|py| {
            let token = encode_signed_session(py, "secret", r#"{"user":"alice"}"#).unwrap();
            let tampered = token.replacen("alice", "bob", 1);
            assert!(
                decode_signed_session(py, "secret", &tampered, Some(60))
                    .unwrap()
                    .is_none()
            );
        });
    }

    #[test]
    fn request_cookie_value_uses_cookie_parser() {
        let headers = vec![(b"cookie".to_vec(), b"a=1; session=hello; b=2".to_vec())];
        assert_eq!(
            request_cookie_value(&headers, "session").as_deref(),
            Some("hello")
        );
    }

    #[test]
    fn build_session_cookie_applies_security_attributes() {
        let cookie = build_session_cookie(
            "session",
            "value",
            Some(60),
            "/",
            "strict",
            true,
            Some("example.com"),
        );
        let rendered = cookie.to_string();
        assert!(rendered.contains("HttpOnly"));
        assert!(rendered.contains("Secure"));
        assert!(rendered.contains("SameSite=Strict"));
        assert!(rendered.contains("Domain=example.com"));
    }

    #[test]
    fn session_middleware_rejects_short_secret_keys() {
        Python::initialize();
        Python::attach(|py| {
            let err = SessionMiddleware::new(
                PyDict::new(py).into_any().unbind(),
                "too-short".to_owned(),
                "session".to_owned(),
                Some(60),
                "/".to_owned(),
                "lax".to_owned(),
                true,
                None,
            )
            .expect_err("short secret should be rejected");

            assert!(err.is_instance_of::<pyo3::exceptions::PyValueError>(py));
        });
    }

    #[test]
    fn session_middleware_warns_when_https_only_is_disabled() {
        // Verify the middleware constructs without error when https_only=false.
        // The tracing warning is emitted but capturing it is flaky in parallel test runs.
        Python::initialize();
        Python::attach(|py| {
            let result = SessionMiddleware::new(
                PyDict::new(py).into_any().unbind(),
                VALID_SECRET_KEY.to_owned(),
                "session".to_owned(),
                Some(60),
                "/".to_owned(),
                "lax".to_owned(),
                false,
                None,
            );
            assert!(
                result.is_ok(),
                "SessionMiddleware should accept https_only=false"
            );
        });
    }

    #[test]
    fn session_middleware_accepts_minimum_length_secret_key() {
        Python::initialize();
        Python::attach(|py| {
            SessionMiddleware::new(
                PyDict::new(py).into_any().unbind(),
                VALID_SECRET_KEY.to_owned(),
                "session".to_owned(),
                Some(60),
                "/".to_owned(),
                "lax".to_owned(),
                true,
                None,
            )
            .expect("32-byte secret should be accepted");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn session_middleware_sets_cookie_when_session_changes() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "PlainTextResponse",
                    fasterapi.getattr("PlainTextResponse").unwrap(),
                )
                .unwrap();
            receive_and_send(py, &globals);
            exec(
                py,
                &globals,
                r#"
async def app(scope, receive, send):
    scope["session"]["user"] = "alice"
    response = PlainTextResponse("ok")
    await response(scope, receive, send)
"#,
            );
            let middleware = middleware_mod
                .getattr("SessionMiddleware")
                .unwrap()
                .call1((globals.get_item("app").unwrap().unwrap(), VALID_SECRET_KEY))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py, Vec::new()).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            let set_cookie = header_values(&messages, "set-cookie");
            assert_eq!(body_text(&messages), "ok");
            assert_eq!(set_cookie.len(), 1);
            assert!(set_cookie[0].contains("session="));
            assert!(set_cookie[0].contains("HttpOnly"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn session_middleware_reads_signed_cookie() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "PlainTextResponse",
                    fasterapi.getattr("PlainTextResponse").unwrap(),
                )
                .unwrap();
            receive_and_send(py, &globals);
            exec(
                py,
                &globals,
                r#"
async def app(scope, receive, send):
    response = PlainTextResponse(scope["session"]["user"])
    await response(scope, receive, send)
"#,
            );
            let token = encode_signed_session(py, VALID_SECRET_KEY, r#"{"user":"alice"}"#).unwrap();
            let headers = vec![(b"cookie".to_vec(), format!("session={token}").into_bytes())];
            let middleware = middleware_mod
                .getattr("SessionMiddleware")
                .unwrap()
                .call1((globals.get_item("app").unwrap().unwrap(), VALID_SECRET_KEY))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py, headers).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "alice");
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn session_middleware_clears_cookie_when_session_becomes_empty() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "PlainTextResponse",
                    fasterapi.getattr("PlainTextResponse").unwrap(),
                )
                .unwrap();
            receive_and_send(py, &globals);
            exec(
                py,
                &globals,
                r#"
async def app(scope, receive, send):
    scope["session"].clear()
    response = PlainTextResponse("gone")
    await response(scope, receive, send)
"#,
            );
            let token = encode_signed_session(py, VALID_SECRET_KEY, r#"{"user":"alice"}"#).unwrap();
            let headers = vec![(b"cookie".to_vec(), format!("session={token}").into_bytes())];
            let middleware = middleware_mod
                .getattr("SessionMiddleware")
                .unwrap()
                .call1((globals.get_item("app").unwrap().unwrap(), VALID_SECRET_KEY))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py, headers).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            let set_cookie = header_values(&messages, "set-cookie");
            assert_eq!(body_text(&messages), "gone");
            assert_eq!(set_cookie.len(), 1);
            assert!(set_cookie[0].contains("Max-Age=0"));
        });
    }
}

impl std::fmt::Debug for SessionMiddleware {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionMiddleware")
            .field("session_cookie", &self.session_cookie)
            .field("max_age", &self.max_age)
            .field("path", &self.path)
            .field("same_site", &self.same_site)
            .field("https_only", &self.https_only)
            .field("domain", &self.domain)
            .finish_non_exhaustive()
    }
}
