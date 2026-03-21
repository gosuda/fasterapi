use std::sync::Arc;

use parking_lot::Mutex;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use tokio::task::JoinHandle;

use super::{
    call_asgi_app, make_async_queue_endpoints, message_type, py_none, queue_get, queue_put_nowait,
};

struct RunningLifespan {
    receive_queue: Py<PyAny>,
    send_queue: Py<PyAny>,
    task: JoinHandle<PyResult<()>>,
}

#[pyclass(skip_from_py_object)]
pub struct Lifespan {
    app: Py<PyAny>,
    state: Arc<Mutex<Py<PyAny>>>,
    running: Arc<Mutex<Option<RunningLifespan>>>,
}

impl Clone for Lifespan {
    fn clone(&self) -> Self {
        Python::attach(|py| Self {
            app: self.app.clone_ref(py),
            state: Arc::clone(&self.state),
            running: Arc::clone(&self.running),
        })
    }
}

impl Lifespan {
    pub(crate) fn new_internal(app: Py<PyAny>) -> Self {
        Self {
            app,
            state: Arc::new(Mutex::new(Python::attach(|py| {
                PyDict::new(py).into_any().unbind()
            }))),
            running: Arc::new(Mutex::new(None)),
        }
    }

    fn build_scope(py: Python<'_>, state: &Py<PyAny>) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        let asgi = PyDict::new(py);
        asgi.set_item("version", "3.0")?;
        asgi.set_item("spec_version", "2.0")?;
        scope.set_item("type", "lifespan")?;
        scope.set_item("asgi", asgi)?;
        scope.set_item("state", state.bind(py).call_method0("copy")?)?;
        Ok(scope.into_any().unbind())
    }

    fn build_event(py: Python<'_>, type_: &str) -> PyResult<Py<PyAny>> {
        let message = PyDict::new(py);
        message.set_item("type", type_)?;
        Ok(message.into_any().unbind())
    }

    pub(crate) async fn startup_inner(&self) -> PyResult<Py<PyAny>> {
        let (receive_queue, send_queue, receive, send) =
            Python::attach(make_async_queue_endpoints)?;
        let state = Python::attach(|py| self.state.lock().clone_ref(py));
        let scope = Python::attach(|py| Self::build_scope(py, &state))?;
        let startup = Python::attach(|py| Self::build_event(py, "lifespan.startup"))?;
        queue_put_nowait(&receive_queue, startup)?;

        let app = Python::attach(|py| self.app.clone_ref(py));
        let mut task = tokio::spawn(async move { call_asgi_app(&app, scope, receive, send).await });

        let message = tokio::select! {
            result = queue_get(&send_queue) => Some(result?),
            result = &mut task => {
                match result {
                    Ok(Ok(())) => None,
                    Ok(Err(err)) => return Err(err),
                    Err(err) => return Err(PyRuntimeError::new_err(err.to_string())),
                }
            }
        };

        match message {
            Some(message) => match Python::attach(|py| message_type(py, &message))?.as_str() {
                "lifespan.startup.complete" => {
                    *self.running.lock() = Some(RunningLifespan {
                        receive_queue,
                        send_queue,
                        task,
                    });
                    Ok(Python::attach(|py| self.state.lock().clone_ref(py)))
                }
                "lifespan.startup.failed" => Err(PyRuntimeError::new_err(
                    "application lifespan startup failed",
                )),
                other => Err(PyRuntimeError::new_err(format!(
                    "unexpected lifespan message during startup: {other}"
                ))),
            },
            None => Ok(Python::attach(|py| self.state.lock().clone_ref(py))),
        }
    }

    pub(crate) async fn shutdown_inner(&self) -> PyResult<()> {
        let Some(mut running) = self.running.lock().take() else {
            return Ok(());
        };

        let shutdown = Python::attach(|py| Self::build_event(py, "lifespan.shutdown"))?;
        queue_put_nowait(&running.receive_queue, shutdown)?;

        let message = tokio::select! {
            result = queue_get(&running.send_queue) => Some(result?),
            result = &mut running.task => {
                match result {
                    Ok(Ok(())) => None,
                    Ok(Err(err)) => return Err(err),
                    Err(err) => return Err(PyRuntimeError::new_err(err.to_string())),
                }
            }
        };

        if let Some(message) = message {
            match Python::attach(|py| message_type(py, &message))?.as_str() {
                "lifespan.shutdown.complete" => {}
                "lifespan.shutdown.failed" => {
                    return Err(PyRuntimeError::new_err(
                        "application lifespan shutdown failed",
                    ));
                }
                other => {
                    return Err(PyRuntimeError::new_err(format!(
                        "unexpected lifespan message during shutdown: {other}"
                    )));
                }
            }
        }

        match running.task.await {
            Ok(result) => result,
            Err(err) => Err(PyRuntimeError::new_err(err.to_string())),
        }
    }
}

#[pymethods]
impl Lifespan {
    #[new]
    fn new(app: Py<PyAny>) -> Self {
        Self::new_internal(app)
    }

    fn startup<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let this = self.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move { this.startup_inner().await })
    }

    fn shutdown<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let this = self.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            this.shutdown_inner().await?;
            Python::attach(|py| Ok(py_none(py)))
        })
    }

    #[getter]
    fn state(&self, py: Python<'_>) -> Py<PyAny> {
        self.state.lock().clone_ref(py)
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Python asyncio integration harness"]
    fn lifespan_startup_and_shutdown_round_trip() {
        Python::initialize();
        Python::attach(|py| {
            let locals = PyDict::new(py);
            py.import("builtins")
                .unwrap()
                .call_method1(
                    "exec",
                    (
                        "async def app(scope, receive, send):\n    msg = await receive()\n    assert msg['type'] == 'lifespan.startup'\n    scope['state']['started'] = True\n    await send({'type': 'lifespan.startup.complete'})\n    msg = await receive()\n    assert msg['type'] == 'lifespan.shutdown'\n    await send({'type': 'lifespan.shutdown.complete'})",
                        &locals,
                    ),
                )
                .unwrap();
            let app = locals.get_item("app").unwrap().unwrap().unbind();
            let lifespan = Lifespan::new_internal(app);
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let state = runtime.block_on(lifespan.startup_inner()).unwrap();
            assert!(
                state
                    .bind(py)
                    .cast::<PyDict>()
                    .unwrap()
                    .get_item("started")
                    .unwrap()
                    .unwrap()
                    .extract::<bool>()
                    .unwrap()
            );
            runtime.block_on(lifespan.shutdown_inner()).unwrap();
        });
    }
}
