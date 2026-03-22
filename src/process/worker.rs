use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pyo3::exceptions::{PyAttributeError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyNone, PyTuple};

use super::signals::{setup_signal_handlers, wait_for_signal};
use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGTERM};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_GRACEFUL_TIMEOUT: Duration = Duration::from_secs(30);

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

pub(crate) fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn heartbeat_interval(timeout: Duration) -> Duration {
    let interval_ms = (timeout.as_millis() / 2).max(200);
    let interval_ms = u64::try_from(interval_ms.min(u128::from(u64::MAX)))
        .expect("heartbeat interval is bounded to u64::MAX");
    Duration::from_millis(interval_ms)
}

fn write_heartbeat(path: &Path) -> std::io::Result<()> {
    fs::write(path, now_millis().to_string())
}

pub(crate) fn read_heartbeat(path: &Path) -> std::io::Result<u128> {
    fs::read_to_string(path)?
        .trim()
        .parse()
        .map_err(std::io::Error::other)
}

fn config_attr<'py>(
    py: Python<'py>,
    config: &'py Py<PyAny>,
    name: &str,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    if config.bind(py).is_none() {
        return Ok(None);
    }
    if let Ok(mapping) = config.bind(py).cast::<PyDict>() {
        return match mapping.get_item(name)? {
            Some(value) if value.is_none() => Ok(None),
            Some(value) => Ok(Some(value)),
            None => Ok(None),
        };
    }
    match config.bind(py).getattr(name) {
        Ok(value) if value.is_none() => Ok(None),
        Ok(value) => Ok(Some(value)),
        Err(err) if err.is_instance_of::<PyAttributeError>(py) => Ok(None),
        Err(err) => Err(err),
    }
}

pub(crate) fn first_config_u64(
    py: Python<'_>,
    config: &Py<PyAny>,
    names: &[&str],
) -> PyResult<Option<u64>> {
    for name in names {
        let Some(value) = config_attr(py, config, name)? else {
            continue;
        };
        if let Ok(parsed) = value.extract::<u64>() {
            return Ok(Some(parsed));
        }
        if let Ok(text) = value.extract::<String>() {
            return Ok(text.parse::<u64>().ok());
        }
        return Err(pyo3::exceptions::PyTypeError::new_err(format!(
            "config field {name} must be an integer-compatible value"
        )));
    }
    Ok(None)
}

pub(crate) fn first_config_usize(
    py: Python<'_>,
    config: &Py<PyAny>,
    names: &[&str],
) -> PyResult<Option<usize>> {
    Ok(first_config_u64(py, config, names)?.and_then(|value| usize::try_from(value).ok()))
}

pub(crate) fn first_config_string(
    py: Python<'_>,
    config: &Py<PyAny>,
    names: &[&str],
) -> PyResult<Option<String>> {
    for name in names {
        let Some(value) = config_attr(py, config, name)? else {
            continue;
        };
        return value.extract::<String>().map(Some);
    }
    Ok(None)
}

pub(crate) fn call_optional_hook(
    py: Python<'_>,
    config: &Py<PyAny>,
    name: &str,
    args: &[Py<PyAny>],
) -> PyResult<()> {
    let Some(hook) = config_attr(py, config, name)? else {
        return Ok(());
    };
    if !hook.is_callable() {
        return Ok(());
    }

    if args.is_empty() {
        hook.call0()?;
        return Ok(());
    }

    let tuple = PyTuple::new(py, args.iter().map(|arg| arg.bind(py)))?;
    match hook.call1(tuple) {
        Ok(_) => Ok(()),
        Err(err) if err.is_instance_of::<PyTypeError>(py) => {
            hook.call0()?;
            Ok(())
        }
        Err(err) => Err(err),
    }
}

pub(crate) fn compute_max_requests_limit(
    base: Option<usize>,
    jitter: usize,
    seed: u64,
) -> Option<usize> {
    let base = base.filter(|value| *value > 0)?;
    let extra = if jitter == 0 {
        0
    } else {
        let modulus = u64::try_from(jitter.saturating_add(1))
            .expect("usize always fits in u64 on supported targets");
        let extra = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345) % modulus;
        usize::try_from(extra).expect("modulo result always fits within jitter bound")
    };
    Some(base.saturating_add(extra))
}

#[pyclass(module = "_fasterapi.process")]
pub struct Worker {
    #[pyo3(get)]
    pub pid: u32,
    #[pyo3(get)]
    pub ppid: u32,
    #[pyo3(get)]
    pub alive: bool,
    #[pyo3(get)]
    pub age: u64,
    #[pyo3(get)]
    pub booted: bool,
    #[pyo3(get)]
    pub aborted: bool,
    #[pyo3(get)]
    pub requests_served: usize,
    #[pyo3(get)]
    pub max_requests: Option<usize>,
    last_heartbeat: Instant,
    timeout: Duration,
    graceful_timeout: Duration,
    notify_path: Option<PathBuf>,
    heartbeat_stop: Option<Arc<AtomicBool>>,
    heartbeat_handle: Option<thread::JoinHandle<()>>,
    app: Py<PyAny>,
    config: Py<PyAny>,
}

impl Worker {
    pub(crate) fn from_parts(py: Python<'_>, app: Py<PyAny>, config: Py<PyAny>) -> PyResult<Self> {
        let mut worker = Self {
            pid: process::id(),
            ppid: process::id(),
            alive: true,
            age: 0,
            booted: false,
            aborted: false,
            requests_served: 0,
            max_requests: None,
            last_heartbeat: Instant::now(),
            timeout: DEFAULT_TIMEOUT,
            graceful_timeout: DEFAULT_GRACEFUL_TIMEOUT,
            notify_path: None,
            heartbeat_stop: None,
            heartbeat_handle: None,
            app: app.clone_ref(py),
            config: config.clone_ref(py),
        };
        worker.refresh_from_config(py)?;
        Ok(worker)
    }

    pub(crate) fn configure_supervision(
        &mut self,
        py: Python<'_>,
        age: u64,
        timeout: Duration,
        graceful_timeout: Duration,
        notify_path: Option<PathBuf>,
    ) -> PyResult<()> {
        self.age = age;
        self.timeout = timeout;
        self.graceful_timeout = graceful_timeout;
        self.notify_path = notify_path;
        self.max_requests = self.resolve_max_requests(py)?;
        Ok(())
    }

    fn refresh_from_config(&mut self, py: Python<'_>) -> PyResult<()> {
        self.timeout = Duration::from_secs(
            first_config_u64(py, &self.config, &["timeout", "timeout_notify"])?.unwrap_or(30),
        );
        self.graceful_timeout = Duration::from_secs(
            first_config_u64(
                py,
                &self.config,
                &["graceful_timeout", "timeout_graceful_shutdown"],
            )?
            .unwrap_or(30),
        );
        if let Some(age) = first_config_u64(py, &self.config, &["worker_age", "age"])? {
            self.age = age;
        }
        self.max_requests = self.resolve_max_requests(py)?;
        if let Some(path) = first_config_string(py, &self.config, &["notify_path"])? {
            self.notify_path = Some(PathBuf::from(path));
        }
        Ok(())
    }

    fn resolve_max_requests(&self, py: Python<'_>) -> PyResult<Option<usize>> {
        let base = first_config_usize(py, &self.config, &["max_requests", "limit_max_requests"])?;
        let jitter = first_config_usize(
            py,
            &self.config,
            &["max_requests_jitter", "limit_max_requests_jitter"],
        )?
        .unwrap_or(0);
        let seed = u64::from(self.pid).wrapping_add(self.age);
        Ok(compute_max_requests_limit(base, jitter, seed))
    }

    fn bootstrap_server(&mut self, py: Python<'_>) -> PyResult<()> {
        for method in ["serve", "run"] {
            let Ok(runner) = self.app.bind(py).getattr(method) else {
                continue;
            };
            if runner.is_callable() {
                let result = if self.config.bind(py).is_none() {
                    runner.call0()?
                } else {
                    match runner.call1((self.config.clone_ref(py),)) {
                        Ok(result) => result,
                        Err(err) if err.is_instance_of::<PyTypeError>(py) => runner.call0()?,
                        Err(err) => return Err(err),
                    }
                };
                let inspect = py.import("inspect")?;
                let is_awaitable = inspect
                    .call_method1("isawaitable", (&result,))?
                    .extract::<bool>()?;
                if is_awaitable {
                    py.import("asyncio")?.call_method1("run", (&result,))?;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    fn start_heartbeat_thread(&mut self) {
        let Some(path) = self.notify_path.clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let interval = heartbeat_interval(self.timeout);
        let _ = write_heartbeat(&path);
        let handle = thread::spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                let _ = write_heartbeat(&path);
                thread::sleep(interval);
            }
        });
        self.heartbeat_stop = Some(stop);
        self.heartbeat_handle = Some(handle);
    }

    fn stop_heartbeat_thread(&mut self) {
        if let Some(stop) = self.heartbeat_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(handle) = self.heartbeat_handle.take() {
            let _ = handle.join();
        }
    }

    pub(crate) fn run_process(&mut self, py: Python<'_>) -> PyResult<()> {
        setup_signal_handlers()?;
        self.pid = process::id();
        self.ppid =
            rustix::process::getppid().map_or(0, |pid| pid.as_raw_nonzero().get().cast_unsigned());
        self.alive = true;
        self.booted = false;
        self.aborted = false;
        self.last_heartbeat = Instant::now();
        self.refresh_from_config(py)?;

        let pid_arg = self.pid.into_pyobject(py)?.into_any().unbind();
        let age_arg = self.age.into_pyobject(py)?.into_any().unbind();
        call_optional_hook(
            py,
            &self.config,
            "pre_worker_init",
            &[pid_arg.clone_ref(py), age_arg.clone_ref(py)],
        )?;
        self.start_heartbeat_thread();
        self.notify()?;
        self.booted = true;
        call_optional_hook(py, &self.config, "post_worker_init", &[pid_arg, age_arg])?;

        let run_result = self.bootstrap_server(py);
        self.stop_heartbeat_thread();
        run_result?;

        while self.alive && !self.max_requests_reached() {
            let sig = wait_for_signal();
            if sig == SIGTERM || sig == SIGINT || sig == SIGHUP {
                self.alive = false;
            } else {
                self.notify()?;
            }
        }

        Ok(())
    }

    pub(crate) fn notify(&mut self) -> PyResult<()> {
        self.last_heartbeat = Instant::now();
        self.alive = true;
        if let Some(path) = &self.notify_path {
            write_heartbeat(path)
                .map_err(|err| pyo3::exceptions::PyIOError::new_err(err.to_string()))?;
        }
        Ok(())
    }

    pub(crate) fn timed_out_at(&self, now: Instant) -> bool {
        self.alive && now.duration_since(self.last_heartbeat) > self.timeout
    }

    pub(crate) fn mark_request_complete(&mut self) -> bool {
        self.requests_served = self.requests_served.saturating_add(1);
        if self.max_requests_reached() {
            self.alive = false;
            return false;
        }
        true
    }

    pub(crate) fn remaining_requests(&self) -> Option<usize> {
        self.max_requests
            .map(|limit| limit.saturating_sub(self.requests_served))
    }

    pub(crate) fn max_requests_reached(&self) -> bool {
        self.max_requests
            .is_some_and(|limit| self.requests_served >= limit)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn heartbeat_path(&self) -> Option<&Path> {
        self.notify_path.as_deref()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn timeout(&self) -> Duration {
        self.timeout
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn graceful_timeout(&self) -> Duration {
        self.graceful_timeout
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop_heartbeat_thread();
    }
}

#[pymethods]
impl Worker {
    #[new]
    #[pyo3(signature = (app, *, config=None))]
    fn new(py: Python<'_>, app: Py<PyAny>, config: Option<Py<PyAny>>) -> PyResult<Self> {
        Self::from_parts(py, app, config.unwrap_or_else(|| py_none(py)))
    }

    fn run(&mut self, py: Python<'_>) -> PyResult<()> {
        self.run_process(py)
    }

    fn heartbeat(&mut self) -> PyResult<()> {
        self.notify()
    }

    fn is_alive(&self) -> bool {
        self.alive && !self.timed_out_at(Instant::now())
    }

    fn request_complete(&mut self) -> bool {
        self.mark_request_complete()
    }

    fn remaining_requests_budget(&self) -> Option<usize> {
        self.remaining_requests()
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Worker>()?;
    Ok(())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyDict;

    fn worker_config(py: Python<'_>, assignments: &[(&str, Bound<'_, PyAny>)]) -> Py<PyAny> {
        let config = PyDict::new(py);
        for (name, value) in assignments {
            config.set_item(*name, value).unwrap();
        }
        config.into_any().unbind()
    }

    fn unique_heartbeat_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "fasterapi-worker-{name}-{}-{}.heartbeat",
            process::id(),
            now_millis()
        ))
    }

    #[test]
    fn worker_reports_heartbeat_state() {
        Python::initialize();
        Python::attach(|py| {
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), none).unwrap();
            assert!(worker.is_alive());
            worker.alive = false;
            assert!(!worker.is_alive());
        });
    }

    #[test]
    fn computes_max_requests_with_jitter() {
        assert_eq!(compute_max_requests_limit(Some(100), 0, 7), Some(100));
        let computed = compute_max_requests_limit(Some(100), 7, 99).unwrap();
        assert!((100..=107).contains(&computed));
        assert_eq!(compute_max_requests_limit(Some(0), 7, 99), None);
    }

    #[test]
    fn request_countdown_stops_worker_at_limit() {
        Python::initialize();
        Python::attach(|py| {
            let config = worker_config(
                py,
                &[("max_requests", 2usize.into_pyobject(py).unwrap().into_any())],
            );
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), config).unwrap();
            assert_eq!(worker.max_requests, Some(2));
            assert_eq!(worker.remaining_requests(), Some(2));
            assert!(worker.mark_request_complete());
            assert_eq!(worker.remaining_requests(), Some(1));
            assert!(!worker.mark_request_complete());
            assert!(worker.max_requests_reached());
            assert!(!worker.alive);
        });
    }

    #[test]
    fn worker_timeout_detection_uses_monotonic_clock() {
        Python::initialize();
        Python::attach(|py| {
            let config = worker_config(
                py,
                &[("timeout", 1u64.into_pyobject(py).unwrap().into_any())],
            );
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), config).unwrap();
            worker.last_heartbeat = Instant::now().checked_sub(Duration::from_secs(2)).unwrap();
            assert!(worker.timed_out_at(Instant::now()));
        });
    }

    #[test]
    fn notify_writes_heartbeat_file() {
        Python::initialize();
        Python::attach(|py| {
            let path = unique_heartbeat_path("notify");
            let config = worker_config(
                py,
                &[(
                    "notify_path",
                    path.to_string_lossy()
                        .to_string()
                        .into_pyobject(py)
                        .unwrap()
                        .into_any(),
                )],
            );
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), config).unwrap();
            worker.notify().unwrap();
            let heartbeat = read_heartbeat(&path).unwrap();
            assert!(heartbeat > 0);
            fs::remove_file(path).unwrap();
        });
    }

    #[test]
    fn supervision_override_updates_runtime_limits() {
        Python::initialize();
        Python::attach(|py| {
            let none = py_none(py);
            let mut worker = Worker::from_parts(py, none.clone_ref(py), none).unwrap();
            let path = unique_heartbeat_path("supervision");
            worker
                .configure_supervision(
                    py,
                    42,
                    Duration::from_secs(9),
                    Duration::from_secs(3),
                    Some(path.clone()),
                )
                .unwrap();
            assert_eq!(worker.age, 42);
            assert_eq!(worker.timeout(), Duration::from_secs(9));
            assert_eq!(worker.graceful_timeout(), Duration::from_secs(3));
            assert_eq!(worker.heartbeat_path(), Some(path.as_path()));
        });
    }
}
