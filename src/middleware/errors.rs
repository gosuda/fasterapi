use super::{
    call_asgi_app, make_message_collector, mapping_to_headers, messages_to_vec, replay_messages,
    scope_type, send_body, send_start,
};
use crate::exceptions::HTTPException;
use pyo3::prelude::*;

#[pyclass]
pub struct ServerErrorMiddleware {
    app: Py<PyAny>,
    debug: bool,
}

#[pymethods]
impl ServerErrorMiddleware {
    #[new]
    #[pyo3(signature = (app, debug=false))]
    fn new(app: Py<PyAny>, debug: bool) -> Self {
        Self { app, debug }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let debug = self.debug;

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if Python::attach(|py| scope_type(py, &scope))? != "http" {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let (capture_send, messages) = Python::attach(make_message_collector)?;
            match call_asgi_app(&app, scope, receive, capture_send).await {
                Ok(()) => {
                    let captured = Python::attach(|py| messages_to_vec(py, &messages))?;
                    replay_messages(&send, &captured).await
                }
                Err(err) => {
                    let body = if debug {
                        format_python_exception(&err)?
                    } else {
                        "Internal Server Error".to_owned()
                    };
                    let headers = plain_text_headers(body.len());
                    send_start(&send, 500, &headers).await?;
                    send_body(&send, body.as_bytes(), false).await
                }
            }
        })
    }
}

#[pyclass]
pub struct ExceptionMiddleware {
    app: Py<PyAny>,
}

#[pymethods]
impl ExceptionMiddleware {
    #[new]
    #[pyo3(signature = (app))]
    fn new(app: Py<PyAny>) -> Self {
        Self { app }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if Python::attach(|py| scope_type(py, &scope))? != "http" {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let (capture_send, messages) = Python::attach(make_message_collector)?;
            match call_asgi_app(&app, scope, receive, capture_send).await {
                Ok(()) => {
                    let captured = Python::attach(|py| messages_to_vec(py, &messages))?;
                    replay_messages(&send, &captured).await
                }
                Err(err) => {
                    let handled =
                        Python::attach(|py| err.matches(py, py.get_type::<HTTPException>()))?;
                    if !handled {
                        return Err(err);
                    }

                    let (status, body, mut headers) = python_http_exception(&err)?;
                    if status != 204 && status != 304 {
                        headers.extend(plain_text_headers(body.len()));
                    }
                    send_start(&send, status, &headers).await?;
                    if status != 204 && status != 304 {
                        send_body(&send, body.as_bytes(), false).await?;
                    }
                    Ok(())
                }
            }
        })
    }
}

fn plain_text_headers(body_len: usize) -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![
        (
            b"content-type".to_vec(),
            b"text/plain; charset=utf-8".to_vec(),
        ),
        (
            b"content-length".to_vec(),
            body_len.to_string().into_bytes(),
        ),
    ]
}

fn format_python_exception(err: &PyErr) -> PyResult<String> {
    Python::attach(|py| {
        let traceback = py.import("traceback")?;
        let formatted = traceback.call_method1(
            "format_exception",
            (err.get_type(py), err.value(py), err.traceback(py)),
        )?;
        formatted.call_method0("__iter__")?;
        let parts: Vec<String> = formatted.extract()?;
        Ok(parts.join(""))
    })
}

fn python_http_exception(err: &PyErr) -> PyResult<(u16, String, Vec<(Vec<u8>, Vec<u8>)>)> {
    Python::attach(|py| {
        let value = err.value(py);
        let status: u16 = value.getattr("status_code")?.extract()?;
        let detail_obj = value.getattr("detail")?;
        let body = detail_obj.str()?.to_str()?.to_owned();
        let headers = match value.getattr("headers") {
            Ok(headers) => mapping_to_headers(py, Some(&headers))?,
            Err(_) => Vec::new(),
        };
        Ok((status, body, headers))
    })
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ServerErrorMiddleware>()?;
    m.add_class::<ExceptionMiddleware>()?;
    Ok(())
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn plain_text_headers_contains_content_type() {
        let headers = plain_text_headers(42);
        let content_type = headers.iter().find(|(name, _)| name == b"content-type");
        assert!(content_type.is_some());
        assert_eq!(content_type.unwrap().1, b"text/plain; charset=utf-8");
    }

    #[test]
    fn plain_text_headers_contains_correct_content_length() {
        let headers = plain_text_headers(123);
        let content_length = headers.iter().find(|(name, _)| name == b"content-length");
        assert!(content_length.is_some());
        assert_eq!(content_length.unwrap().1, b"123");
    }

    #[test]
    fn plain_text_headers_zero_length() {
        let headers = plain_text_headers(0);
        let content_length = headers.iter().find(|(name, _)| name == b"content-length");
        assert_eq!(content_length.unwrap().1, b"0");
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::{PyBytes, PyDict, PyList};

    #[test]
    #[ignore = "requires a Python asyncio integration harness"]
    fn exception_middleware_translates_http_exception() {
        Python::initialize();
        Python::attach(|py| {
            let globals = PyDict::new(py);
            globals.set_item("messages", PyList::empty(py)).unwrap();
            globals
                .set_item("HTTPException", py.get_type::<HTTPException>())
                .unwrap();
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
    raise HTTPException(404, "missing")
"#,
                        &globals,
                    ),
                )
                .unwrap();

            let middleware =
                ExceptionMiddleware::new(globals.get_item("app").unwrap().unwrap().unbind());

            let scope = PyDict::new(py);
            scope.set_item("type", "http").unwrap();
            scope.set_item("method", "GET").unwrap();
            scope
                .set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())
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
            assert_eq!(status, 404);
            let body = messages.get_item(1).unwrap().get_item("body").unwrap();
            let body_text = body.cast::<PyBytes>().unwrap().as_bytes();
            assert_eq!(body_text, b"missing");
        });
    }
}
