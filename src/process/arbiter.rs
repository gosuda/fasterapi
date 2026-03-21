use std::process;
use std::thread;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::{ForkResult, Pid, fork};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyNone;

use super::signals::{setup_signal_handlers, wait_for_signal};
use super::worker::Worker;

const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_secs(5);

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn runtime_error(message: impl Into<String>) -> PyErr {
    PyRuntimeError::new_err(message.into())
}

#[pyclass(module = "_fasterapi.process")]
pub struct Arbiter {
    workers: Vec<(Pid, bool)>,
    num_workers: usize,
    app: Py<PyAny>,
    config: Py<PyAny>,
}

impl Arbiter {
    fn spawn_missing_workers(&mut self, py: Python<'_>) -> PyResult<()> {
        while self.workers.len() < self.num_workers {
            self.spawn_worker(py)?;
        }
        Ok(())
    }

    fn mark_all_workers_alive(&mut self) {
        for (_, alive) in &mut self.workers {
            *alive = true;
        }
    }

    fn remove_worker(&mut self, pid: Pid) {
        self.workers.retain(|(worker_pid, _)| *worker_pid != pid);
    }

    fn reap_workers(&mut self) -> PyResult<()> {
        loop {
            match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
                Ok(WaitStatus::StillAlive) => return Ok(()),
                Ok(WaitStatus::Exited(pid, _) | WaitStatus::Signaled(pid, _, _)) => {
                    self.remove_worker(pid);
                }
                Ok(
                    WaitStatus::Stopped(_, _)
                    | WaitStatus::PtraceEvent(_, _, _)
                    | WaitStatus::PtraceSyscall(_)
                    | WaitStatus::Continued(_),
                ) => {}
                Err(Errno::ECHILD) => {
                    self.workers.clear();
                    return Ok(());
                }
                Err(err) => return Err(runtime_error(format!("waitpid failed: {err}"))),
            }
        }
    }

    fn stop_with_signal(&mut self, signal: Signal) -> PyResult<()> {
        let worker_pids: Vec<Pid> = self.workers.iter().map(|(pid, _)| *pid).collect();
        for pid in &worker_pids {
            if let Err(err) = kill(*pid, signal) {
                if err != Errno::ESRCH {
                    return Err(runtime_error(format!(
                        "failed to signal worker {pid}: {err}"
                    )));
                }
            }
        }

        let deadline = Instant::now() + GRACEFUL_STOP_TIMEOUT;
        while !self.workers.is_empty() && Instant::now() < deadline {
            self.reap_workers()?;
            thread::sleep(Duration::from_millis(50));
        }

        if !self.workers.is_empty() && signal != Signal::SIGKILL {
            self.stop_with_signal(Signal::SIGKILL)?;
        }

        Ok(())
    }

    fn reload_workers(&mut self, py: Python<'_>) -> PyResult<()> {
        self.stop_with_signal(Signal::SIGTERM)?;
        self.spawn_missing_workers(py)
    }
}

#[pymethods]
impl Arbiter {
    #[new]
    #[pyo3(signature = (app, *, workers=1, config=None))]
    fn new(py: Python<'_>, app: Py<PyAny>, workers: usize, config: Option<Py<PyAny>>) -> Self {
        Self {
            workers: Vec::new(),
            num_workers: workers.max(1),
            app,
            config: config.unwrap_or_else(|| py_none(py)),
        }
    }

    fn run(&mut self, py: Python<'_>) -> PyResult<()> {
        setup_signal_handlers()?;
        self.spawn_missing_workers(py)?;

        loop {
            self.mark_all_workers_alive();
            self.reap_workers()?;
            self.spawn_missing_workers(py)?;

            match wait_for_signal() {
                Signal::SIGTERM | Signal::SIGINT => {
                    self.stop()?;
                    break;
                }
                Signal::SIGHUP => self.reload_workers(py)?,
                Signal::SIGCHLD => {
                    self.reap_workers()?;
                    self.spawn_missing_workers(py)?;
                }
                _ => {}
            }
        }

        Ok(())
    }

    fn spawn_worker(&mut self, py: Python<'_>) -> PyResult<()> {
        match unsafe { fork() } {
            Ok(ForkResult::Parent { child }) => {
                self.workers.push((child, true));
                Ok(())
            }
            Ok(ForkResult::Child) => {
                let mut worker =
                    Worker::from_parts(py, self.app.clone_ref(py), self.config.clone_ref(py));
                let exit_code = match worker.run_process(py) {
                    Ok(()) => 0,
                    Err(err) => {
                        let err: PyErr = err;
                        err.print(py);
                        1
                    }
                };
                process::exit(exit_code);
            }
            Err(err) => Err(runtime_error(format!("fork failed: {err}"))),
        }
    }

    fn stop(&mut self) -> PyResult<()> {
        self.stop_with_signal(Signal::SIGTERM)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Arbiter>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;

    #[test]
    fn arbiter_defaults_to_one_worker() {
        Python::attach(|py| {
            let none = py_none(py);
            let arbiter = Arbiter::new(py, none.clone_ref(py), 0, Some(none));
            assert_eq!(arbiter.num_workers, 1);
            assert!(arbiter.workers.is_empty());
        });
    }
}
