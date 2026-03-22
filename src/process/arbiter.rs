use std::fs;
use std::path::PathBuf;
use std::process;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyNone;
use rustix::io::Errno;
use rustix::process::{self as rprocess, Gid, Pid, Signal, Uid, WaitOptions};
use rustix::runtime::Fork;
use rustix::thread::{set_thread_gid, set_thread_uid};
use signal_hook::consts::signal::{SIGCHLD, SIGHUP, SIGINT, SIGTERM};

use super::signals::{setup_signal_handlers, wait_for_signal};
use super::worker::{
    Worker, call_optional_hook, first_config_string, first_config_u64, read_heartbeat,
};

const DEFAULT_GRACEFUL_TIMEOUT: Duration = Duration::from_secs(30);
const SIGNAL_POLL_INTERVAL: Duration = Duration::from_secs(1);

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn runtime_error(message: impl Into<String>) -> PyErr {
    PyRuntimeError::new_err(message.into())
}

#[derive(Debug)]
struct PidFileState {
    path: PathBuf,
    owner_pid: u32,
}

impl PidFileState {
    fn create(path: PathBuf, owner_pid: u32) -> std::io::Result<Self> {
        fs::write(&path, owner_pid.to_string())?;
        Ok(Self { path, owner_pid })
    }

    fn rewrite(&self) -> std::io::Result<()> {
        fs::write(&self.path, self.owner_pid.to_string())
    }

    fn unlink_if_owned(&self) -> std::io::Result<()> {
        match fs::read_to_string(&self.path) {
            Ok(contents) if contents.trim() == self.owner_pid.to_string() => {
                fs::remove_file(&self.path)
            }
            Ok(_) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }
}

#[derive(Clone, Debug)]
struct WorkerRecord {
    pid: Pid,
    notify_path: PathBuf,
    started_at: Instant,
    shutting_down: bool,
    timeout_started_at: Option<Instant>,
}

impl WorkerRecord {
    fn new(pid: Pid, notify_path: PathBuf) -> Self {
        Self {
            pid,
            notify_path,
            started_at: Instant::now(),
            shutting_down: false,
            timeout_started_at: None,
        }
    }

    fn last_heartbeat_age(&self) -> Option<Duration> {
        let millis = read_heartbeat(&self.notify_path).ok()?;
        let now = super::worker::now_millis();
        let age_ms = now.saturating_sub(millis);
        let age_ms = u64::try_from(age_ms.min(u128::from(u64::MAX)))
            .expect("heartbeat age is bounded to u64::MAX");
        Some(Duration::from_millis(age_ms))
    }

    fn is_timed_out(&self, timeout: Duration) -> bool {
        self.last_heartbeat_age()
            .unwrap_or_else(|| self.started_at.elapsed())
            > timeout
    }
}

fn unique_notify_path(parent_pid: u32, age: u64) -> PathBuf {
    std::env::temp_dir().join(format!("fasterapi-worker-{parent_pid}-{age}.heartbeat"))
}

fn spawn_signal_listener() -> Receiver<i32> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        loop {
            if sender.send(wait_for_signal()).is_err() {
                break;
            }
        }
    });
    receiver
}

fn worker_timeout_from_config(py: Python<'_>, config: &Py<PyAny>) -> PyResult<Option<Duration>> {
    Ok(first_config_u64(py, config, &["timeout", "timeout_notify"])?.map(Duration::from_secs))
}

fn graceful_timeout_from_config(py: Python<'_>, config: &Py<PyAny>) -> PyResult<Duration> {
    Ok(Duration::from_secs(
        first_config_u64(
            py,
            config,
            &["graceful_timeout", "timeout_graceful_shutdown"],
        )?
        .unwrap_or(DEFAULT_GRACEFUL_TIMEOUT.as_secs()),
    ))
}

fn pidfile_from_config(py: Python<'_>, config: &Py<PyAny>) -> PyResult<Option<PathBuf>> {
    Ok(first_config_string(py, config, &["pidfile"])?
        .filter(|value| !value.is_empty())
        .map(PathBuf::from))
}

fn configured_id(py: Python<'_>, config: &Py<PyAny>, names: &[&str]) -> PyResult<Option<u32>> {
    for name in names {
        if let Some(value) = first_config_u64(py, config, &[*name])? {
            return Ok(u32::try_from(value).ok());
        }
        if let Some(value) = first_config_string(py, config, &[*name])? {
            if let Ok(parsed) = value.parse::<u32>() {
                return Ok(Some(parsed));
            }
        }
    }
    Ok(None)
}

fn drop_privileges_from_config(py: Python<'_>, config: &Py<PyAny>) -> PyResult<()> {
    let configured_group_id = configured_id(py, config, &["gid", "group"])?;
    let configured_user_id = configured_id(py, config, &["uid", "user"])?;

    if let Some(gid) = configured_group_id {
        if gid != rprocess::getegid().as_raw() {
            set_thread_gid(Gid::from_raw(gid))
                .map_err(|err| runtime_error(format!("setgid failed: {err}")))?;
        }
    }

    if let Some(uid) = configured_user_id {
        if uid != rprocess::geteuid().as_raw() {
            set_thread_uid(Uid::from_raw(uid))
                .map_err(|err| runtime_error(format!("setuid failed: {err}")))?;
        }
    }

    Ok(())
}

#[pyclass(module = "_fasterapi.process")]
pub struct Arbiter {
    workers: Vec<WorkerRecord>,
    num_workers: usize,
    next_worker_age: u64,
    worker_timeout: Option<Duration>,
    graceful_timeout: Duration,
    pidfile: Option<PidFileState>,
    stopping: bool,
    app: Py<PyAny>,
    config: Py<PyAny>,
}

impl Arbiter {
    fn refresh_from_config(&mut self, py: Python<'_>) -> PyResult<()> {
        if let Some(workers) = first_config_u64(py, &self.config, &["workers"])? {
            self.num_workers = usize::try_from(workers).unwrap_or(1).max(1);
        }
        self.worker_timeout = worker_timeout_from_config(py, &self.config)?;
        self.graceful_timeout = graceful_timeout_from_config(py, &self.config)?;
        if let Some(path) = pidfile_from_config(py, &self.config)? {
            self.pidfile = Some(
                PidFileState::create(path, process::id())
                    .map_err(|err| runtime_error(format!("pidfile create failed: {err}")))?,
            );
        }
        Ok(())
    }

    fn spawn_missing_workers(&mut self, py: Python<'_>) -> PyResult<()> {
        if self.stopping {
            return Ok(());
        }
        while self.workers.len() < self.num_workers {
            self.spawn_worker(py)?;
        }
        Ok(())
    }

    fn remove_worker(&mut self, pid: Pid) {
        if let Some(index) = self.workers.iter().position(|worker| worker.pid == pid) {
            let worker = self.workers.remove(index);
            let _ = fs::remove_file(worker.notify_path);
        }
    }

    fn reap_workers(&mut self) -> PyResult<()> {
        loop {
            match rprocess::waitpid(None, WaitOptions::NOHANG) {
                Ok(None) => return Ok(()),
                Ok(Some((pid, status))) => {
                    if status.exited() || status.signaled() {
                        self.remove_worker(pid);
                    }
                    // stopped/continued: ignore
                }
                Err(Errno::CHILD) => {
                    self.workers.clear();
                    return Ok(());
                }
                Err(err) => return Err(runtime_error(format!("waitpid failed: {err}"))),
            }
        }
    }

    fn send_signal(pid: Pid, signal: Signal) -> PyResult<()> {
        match rprocess::kill_process(pid, signal) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(err) => Err(runtime_error(format!(
                "failed to signal worker {}: {err}",
                pid.as_raw_nonzero()
            ))),
        }
    }

    fn stop_with_signal(&mut self, signal: Signal) -> PyResult<()> {
        for worker in &mut self.workers {
            worker.shutting_down = true;
            Self::send_signal(worker.pid, signal)?;
        }

        let deadline = Instant::now() + self.graceful_timeout;
        while !self.workers.is_empty() && Instant::now() < deadline {
            self.reap_workers()?;
            thread::sleep(Duration::from_millis(50));
        }

        if !self.workers.is_empty() && signal != Signal::KILL {
            self.stop_with_signal(Signal::KILL)?;
        }

        Ok(())
    }

    fn manage_timeouts(&mut self) -> PyResult<()> {
        let Some(timeout) = self.worker_timeout else {
            return Ok(());
        };
        let now = Instant::now();
        for worker in &mut self.workers {
            if worker.shutting_down || !worker.is_timed_out(timeout) {
                worker.timeout_started_at = None;
                continue;
            }
            match worker.timeout_started_at {
                None => {
                    worker.shutting_down = true;
                    worker.timeout_started_at = Some(now);
                    Self::send_signal(worker.pid, Signal::TERM)?;
                }
                Some(started) if now.duration_since(started) >= self.graceful_timeout => {
                    Self::send_signal(worker.pid, Signal::KILL)?;
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    fn reload_workers(&mut self, py: Python<'_>) -> PyResult<()> {
        self.refresh_from_config(py)?;
        if let Some(pidfile) = &self.pidfile {
            pidfile
                .rewrite()
                .map_err(|err| runtime_error(format!("pidfile rewrite failed: {err}")))?;
        }
        call_optional_hook(py, &self.config, "on_reload", &[])?;
        self.stop_with_signal(Signal::TERM)?;
        self.spawn_missing_workers(py)
    }

    fn cleanup_pidfile(&mut self) -> PyResult<()> {
        if let Some(pidfile) = self.pidfile.take() {
            pidfile
                .unlink_if_owned()
                .map_err(|err| runtime_error(format!("pidfile cleanup failed: {err}")))?;
        }
        Ok(())
    }
}

#[pymethods]
impl Arbiter {
    #[new]
    #[pyo3(signature = (app, *, workers=1, config=None))]
    fn new(
        py: Python<'_>,
        app: Py<PyAny>,
        workers: usize,
        config: Option<Py<PyAny>>,
    ) -> PyResult<Self> {
        let mut arbiter = Self {
            workers: Vec::new(),
            num_workers: workers.max(1),
            next_worker_age: 0,
            worker_timeout: None,
            graceful_timeout: DEFAULT_GRACEFUL_TIMEOUT,
            pidfile: None,
            stopping: false,
            app,
            config: config.unwrap_or_else(|| py_none(py)),
        };
        arbiter.refresh_from_config(py)?;
        Ok(arbiter)
    }

    fn run(&mut self, py: Python<'_>) -> PyResult<()> {
        setup_signal_handlers()?;
        self.refresh_from_config(py)?;
        self.spawn_missing_workers(py)?;
        let signals = spawn_signal_listener();

        loop {
            self.reap_workers()?;
            self.manage_timeouts()?;
            self.spawn_missing_workers(py)?;

            match signals.recv_timeout(SIGNAL_POLL_INTERVAL) {
                Ok(sig) if sig == SIGTERM || sig == SIGINT => {
                    self.stopping = true;
                    self.stop()?;
                    break;
                }
                Ok(sig) if sig == SIGHUP => self.reload_workers(py)?,
                Ok(sig) if sig == SIGCHLD => {
                    self.reap_workers()?;
                    self.spawn_missing_workers(py)?;
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        self.cleanup_pidfile()?;
        Ok(())
    }

    #[allow(unsafe_code)] // fork() is inherently unsafe POSIX FFI — no safe alternative exists
    fn spawn_worker(&mut self, py: Python<'_>) -> PyResult<()> {
        self.next_worker_age = self.next_worker_age.saturating_add(1);
        let age = self.next_worker_age;
        let notify_path = unique_notify_path(process::id(), age);
        let age_arg = age.into_pyobject(py)?.into_any().unbind();
        call_optional_hook(py, &self.config, "pre_fork", &[age_arg.clone_ref(py)])?;

        match py.detach(|| {
            // SAFETY: `fork()` runs with the GIL detached so the child does not inherit a
            // locked interpreter state from another Python thread before it re-enters Python.
            unsafe { rustix::runtime::kernel_fork() }
        }) {
            Ok(Fork::ParentOf(child)) => {
                self.workers.push(WorkerRecord::new(child, notify_path));
                Ok(())
            }
            Ok(Fork::Child(_)) => {
                let child_result = (|| -> PyResult<()> {
                    drop_privileges_from_config(py, &self.config)?;
                    let mut worker =
                        Worker::from_parts(py, self.app.clone_ref(py), self.config.clone_ref(py))?;
                    worker.configure_supervision(
                        py,
                        age,
                        self.worker_timeout.unwrap_or(Duration::from_secs(30)),
                        self.graceful_timeout,
                        Some(notify_path.clone()),
                    )?;
                    let pid_arg = process::id().into_pyobject(py)?.into_any().unbind();
                    let age_arg = age.into_pyobject(py)?.into_any().unbind();
                    call_optional_hook(
                        py,
                        &self.config,
                        "post_fork",
                        &[pid_arg.clone_ref(py), age_arg.clone_ref(py)],
                    )?;
                    worker.run_process(py)?;
                    call_optional_hook(py, &self.config, "worker_exit", &[pid_arg, age_arg])?;
                    Ok(())
                })();
                let exit_code = match child_result {
                    Ok(()) => 0,
                    Err(err) => {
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
        self.stopping = true;
        self.stop_with_signal(Signal::TERM)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Arbiter>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    fn arbiter_config(py: Python<'_>, assignments: &[(&str, Bound<'_, PyAny>)]) -> Py<PyAny> {
        let config = PyDict::new(py);
        for (name, value) in assignments {
            config.set_item(*name, value).unwrap();
        }
        config.into_any().unbind()
    }

    #[test]
    fn arbiter_defaults_to_one_worker() {
        Python::initialize();
        Python::attach(|py| {
            let none = py_none(py);
            let arbiter = Arbiter::new(py, none.clone_ref(py), 0, Some(none)).unwrap();
            assert_eq!(arbiter.num_workers, 1);
            assert!(arbiter.workers.is_empty());
        });
    }

    #[test]
    fn worker_record_times_out_from_heartbeat_file() {
        let path = unique_notify_path(process::id(), 7);
        fs::write(
            &path,
            (super::super::worker::now_millis() - 5_000).to_string(),
        )
        .unwrap();
        let worker = WorkerRecord::new(Pid::from_raw(1234).unwrap(), path.clone());
        assert!(worker.is_timed_out(Duration::from_secs(1)));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn manage_timeouts_marks_worker_for_shutdown() {
        Python::initialize();
        Python::attach(|py| {
            let none = py_none(py);
            let mut arbiter = Arbiter::new(py, none.clone_ref(py), 1, Some(none)).unwrap();
            arbiter.worker_timeout = Some(Duration::from_secs(1));
            let path = unique_notify_path(process::id(), 1);
            fs::write(
                &path,
                (super::super::worker::now_millis() - 5_000).to_string(),
            )
            .unwrap();
            arbiter.workers.push(WorkerRecord::new(
                Pid::from_raw(999_999).unwrap(),
                path.clone(),
            ));
            arbiter.manage_timeouts().unwrap();
            assert!(arbiter.workers[0].shutting_down);
            assert!(arbiter.workers[0].timeout_started_at.is_some());
            fs::remove_file(path).unwrap();
        });
    }

    #[test]
    fn refresh_from_config_updates_runtime_limits() {
        Python::initialize();
        Python::attach(|py| {
            let config = arbiter_config(
                py,
                &[
                    ("workers", 4u64.into_pyobject(py).unwrap().into_any()),
                    ("timeout", 12u64.into_pyobject(py).unwrap().into_any()),
                    (
                        "graceful_timeout",
                        6u64.into_pyobject(py).unwrap().into_any(),
                    ),
                ],
            );
            let none = py_none(py);
            let mut arbiter = Arbiter::new(py, none.clone_ref(py), 1, Some(config)).unwrap();
            arbiter.refresh_from_config(py).unwrap();
            assert_eq!(arbiter.num_workers, 4);
            assert_eq!(arbiter.worker_timeout, Some(Duration::from_secs(12)));
            assert_eq!(arbiter.graceful_timeout, Duration::from_secs(6));
        });
    }

    #[test]
    fn pidfile_create_and_cleanup_round_trips() {
        let path = std::env::temp_dir().join(format!(
            "fasterapi-arbiter-{}-{}.pid",
            process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let pidfile = PidFileState::create(path.clone(), 1234).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "1234");
        pidfile.unlink_if_owned().unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn refresh_from_config_rewrites_pidfile_contents() {
        Python::initialize();
        Python::attach(|py| {
            let path = std::env::temp_dir().join(format!(
                "fasterapi-arbiter-reload-{}-{}.pid",
                process::id(),
                super::super::worker::now_millis()
            ));
            let config = arbiter_config(
                py,
                &[(
                    "pidfile",
                    path.to_string_lossy()
                        .to_string()
                        .into_pyobject(py)
                        .unwrap()
                        .into_any(),
                )],
            );
            let none = py_none(py);
            let mut arbiter = Arbiter::new(py, none.clone_ref(py), 1, Some(config)).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                process::id().to_string()
            );
            arbiter.refresh_from_config(py).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                process::id().to_string()
            );
            arbiter.cleanup_pidfile().unwrap();
            assert!(!path.exists());
        });
    }
}
