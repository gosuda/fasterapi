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
    m.add_function(wrap_pyfunction!(get_swagger_ui_html, m)?)?;
    m.add_function(wrap_pyfunction!(get_redoc_html, m)?)?;
    m.add_function(wrap_pyfunction!(get_swagger_ui_oauth2_redirect_html, m)?)?;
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
}
