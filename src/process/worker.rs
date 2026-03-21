use std::process;
use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyNone;

use super::signals::{setup_signal_handlers, wait_for_signal};

const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(30);

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn drive_runner_result(py: Python<'_>, result: Bound<'_, PyAny>) -> PyResult<()> {
    let inspect = py.import("inspect")?;
    let is_awaitable = inspect
        .call_method1("isawaitable", (&result,))?
        .extract::<bool>()?;
    if is_awaitable {
        py.import("asyncio")?.call_method1("run", (&result,))?;
    }
    Ok(())
}

fn invoke_runner_with_optional_config(
    py: Python<'_>,
    runner: &Bound<'_, PyAny>,
    config: &Py<PyAny>,
) -> PyResult<()> {
    if config.bind(py).is_none() {
        return drive_runner_result(py, runner.call0()?);
    }

    match runner.call1((config.clone_ref(py),)) {
        Ok(result) => drive_runner_result(py, result),
        Err(err) if err.is_instance_of::<PyTypeError>(py) => {
            drive_runner_result(py, runner.call0()?)
        }
        Err(err) => Err(err),
    }
}

#[pyclass(module = "_fasterapi.process")]
pub struct Worker {
    #[pyo3(get)]
    pub pid: u32,
    #[pyo3(get)]
    pub alive: bool,
    last_heartbeat: Instant,
    app: Py<PyAny>,
    config: Py<PyAny>,
}

impl Worker {
    pub(crate) fn from_parts(py: Python<'_>, app: Py<PyAny>, config: Py<PyAny>) -> Self {
        Self {
            pid: process::id(),
            alive: true,
            last_heartbeat: Instant::now(),
            app: app.clone_ref(py),
            config: config.clone_ref(py),
        }
    }

    fn bootstrap_server(&self, py: Python<'_>) -> PyResult<()> {
        for method in ["serve", "run"] {
            let Ok(runner) = self.app.bind(py).getattr(method) else {
                continue;
            };
            if runner.is_callable() {
                return invoke_runner_with_optional_config(py, &runner, &self.config);
            }
        }
        Ok(())
    }

    pub(crate) fn run_process(&mut self, py: Python<'_>) -> PyResult<()> {
        setup_signal_handlers()?;
        self.pid = process::id();
        self.alive = true;
        self.last_heartbeat = Instant::now();

        // The native HTTP server is not wired into the process manager yet, so workers
        // opportunistically invoke an application-provided `serve()`/`run()` entrypoint
        // when one exists and otherwise remain in the supervised signal loop.
        self.bootstrap_server(py)?;

        while self.alive {
            match wait_for_signal() {
                Signal::SIGTERM | Signal::SIGINT | Signal::SIGHUP => {
                    self.alive = false;
                }
                _ => self.heartbeat(),
            }
        }

        Ok(())
    }
}

#[pymethods]
impl Worker {
    #[new]
    #[pyo3(signature = (app, *, config=None))]
    fn new(py: Python<'_>, app: Py<PyAny>, config: Option<Py<PyAny>>) -> Self {
        Self::from_parts(py, app, config.unwrap_or_else(|| py_none(py)))
    }

    fn run(&mut self, py: Python<'_>) -> PyResult<()> {
        self.run_process(py)
    }

    fn heartbeat(&mut self) {
        self.last_heartbeat = Instant::now();
        self.alive = true;
    }

    fn is_alive(&self) -> bool {
        self.alive && self.last_heartbeat.elapsed() < HEARTBEAT_TIMEOUT
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Worker>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    fn worker_reports_heartbeat_state() {
        Python::attach(|py| {
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), none);
            assert!(worker.is_alive());
            worker.alive = false;
            assert!(!worker.is_alive());
        });
    }
}
