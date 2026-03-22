use super::{
    call_asgi_app, make_message_collector, message_body, message_headers, message_status,
    message_type, messages_to_vec, scope_type,
};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyModule};

#[pyclass]
struct CallNextFn {
    app: Py<PyAny>,
}

#[pymethods]
impl CallNextFn {
    fn __call__<'py>(&self, py: Python<'py>, request: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let (scope, receive) = Python::attach(|py| -> PyResult<(Py<PyAny>, Py<PyAny>)> {
                let request = request.bind(py);
                Ok((
                    request.getattr("scope")?.unbind(),
                    request.getattr("receive")?.unbind(),
                ))
            })?;
            let (capture_send, messages) = Python::attach(make_message_collector)?;
            call_asgi_app(&app, scope, receive, capture_send).await?;
            Python::attach(|py| build_response_from_messages(py, &messages))
        })
    }
}

#[pyclass(subclass)]
pub struct BaseHTTPMiddleware {
    app: Py<PyAny>,
    dispatch: Option<Py<PyAny>>,
}

#[pymethods]
impl BaseHTTPMiddleware {
    #[new]
    #[pyo3(signature = (app, dispatch=None))]
    fn new(app: Py<PyAny>, dispatch: Option<Py<PyAny>>) -> Self {
        Self { app, dispatch }
    }

    fn __call__<'py>(
        slf: Bound<'py, Self>,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let slf_obj = slf.as_any().clone().unbind();
        let this = slf.borrow();
        let app = this.app.clone_ref(py);
        let dispatch = this.dispatch.as_ref().map(|value| value.clone_ref(py));
        drop(this);

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if Python::attach(|py| scope_type(py, &scope))?.as_str() != "http" {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let request = Python::attach(|py| -> PyResult<Py<PyAny>> {
                let module = py.import("_fasterapi")?;
                let request_cls = module.getattr("Request")?;
                Ok(request_cls
                    .call1((scope.clone_ref(py), receive.clone_ref(py)))?
                    .unbind())
            })?;
            let call_next = Python::attach(|py| {
                Py::new(
                    py,
                    CallNextFn {
                        app: app.clone_ref(py),
                    },
                )
                .map(Py::into_any)
            })?;
            let dispatch_callable = Python::attach(|py| -> PyResult<Py<PyAny>> {
                if let Some(dispatch) = &dispatch {
                    Ok(dispatch.clone_ref(py))
                } else {
                    Ok(slf_obj.bind(py).getattr("dispatch")?.unbind())
                }
            })?;
            let dispatch_result = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(dispatch_callable
                    .bind(py)
                    .call1((request.bind(py), call_next.bind(py)))?
                    .unbind())
            })?;
            let response = await_python_value(dispatch_result).await?;
            let future = Python::attach(|py| {
                let awaitable = response.bind(py).call1((
                    scope.clone_ref(py),
                    receive.clone_ref(py),
                    send.bind(py),
                ))?;
                pyo3_async_runtimes::tokio::into_future(awaitable)
            })?;
            future.await.map(|_| ())
        })
    }

    fn dispatch<'py>(
        &self,
        _py: Python<'py>,
        _request: Py<PyAny>,
        _call_next: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        Err(PyRuntimeError::new_err(
            "BaseHTTPMiddleware dispatch must be overridden",
        ))
    }
}

async fn await_python_value(result: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let is_awaitable = Python::attach(|py| -> PyResult<bool> {
        let inspect = py.import("inspect")?;
        inspect
            .call_method1("isawaitable", (&result.bind(py),))?
            .extract()
    })?;
    if is_awaitable {
        let future =
            Python::attach(|py| pyo3_async_runtimes::tokio::into_future(result.bind(py).clone()))?;
        future.await
    } else {
        Ok(result)
    }
}

fn build_response_from_messages(py: Python<'_>, messages: &Py<PyList>) -> PyResult<Py<PyAny>> {
    let captured = messages_to_vec(py, messages)?;
    let Some(first) = captured.first() else {
        return Err(PyRuntimeError::new_err("No response returned."));
    };
    if message_type(py, first)? != "http.response.start" {
        return Err(PyRuntimeError::new_err(
            "Expected http.response.start from downstream app",
        ));
    }

    let status = message_status(py, first)?;
    let headers = message_headers(py, first)?;
    let mut body = Vec::new();
    for message in captured.iter().skip(1) {
        match message_type(py, message)?.as_str() {
            "http.response.body" => body.extend_from_slice(&message_body(py, message)?),
            other => {
                return Err(PyRuntimeError::new_err(format!(
                    "Unexpected ASGI message from downstream app: {other}",
                )));
            }
        }
    }

    let module = py.import("_fasterapi")?;
    let response_cls = module.getattr("Response")?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("status_code", status)?;
    kwargs.set_item("headers", header_dict(py, &headers)?)?;
    response_cls
        .call((PyBytes::new(py, &body),), Some(&kwargs))
        .map(Bound::unbind)
}

fn header_dict<'py>(
    py: Python<'py>,
    headers: &[(Vec<u8>, Vec<u8>)],
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (name, value) in headers {
        dict.set_item(
            String::from_utf8_lossy(name).as_ref(),
            String::from_utf8_lossy(value).as_ref(),
        )?;
    }
    Ok(dict)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<BaseHTTPMiddleware>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::{PyBytes, PyDict, PyList};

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
            r"
async def invoke(middleware, scope, receive, send):
    await middleware(scope, receive, send)
",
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

    fn http_scope(py: Python<'_>) -> Bound<'_, PyDict> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http").unwrap();
        scope.set_item("method", "GET").unwrap();
        scope.set_item("path", "/").unwrap();
        scope
            .set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())
            .unwrap();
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

    fn body_text(messages: &Bound<'_, PyList>) -> String {
        let body_message = messages.get_item(1).unwrap();
        let body = body_message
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
    fn base_http_middleware_passes_through_non_http_scopes() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "BaseHTTPMiddleware",
                    middleware_mod.getattr("BaseHTTPMiddleware").unwrap(),
                )
                .unwrap();
            globals.set_item("messages", PyList::empty(py)).unwrap();
            exec(
                py,
                &globals,
                r#"
async def app(scope, receive, send):
    messages.append(scope["type"])
"#,
            );
            let middleware = middleware_mod
                .getattr("BaseHTTPMiddleware")
                .unwrap()
                .call1((globals.get_item("app").unwrap().unwrap(),))
                .unwrap();
            let scope = PyDict::new(py);
            scope.set_item("type", "lifespan").unwrap();
            globals
                .set_item("receive", globals.get_item("app").unwrap().unwrap())
                .unwrap();
            globals
                .set_item("send", globals.get_item("app").unwrap().unwrap())
                .unwrap();
            run_in_event_loop(py, &globals, &middleware, scope.into_any().unbind());
            let messages = messages_list(&globals);
            assert_eq!(
                messages.get_item(0).unwrap().extract::<String>().unwrap(),
                "lifespan"
            );
        });
    }

    #[test]
    fn base_http_middleware_uses_custom_dispatch() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "BaseHTTPMiddleware",
                    middleware_mod.getattr("BaseHTTPMiddleware").unwrap(),
                )
                .unwrap();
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
    response = PlainTextResponse("inner")
    await response(scope, receive, send)

async def dispatch(request, call_next):
    return PlainTextResponse("dispatched")
"#,
            );
            let middleware = middleware_mod
                .getattr("BaseHTTPMiddleware")
                .unwrap()
                .call1((
                    globals.get_item("app").unwrap().unwrap(),
                    globals.get_item("dispatch").unwrap().unwrap(),
                ))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "dispatched");
        });
    }

    #[test]
    fn base_http_middleware_call_next_returns_inner_response() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "BaseHTTPMiddleware",
                    middleware_mod.getattr("BaseHTTPMiddleware").unwrap(),
                )
                .unwrap();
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
    response = PlainTextResponse("inner")
    await response(scope, receive, send)

async def dispatch(request, call_next):
    return await call_next(request)
"#,
            );
            let middleware = middleware_mod
                .getattr("BaseHTTPMiddleware")
                .unwrap()
                .call1((
                    globals.get_item("app").unwrap().unwrap(),
                    globals.get_item("dispatch").unwrap().unwrap(),
                ))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "inner");
        });
    }

    #[test]
    fn base_http_middleware_subclass_dispatch_is_used() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "BaseHTTPMiddleware",
                    middleware_mod.getattr("BaseHTTPMiddleware").unwrap(),
                )
                .unwrap();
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
    response = PlainTextResponse("inner")
    await response(scope, receive, send)

class CustomMiddleware(BaseHTTPMiddleware):
    async def dispatch(self, request, call_next):
        return PlainTextResponse("subclass")
"#,
            );
            let middleware = globals
                .get_item("CustomMiddleware")
                .unwrap()
                .unwrap()
                .call1((globals.get_item("app").unwrap().unwrap(),))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            assert_eq!(body_text(&messages), "subclass");
        });
    }

    #[test]
    fn base_http_middleware_preserves_status_from_call_next() {
        Python::initialize();
        Python::attach(|py| {
            let fasterapi = py.import("_fasterapi").unwrap();
            let middleware_mod = fasterapi.getattr("middleware").unwrap();
            let globals = PyDict::new(py);
            globals
                .set_item(
                    "BaseHTTPMiddleware",
                    middleware_mod.getattr("BaseHTTPMiddleware").unwrap(),
                )
                .unwrap();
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
    response = PlainTextResponse("created", status_code=201)
    await response(scope, receive, send)

async def dispatch(request, call_next):
    return await call_next(request)
"#,
            );
            let middleware = middleware_mod
                .getattr("BaseHTTPMiddleware")
                .unwrap()
                .call1((
                    globals.get_item("app").unwrap().unwrap(),
                    globals.get_item("dispatch").unwrap().unwrap(),
                ))
                .unwrap();
            run_in_event_loop(
                py,
                &globals,
                &middleware,
                http_scope(py).into_any().unbind(),
            );
            let messages = messages_list(&globals);
            let start = messages.get_item(0).unwrap();
            assert_eq!(
                start.get_item("status").unwrap().extract::<u16>().unwrap(),
                201
            );
            assert_eq!(body_text(&messages), "created");
        });
    }
}
