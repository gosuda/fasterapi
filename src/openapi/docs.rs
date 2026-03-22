use std::fmt::Write as _;

use indexmap::IndexMap;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use serde::Serialize;

const DEFAULT_SWAGGER_JS_URL: &str =
    "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js";
const DEFAULT_SWAGGER_CSS_URL: &str =
    "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css";
const DEFAULT_SWAGGER_FAVICON_URL: &str = "https://fastapi.tiangolo.com/img/favicon.png";
const DEFAULT_REDOC_JS_URL: &str =
    "https://cdn.jsdelivr.net/npm/redoc@2/bundles/redoc.standalone.js";
const DEFAULT_REDOC_FAVICON_URL: &str = "https://fastapi.tiangolo.com/img/favicon.png";

fn html_safe_json(raw_json: &str) -> String {
    raw_json
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}

fn html_safe_json_value<T: Serialize + ?Sized>(value: &T) -> PyResult<String> {
    let raw = serde_json::to_string(value)
        .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))?;
    Ok(html_safe_json(&raw))
}

fn html_safe_json_py(py: Python<'_>, value: &Bound<'_, PyAny>) -> PyResult<String> {
    let json = py.import("json")?;
    let raw = json.call_method1("dumps", (value,))?.extract::<String>()?;
    Ok(html_safe_json(&raw))
}

fn swagger_ui_default_parameters() -> PyResult<IndexMap<String, String>> {
    let mut parameters = IndexMap::new();
    parameters.insert("dom_id".to_owned(), html_safe_json_value("#swagger-ui")?);
    parameters.insert("layout".to_owned(), html_safe_json_value("BaseLayout")?);
    parameters.insert("deepLinking".to_owned(), html_safe_json_value(&true)?);
    parameters.insert("showExtensions".to_owned(), html_safe_json_value(&true)?);
    parameters.insert(
        "showCommonExtensions".to_owned(),
        html_safe_json_value(&true)?,
    );
    Ok(parameters)
}

#[pyfunction]
#[pyo3(signature = (
    *, openapi_url, title, swagger_js_url=None, swagger_css_url=None,
    swagger_favicon_url=None, oauth2_redirect_url=None, init_oauth=None,
    swagger_ui_parameters=None
))]
pub fn get_swagger_ui_html(
    py: Python<'_>,
    openapi_url: String,
    title: String,
    swagger_js_url: Option<String>,
    swagger_css_url: Option<String>,
    swagger_favicon_url: Option<String>,
    oauth2_redirect_url: Option<String>,
    init_oauth: Option<Py<PyAny>>,
    swagger_ui_parameters: Option<Py<PyAny>>,
) -> PyResult<String> {
    let mut current_swagger_ui_parameters = swagger_ui_default_parameters()?;
    if let Some(parameters) = swagger_ui_parameters {
        let parameters = parameters.bind(py).cast::<PyDict>()?;
        for (key, value) in parameters.iter() {
            current_swagger_ui_parameters
                .insert(key.extract::<String>()?, html_safe_json_py(py, &value)?);
        }
    }

    let swagger_js_url = swagger_js_url.unwrap_or_else(|| DEFAULT_SWAGGER_JS_URL.to_owned());
    let swagger_css_url = swagger_css_url.unwrap_or_else(|| DEFAULT_SWAGGER_CSS_URL.to_owned());
    let swagger_favicon_url =
        swagger_favicon_url.unwrap_or_else(|| DEFAULT_SWAGGER_FAVICON_URL.to_owned());

    let mut html = format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link type="text/css" rel="stylesheet" href="{swagger_css_url}">
<link rel="shortcut icon" href="{swagger_favicon_url}">
<title>{title}</title>
</head>
<body>
<div id="swagger-ui">
</div>
<script src="{swagger_js_url}"></script>
<script>
const ui = SwaggerUIBundle({{
    url: '{openapi_url}',
"#
    );

    for (key, value) in current_swagger_ui_parameters {
        let _ = writeln!(html, "{}: {},", html_safe_json_value(&key)?, value);
    }

    if let Some(oauth2_redirect_url) = oauth2_redirect_url {
        let _ = write!(
            html,
            "oauth2RedirectUrl: window.location.origin + '{oauth2_redirect_url}',"
        );
    }

    html.push_str(
        "presets: [\n        SwaggerUIBundle.presets.apis,\n        SwaggerUIBundle.SwaggerUIStandalonePreset\n        ],\n    })",
    );

    if let Some(init_oauth) = init_oauth {
        let _ = write!(
            html,
            "\n        ui.initOAuth({})\n        ",
            html_safe_json_py(py, init_oauth.bind(py))?
        );
    }

    html.push_str("\n</script>\n</body>\n</html>\n");
    Ok(html)
}

#[pyfunction]
#[pyo3(signature = (*, openapi_url, title, redoc_js_url=None, redoc_favicon_url=None, with_google_fonts=true))]
pub fn get_redoc_html(
    openapi_url: String,
    title: String,
    redoc_js_url: Option<String>,
    redoc_favicon_url: Option<String>,
    with_google_fonts: bool,
) -> PyResult<String> {
    let redoc_js_url = redoc_js_url.unwrap_or_else(|| DEFAULT_REDOC_JS_URL.to_owned());
    let redoc_favicon_url =
        redoc_favicon_url.unwrap_or_else(|| DEFAULT_REDOC_FAVICON_URL.to_owned());

    let mut html = format!(
        r#"<!DOCTYPE html>
<html>
<head>
<title>{title}</title>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1">
"#
    );

    if with_google_fonts {
        html.push_str(
            "<link href=\"https://fonts.googleapis.com/css?family=Montserrat:300,400,700|Roboto:300,400,700\" rel=\"stylesheet\">\n",
        );
    }

    let _ = write!(
        html,
        r#"<link rel="shortcut icon" href="{redoc_favicon_url}">
<style>
  body {{
    margin: 0;
    padding: 0;
  }}
</style>
</head>
<body>
<noscript>
    ReDoc requires Javascript to function. Please enable it to browse the documentation.
</noscript>
<redoc spec-url="{openapi_url}"></redoc>
<script src="{redoc_js_url}"> </script>
</body>
</html>
"#
    );

    Ok(html)
}

#[pyfunction]
pub fn get_swagger_ui_oauth2_redirect_html() -> String {
    String::from(
        r#"<!doctype html>
<html lang="en-US">
<head>
    <title>Swagger UI: OAuth2 Redirect</title>
</head>
<body>
<script>
    'use strict';
    function run () {
        var oauth2 = window.opener.swaggerUIRedirectOauth2;
        var sentState = oauth2.state;
        var redirectUrl = oauth2.redirectUrl;

        var isValid, qp, arr;

        if (/code|token|error/.test(window.location.hash)) {
            qp = window.location.hash.substring(1).replace('?', '&');
        } else {
            qp = location.search.substring(1);
        }

        arr = qp.split("&");
        arr.forEach(function (v,i,_arr) { _arr[i] = '"' + v.replace('=', '":"') + '"';});
        qp = qp ? JSON.parse('{' + arr.join() + '}',
                function (key, value) {
                    return key === '' ? value : decodeURIComponent(value);
                }
        ) : {};

        isValid = qp.state === sentState;

        if ((
          oauth2.auth.schema.get('flow') === 'accessCode' ||
          oauth2.auth.schema.get('flow') === 'authorizationCode' ||
          oauth2.auth.schema.get('flow') === 'authorization_code'
        ) && !oauth2.auth.code) {
            if (!isValid) {
                oauth2.errCb({
                    authId: oauth2.auth.name,
                    source: 'auth',
                    level: 'warning',
                    message: 'Authorization may be unsafe, passed state was changed in server. The passed state wasn\'t returned from auth server.'
                });
            }

            if (qp.code) {
                delete oauth2.state;
                oauth2.auth.code = qp.code;
                oauth2.callback({auth: oauth2.auth, redirectUrl: redirectUrl});
            } else {
                let oauthErrorMsg;
                if (qp.error) {
                    oauthErrorMsg = '['+qp.error+']: ' +
                        (qp.error_description ? qp.error_description+ '. ' : 'no accessCode received from the server. ') +
                        (qp.error_uri ? 'More info: '+qp.error_uri : '');
                }

                oauth2.errCb({
                    authId: oauth2.auth.name,
                    source: 'auth',
                    level: 'error',
                    message: oauthErrorMsg || '[Authorization failed]: no accessCode received from the server.'
                });
            }
        } else {
            oauth2.callback({auth: oauth2.auth, token: qp, isValid: isValid, redirectUrl: redirectUrl});
        }
        window.close();
    }

    if (document.readyState !== 'loading') {
        run();
    } else {
        document.addEventListener('DOMContentLoaded', function () {
            run();
        });
    }
</script>
</body>
</html>
"#,
    )
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Register raw string-returning functions.
    m.add_function(wrap_pyfunction!(get_swagger_ui_html, m)?)?;
    m.add_function(wrap_pyfunction!(get_redoc_html, m)?)?;
    m.add_function(wrap_pyfunction!(get_swagger_ui_oauth2_redirect_html, m)?)?;

    // Wrap them with HTMLResponse wrappers for FastAPI API compat.
    let py = m.py();
    let code = std::ffi::CString::new(
        "from starlette.responses import HTMLResponse\n\
         import functools\n\
         _orig_swagger = get_swagger_ui_html\n\
         _orig_redoc = get_redoc_html\n\
         _orig_oauth2 = get_swagger_ui_oauth2_redirect_html\n\
         @functools.wraps(_orig_swagger)\n\
         def get_swagger_ui_html(**kw): return HTMLResponse(_orig_swagger(**kw))\n\
         @functools.wraps(_orig_redoc)\n\
         def get_redoc_html(**kw): return HTMLResponse(_orig_redoc(**kw))\n\
         @functools.wraps(_orig_oauth2)\n\
         def get_swagger_ui_oauth2_redirect_html(): return HTMLResponse(_orig_oauth2())\n",
    )
    .expect("no NUL");
    // Run using module dict as namespace.
    let ns = pyo3::types::PyDict::new(py);
    for name in [
        "get_swagger_ui_html",
        "get_redoc_html",
        "get_swagger_ui_oauth2_redirect_html",
    ] {
        ns.set_item(name, m.getattr(name)?)?;
    }
    py.run(code.as_c_str(), Some(&ns), Some(&ns))?;
    for name in [
        "get_swagger_ui_html",
        "get_redoc_html",
        "get_swagger_ui_oauth2_redirect_html",
    ] {
        m.setattr(name, ns.get_item(name)?.expect("wrapper func"))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "testing")]
    use pyo3::types::PyDict;

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_renders_defaults_and_overrides() {
        Python::initialize();
        Python::attach(|py| {
            let params = PyDict::new(py);
            params
                .set_item("displayRequestDuration", true)
                .expect("set swagger override");

            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Example API".to_owned(),
                None,
                None,
                None,
                Some("/docs/oauth2-redirect".to_owned()),
                None,
                Some(params.into_any().unbind()),
            )
            .expect("render swagger html");

            assert!(html.contains("SwaggerUIBundle"));
            assert!(html.contains("displayRequestDuration"));
            assert!(html.contains("/docs/oauth2-redirect"));
        });
    }

    #[test]
    fn redoc_html_can_skip_google_fonts() {
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Example API".to_owned(),
            None,
            None,
            false,
        )
        .expect("render redoc html");

        assert!(html.contains("<redoc spec-url=\"/openapi.json\"></redoc>"));
        assert!(!html.contains("fonts.googleapis.com"));
    }

    // --- Pure Rust tests (no Python needed) ---

    #[test]
    fn html_safe_json_escapes_angle_brackets() {
        let result = html_safe_json("<script>alert(1)</script>");
        assert!(!result.contains('<'));
        assert!(!result.contains('>'));
        assert!(result.contains("\\u003c"));
        assert!(result.contains("\\u003e"));
    }

    #[test]
    fn html_safe_json_escapes_ampersand() {
        let result = html_safe_json("a&b");
        assert!(!result.contains('&'));
        assert!(result.contains("\\u0026"));
    }

    #[test]
    fn html_safe_json_passes_safe_content() {
        let result = html_safe_json("hello world 123");
        assert_eq!(result, "hello world 123");
    }

    #[test]
    fn html_safe_json_escapes_all_three() {
        let result = html_safe_json("<a>&b</a>");
        assert!(!result.contains('<'));
        assert!(!result.contains('>'));
        assert!(!result.contains('&'));
    }

    #[test]
    fn html_safe_json_value_serializes_and_escapes() {
        let result = html_safe_json_value(&"<b>bold</b>").unwrap();
        assert!(result.contains("\\u003c"));
        assert!(result.contains("\\u003e"));
        // Should still be valid JSON-ish (quoted string)
        assert!(result.starts_with('"'));
    }

    #[test]
    fn swagger_default_params_has_expected_keys() {
        let params = swagger_ui_default_parameters().unwrap();
        assert!(params.contains_key("dom_id"));
        assert!(params.contains_key("layout"));
        assert!(params.contains_key("deepLinking"));
        assert!(params.contains_key("showExtensions"));
        assert!(params.contains_key("showCommonExtensions"));
        assert_eq!(params.len(), 5);
    }

    #[test]
    fn redoc_html_includes_google_fonts_by_default() {
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Test API".to_owned(),
            None,
            None,
            true,
        )
        .unwrap();
        assert!(html.contains("fonts.googleapis.com"));
    }

    #[test]
    fn redoc_html_uses_custom_js_url() {
        let custom = "https://cdn.example.com/redoc.js";
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Test".to_owned(),
            Some(custom.to_owned()),
            None,
            true,
        )
        .unwrap();
        assert!(html.contains(custom));
        assert!(!html.contains(DEFAULT_REDOC_JS_URL));
    }

    #[test]
    fn redoc_html_uses_custom_favicon() {
        let custom = "https://example.com/icon.png";
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Test".to_owned(),
            None,
            Some(custom.to_owned()),
            false,
        )
        .unwrap();
        assert!(html.contains(custom));
        assert!(!html.contains(DEFAULT_REDOC_FAVICON_URL));
    }

    #[test]
    fn redoc_html_contains_spec_url_element() {
        let html = get_redoc_html(
            "/my/api.json".to_owned(),
            "My API".to_owned(),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(html.contains("<redoc spec-url=\"/my/api.json\"></redoc>"));
    }

    #[test]
    fn redoc_html_contains_title() {
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "My Fancy API".to_owned(),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(html.contains("<title>My Fancy API</title>"));
    }

    #[test]
    fn redoc_html_has_proper_html_structure() {
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Test".to_owned(),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("<html>"));
        assert!(html.contains("</html>"));
        assert!(html.contains("<body>"));
        assert!(html.contains("</body>"));
        assert!(html.contains("<noscript>"));
    }

    #[test]
    fn oauth2_redirect_html_contains_key_elements() {
        let html = get_swagger_ui_oauth2_redirect_html();
        assert!(html.contains("swaggerUIRedirectOauth2"));
        assert!(html.contains("window.close()"));
        assert!(html.contains("OAuth2 Redirect"));
    }

    #[test]
    fn oauth2_redirect_html_contains_state_validation() {
        let html = get_swagger_ui_oauth2_redirect_html();
        assert!(html.contains("isValid"));
        assert!(html.contains("sentState"));
    }

    #[test]
    fn oauth2_redirect_html_has_doctype() {
        let html = get_swagger_ui_oauth2_redirect_html();
        assert!(html.starts_with("<!doctype html>"));
    }

    #[test]
    fn html_safe_json_empty_string() {
        assert_eq!(html_safe_json(""), "");
    }

    #[test]
    fn html_safe_json_no_special_chars() {
        assert_eq!(html_safe_json("normal text 123"), "normal text 123");
    }

    #[test]
    fn html_safe_json_multiple_angle_brackets() {
        let result = html_safe_json("<a><b>");
        assert_eq!(result, "\\u003ca\\u003e\\u003cb\\u003e");
    }

    #[test]
    fn html_safe_json_value_bool() {
        let result = html_safe_json_value(&true).unwrap();
        assert_eq!(result, "true");
    }

    #[test]
    fn html_safe_json_value_number() {
        let result = html_safe_json_value(&42).unwrap();
        assert_eq!(result, "42");
    }

    #[test]
    fn html_safe_json_value_string_with_angle() {
        let result = html_safe_json_value(&"<script>").unwrap();
        assert!(result.contains("\\u003c"));
        assert!(result.contains("\\u003e"));
    }

    #[test]
    fn swagger_default_params_dom_id_is_json_escaped() {
        let params = swagger_ui_default_parameters().unwrap();
        let dom_id = params.get("dom_id").unwrap();
        // JSON serialized and escaped: "#swagger-ui" → '"#swagger-ui"'
        assert!(dom_id.contains("#swagger-ui"));
    }

    #[test]
    fn redoc_html_noscript_tag_present() {
        let html = get_redoc_html(
            "/openapi.json".to_owned(),
            "Test".to_owned(),
            None,
            None,
            false,
        )
        .unwrap();
        assert!(html.contains("<noscript>"));
    }

    // --- Python-backed tests ---

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_uses_default_cdn_urls() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(html.contains(DEFAULT_SWAGGER_JS_URL));
            assert!(html.contains(DEFAULT_SWAGGER_CSS_URL));
            assert!(html.contains(DEFAULT_SWAGGER_FAVICON_URL));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_with_custom_js_and_css_urls() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                Some("https://cdn.example.com/swagger.js".to_owned()),
                Some("https://cdn.example.com/swagger.css".to_owned()),
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(html.contains("https://cdn.example.com/swagger.js"));
            assert!(html.contains("https://cdn.example.com/swagger.css"));
            assert!(!html.contains(DEFAULT_SWAGGER_JS_URL));
            assert!(!html.contains(DEFAULT_SWAGGER_CSS_URL));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_xss_init_oauth_escapes_script_tags() {
        Python::initialize();
        Python::attach(|py| {
            let init_oauth = PyDict::new(py);
            init_oauth
                .set_item("appName", "Evil</script><script>alert(1)</script>")
                .unwrap();
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                None,
                None,
                Some(init_oauth.into_any().unbind()),
                None,
            )
            .unwrap();
            assert!(!html.contains("</script><script>"));
            assert!(html.contains("\\u003c"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_xss_parameters_escapes_html() {
        Python::initialize();
        Python::attach(|py| {
            let params = PyDict::new(py);
            params
                .set_item("customKey", "<img src=x onerror=alert(1)>")
                .unwrap();
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                None,
                None,
                None,
                Some(params.into_any().unbind()),
            )
            .unwrap();
            assert!(!html.contains("<img src=x onerror=alert(1)>"));
            assert!(html.contains("\\u003cimg"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_no_oauth2_redirect_when_none() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(!html.contains("oauth2RedirectUrl"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_with_oauth2_redirect_url() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                None,
                Some("/docs/redirect".to_owned()),
                None,
                None,
            )
            .unwrap();
            assert!(html.contains("oauth2RedirectUrl: window.location.origin + '/docs/redirect'"));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_custom_favicon() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "Test".to_owned(),
                None,
                None,
                Some("https://example.com/icon.png".to_owned()),
                None,
                None,
                None,
            )
            .unwrap();
            assert!(html.contains("https://example.com/icon.png"));
            assert!(!html.contains(DEFAULT_SWAGGER_FAVICON_URL));
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn swagger_ui_html_contains_title() {
        Python::initialize();
        Python::attach(|py| {
            let html = get_swagger_ui_html(
                py,
                "/openapi.json".to_owned(),
                "My Test API Title".to_owned(),
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(html.contains("<title>My Test API Title</title>"));
        });
    }
}
