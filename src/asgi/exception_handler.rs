use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule, PyTuple};

use crate::exceptions::HTTPException;
use crate::server::await_python_awaitable;
#[cfg(test)]
use crate::server::run_in_event_loop;

async fn await_python(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    await_python_awaitable(awaitable).await
}

fn maybe_awaitable(py: Python<'_>, result: Bound<'_, PyAny>) -> PyResult<Option<Py<PyAny>>> {
    let inspect = py.import("inspect")?;
    let is_awaitable: bool = inspect.call_method1("isawaitable", (&result,))?.extract()?;
    if is_awaitable {
        Ok(Some(result.unbind()))
    } else {
        Ok(None)
    }
}

async fn call_python_callable2(
    callable: Py<PyAny>,
    arg1: Py<PyAny>,
    arg2: Py<PyAny>,
) -> PyResult<Py<PyAny>> {
    let (result, awaitable) = Python::attach(|py| -> PyResult<(Py<PyAny>, Option<Py<PyAny>>)> {
        let result = callable.bind(py).call1((arg1.bind(py), arg2.bind(py)))?;
        let awaitable = maybe_awaitable(py, result.clone())?;
        Ok((result.unbind(), awaitable))
    })?;
    if let Some(awaitable) = awaitable {
        await_python(awaitable).await
    } else {
        Ok(result)
    }
}

async fn call_asgi_app(
    app: &Py<PyAny>,
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(app
            .bind(py)
            .call1((scope.bind(py), receive.bind(py), send.bind(py)))?
            .unbind())
    })?;
    let _ = await_python(awaitable).await?;
    Ok(())
}

async fn call_asgi_response(
    response: Py<PyAny>,
    scope: Py<PyAny>,
    receive: Py<PyAny>,
    send: Py<PyAny>,
) -> PyResult<()> {
    let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
        Ok(response
            .bind(py)
            .call1((scope.bind(py), receive.bind(py), send.bind(py)))?
            .unbind())
    })?;
    let _ = await_python(awaitable).await?;
    Ok(())
}

fn handler_dicts_from_conn(py: Python<'_>, conn: &Py<PyAny>) -> PyResult<(Py<PyDict>, Py<PyDict>)> {
    let scope_obj = conn.bind(py).getattr("scope")?;
    let scope = scope_obj.cast::<PyDict>()?;
    let Some(handlers) = scope.get_item("starlette.exception_handlers")? else {
        return Ok((PyDict::new(py).unbind(), PyDict::new(py).unbind()));
    };
    let handlers = handlers.cast::<PyTuple>()?;
    Ok((
        handlers.get_item(0)?.cast::<PyDict>()?.clone().unbind(),
        handlers.get_item(1)?.cast::<PyDict>()?.clone().unbind(),
    ))
}

#[pyclass]
struct ResponseStartedSender {
    inner: Py<PyAny>,
    started: Arc<AtomicBool>,
}

#[pymethods]
impl ResponseStartedSender {
    fn __call__<'py>(&self, py: Python<'py>, message: Py<PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let inner = self.inner.clone_ref(py);
        let started = Arc::clone(&self.started);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let is_start = Python::attach(|py| -> PyResult<bool> {
                Ok(message
                    .bind(py)
                    .cast::<PyDict>()?
                    .get_item("type")?
                    .and_then(|value| value.extract::<String>().ok())
                    .as_deref()
                    == Some("http.response.start"))
            })?;
            if is_start {
                started.store(true, Ordering::SeqCst);
            }
            let awaitable = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(inner.bind(py).call1((message.bind(py),))?.unbind())
            })?;
            let _ = await_python(awaitable).await?;
            Python::attach(|py| Ok(py.None()))
        })
    }
}

#[pyclass]
struct ExceptionHandlingWrapper {
    app: Py<PyAny>,
    conn: Py<PyAny>,
    exception_handlers: Py<PyDict>,
    status_handlers: Py<PyDict>,
}

fn lookup_status_handler(
    py: Python<'_>,
    status_handlers: &Bound<'_, PyDict>,
    err: &PyErr,
) -> PyResult<Option<Py<PyAny>>> {
    if !err.is_instance_of::<HTTPException>(py) {
        return Ok(None);
    }
    let status_code: u16 = err.value(py).getattr("status_code")?.extract()?;
    Ok(status_handlers.get_item(status_code)?.map(Bound::unbind))
}

#[pymethods]
impl ExceptionHandlingWrapper {
    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let conn = self.conn.clone_ref(py);
        let exception_handlers = self.exception_handlers.clone_ref(py);
        let status_handlers = self.status_handlers.clone_ref(py);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let response_started = Arc::new(AtomicBool::new(false));
            let sender = Python::attach(|py| -> PyResult<Py<PyAny>> {
                Ok(Py::new(
                    py,
                    ResponseStartedSender {
                        inner: send.clone_ref(py),
                        started: Arc::clone(&response_started),
                    },
                )?
                .into_any())
            })?;

            let scope_for_app = Python::attach(|py| scope.clone_ref(py));
            let receive_for_app = Python::attach(|py| receive.clone_ref(py));
            let sender_for_app = Python::attach(|py| sender.clone_ref(py));

            let result: PyResult<()> =
                match call_asgi_app(&app, scope_for_app, receive_for_app, sender_for_app).await {
                    Ok(()) => Ok(()),
                    Err(err) => {
                        let handler = Python::attach(|py| -> PyResult<Option<Py<PyAny>>> {
                            if let Some(handler) =
                                lookup_status_handler(py, status_handlers.bind(py), &err)?
                            {
                                return Ok(Some(handler));
                            }
                            lookup_exception_handler(py, exception_handlers.bind(py), err.value(py))
                        })?;
                        let Some(handler) = handler else {
                            return Err(err);
                        };
                        if response_started.load(Ordering::SeqCst) {
                            return Err(PyRuntimeError::new_err(
                                "Caught handled exception, but response already started.",
                            ));
                        }
                        let conn_arg = Python::attach(|py| conn.clone_ref(py));
                        let exc_arg = Python::attach(|py| err.value(py).clone().unbind());
                        let response =
                            call_python_callable2(handler, conn_arg, exc_arg.into()).await?;
                        let is_none = Python::attach(|py| response.bind(py).is_none());
                        if !is_none {
                            let scope_for_response = Python::attach(|py| scope.clone_ref(py));
                            let receive_for_response = Python::attach(|py| receive.clone_ref(py));
                            let sender_for_response = Python::attach(|py| sender.clone_ref(py));
                            call_asgi_response(
                                response,
                                scope_for_response,
                                receive_for_response,
                                sender_for_response,
                            )
                            .await?;
                        }
                        Ok(())
                    }
                };
            result?;
            Python::attach(|py| Ok(py.None()))
        })
    }
}

#[pyfunction]
fn wrap_app_handling_exceptions(
    py: Python<'_>,
    app: Py<PyAny>,
    conn: Py<PyAny>,
) -> PyResult<Bound<'_, PyAny>> {
    let (exception_handlers, status_handlers) = handler_dicts_from_conn(py, &conn)?;
    Ok(Py::new(
        py,
        ExceptionHandlingWrapper {
            app,
            conn,
            exception_handlers,
            status_handlers,
        },
    )?
    .into_bound(py)
    .into_any())
}

#[pyfunction]
fn lookup_exception_handler(
    _py: Python<'_>,
    exc_handlers: &Bound<'_, PyDict>,
    exc: &Bound<'_, PyAny>,
) -> PyResult<Option<Py<PyAny>>> {
    let mro = exc.get_type().getattr("__mro__")?;
    for cls in mro.try_iter()? {
        let cls = cls?;
        if let Some(handler) = exc_handlers.get_item(&cls)? {
            return Ok(Some(handler.unbind()));
        }
    }
    Ok(None)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(wrap_app_handling_exceptions, m)?)?;
    m.add_function(wrap_pyfunction!(lookup_exception_handler, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::*;
    use crate::asgi::response;
    use crate::exceptions;

    fn module_from_code<'py>(
        py: Python<'py>,
        name: &str,
        code: &str,
    ) -> PyResult<Bound<'py, PyModule>> {
        let code = CString::new(code).expect("test code must not contain NUL bytes");
        let filename =
            CString::new(format!("{name}.py")).expect("filename must not contain NUL bytes");
        let name = CString::new(name).expect("module name must not contain NUL bytes");
        PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
    }

    fn run_wrapper(
        py: Python<'_>,
        wrapper: Py<PyAny>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Py<PyAny>> {
        let args = PyTuple::new(py, [scope, receive, send])?;
        run_in_event_loop(py, wrapper.bind(py).clone(), args, PyDict::new(py))
    }

    fn http_scope(py: Python<'_>) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http")?;
        scope.set_item("method", "GET")?;
        scope.set_item("path", "/")?;
        scope.set_item("headers", Vec::<(Vec<u8>, Vec<u8>)>::new())?;
        Ok(scope.into_any().unbind())
    }

    #[test]
    fn lookup_exception_handler_finds_parent_handler() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let module = module_from_code(
                py,
                "lookup_parent",
                "class ParentError(Exception):\n    pass\nclass ChildError(ParentError):\n    pass\n",
            )?;
            let handlers = PyDict::new(py);
            let sentinel = py.eval(CString::new("object()")?.as_c_str(), None, None)?;
            handlers.set_item(module.getattr("ParentError")?, &sentinel)?;
            let exc = module.getattr("ChildError")?.call0()?;
            let found = lookup_exception_handler(py, &handlers, &exc)?.expect("handler");
            assert!(found.bind(py).is(&sentinel));
            Ok(())
        })
    }

    #[test]
    fn lookup_exception_handler_prefers_exact_match() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let module = module_from_code(
                py,
                "lookup_exact",
                "class ParentError(Exception):\n    pass\nclass ChildError(ParentError):\n    pass\n",
            )?;
            let handlers = PyDict::new(py);
            let parent = py.eval(CString::new("object()")?.as_c_str(), None, None)?;
            let child = py.eval(CString::new("object()")?.as_c_str(), None, None)?;
            handlers.set_item(module.getattr("ParentError")?, &parent)?;
            handlers.set_item(module.getattr("ChildError")?, &child)?;
            let exc = module.getattr("ChildError")?.call0()?;
            let found = lookup_exception_handler(py, &handlers, &exc)?.expect("handler");
            assert!(found.bind(py).is(&child));
            Ok(())
        })
    }

    #[test]
    fn lookup_exception_handler_returns_none_for_missing_handler() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let module =
                module_from_code(py, "lookup_missing", "class Boom(Exception):\n    pass\n")?;
            let handlers = PyDict::new(py);
            let exc = module.getattr("Boom")?.call0()?;
            assert!(lookup_exception_handler(py, &handlers, &exc)?.is_none());
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    #[cfg(feature = "testing")]
    async fn wrapper_uses_status_handler_for_http_exception() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "status_wrapper", "")?;
            response::register(&module)?;
            exceptions::register(&module)?;
            register(&module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "messages = []\nasync def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    messages.append(dict(message))\nasync def app(scope, receive, send):\n    raise HTTPException(404, 'missing')\nasync def not_found(conn, exc):\n    return PlainTextResponse('handled', status_code=404)\nconn = type('Conn', (), {'scope': {'starlette.exception_handlers': ({}, {404: not_found})}})()\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let wrapper = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(wrap_app_handling_exceptions(
                py,
                module.bind(py).getattr("app")?.unbind(),
                module.bind(py).getattr("conn")?.unbind(),
            )?
            .unbind())
        })?;
        Python::attach(|py| -> PyResult<()> {
            run_wrapper(
                py,
                wrapper.clone_ref(py),
                http_scope(py)?,
                module.bind(py).getattr("receive")?.unbind(),
                module.bind(py).getattr("send")?.unbind(),
            )?;
            Ok(())
        })?;
        Python::attach(|py| -> PyResult<()> {
            let messages = module.bind(py).getattr("messages")?;
            assert_eq!(
                messages.get_item(0)?.get_item("status")?.extract::<u16>()?,
                404
            );
            assert_eq!(
                messages
                    .get_item(1)?
                    .get_item("body")?
                    .extract::<Vec<u8>>()?,
                b"handled"
            );
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    #[cfg(feature = "testing")]
    async fn wrapper_reraises_unhandled_exception() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "reraises_unhandled", "")?;
            register(&module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "async def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    pass\nasync def app(scope, receive, send):\n    raise ValueError('boom')\nconn = type('Conn', (), {'scope': {}})()\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let wrapper = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(wrap_app_handling_exceptions(
                py,
                module.bind(py).getattr("app")?.unbind(),
                module.bind(py).getattr("conn")?.unbind(),
            )?
            .unbind())
        })?;
        let err = Python::attach(|py| -> PyResult<Py<PyAny>> {
            run_wrapper(
                py,
                wrapper.clone_ref(py),
                http_scope(py)?,
                module.bind(py).getattr("receive")?.unbind(),
                module.bind(py).getattr("send")?.unbind(),
            )
        })
        .expect_err("expected ValueError");
        Python::attach(|py| {
            assert!(err.is_instance_of::<pyo3::exceptions::PyValueError>(py));
            Ok(())
        })
    }

    #[tokio::test(flavor = "current_thread")]
    #[cfg(feature = "testing")]
    async fn wrapper_errors_if_response_already_started() -> PyResult<()> {
        Python::initialize();
        let module = Python::attach(|py| -> PyResult<Py<PyModule>> {
            let module = module_from_code(py, "started_response", "")?;
            response::register(&module)?;
            exceptions::register(&module)?;
            register(&module)?;
            py.import("builtins")?.call_method1(
                "exec",
                (
                    "async def receive():\n    return {'type': 'http.request', 'body': b'', 'more_body': False}\nasync def send(message):\n    pass\nasync def app(scope, receive, send):\n    await send({'type': 'http.response.start', 'status': 200, 'headers': []})\n    raise HTTPException(404, 'missing')\nasync def not_found(conn, exc):\n    return PlainTextResponse('handled', status_code=404)\nconn = type('Conn', (), {'scope': {'starlette.exception_handlers': ({}, {404: not_found})}})()\n",
                    module.dict(),
                ),
            )?;
            Ok(module.unbind())
        })?;
        let wrapper = Python::attach(|py| -> PyResult<Py<PyAny>> {
            Ok(wrap_app_handling_exceptions(
                py,
                module.bind(py).getattr("app")?.unbind(),
                module.bind(py).getattr("conn")?.unbind(),
            )?
            .unbind())
        })?;
        let err = Python::attach(|py| -> PyResult<Py<PyAny>> {
            run_wrapper(
                py,
                wrapper.clone_ref(py),
                http_scope(py)?,
                module.bind(py).getattr("receive")?.unbind(),
                module.bind(py).getattr("send")?.unbind(),
            )
        })
        .expect_err("expected runtime error");
        Python::attach(|py| {
            assert!(err.is_instance_of::<PyRuntimeError>(py));
            Ok(())
        })
    }
}
