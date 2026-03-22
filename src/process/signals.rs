#[cfg(unix)]
use signal_hook::consts::signal::{SIGCHLD, SIGHUP};
use signal_hook::consts::signal::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use pyo3::prelude::*;
use pyo3::wrap_pyfunction;

/// Signal numbers managed by the process manager.
#[cfg(unix)]
const MANAGED_SIGNALS: [i32; 4] = [SIGTERM, SIGINT, SIGHUP, SIGCHLD];

#[cfg(not(unix))]
const MANAGED_SIGNALS: [i32; 2] = [SIGTERM, SIGINT];

fn signal_name(sig: i32) -> &'static str {
    match sig {
        SIGTERM => "SIGTERM",
        SIGINT => "SIGINT",
        #[cfg(unix)]
        SIGHUP => "SIGHUP",
        #[cfg(unix)]
        SIGCHLD => "SIGCHLD",
        _ => "UNKNOWN",
    }
}

/// Register interest in the managed signals.
///
/// Under the hood `signal-hook` installs safe handlers and delivers
/// signals through a self-pipe so no `unsafe` is needed. The actual
/// `Signals` iterator is created in [`wait_for_signal`], making this
/// a no-op retained for Python API compatibility.
pub fn setup_signal_handlers() -> PyResult<()> {
    Ok(())
}

/// Block until one of the managed signals arrives and return its number.
pub fn wait_for_signal() -> i32 {
    let mut signals =
        Signals::new(MANAGED_SIGNALS).expect("registering managed signals should not fail");
    signals
        .wait()
        .next()
        .expect("signal iterator should not end")
}

#[pyfunction(name = "setup_signal_handlers")]
fn setup_signal_handlers_py() -> PyResult<()> {
    setup_signal_handlers()
}

#[pyfunction(name = "wait_for_signal")]
fn wait_for_signal_py() -> &'static str {
    signal_name(wait_for_signal())
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(setup_signal_handlers_py, m)?)?;
    m.add_function(wrap_pyfunction!(wait_for_signal_py, m)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_name_sigterm() {
        assert_eq!(signal_name(SIGTERM), "SIGTERM");
    }

    #[test]
    fn signal_name_sigint() {
        assert_eq!(signal_name(SIGINT), "SIGINT");
    }

    #[cfg(unix)]
    #[test]
    fn signal_name_sighup() {
        assert_eq!(signal_name(SIGHUP), "SIGHUP");
    }

    #[cfg(unix)]
    #[test]
    fn signal_name_sigchld() {
        assert_eq!(signal_name(SIGCHLD), "SIGCHLD");
    }

    #[test]
    fn signal_name_unknown() {
        #[cfg(unix)]
        {
            use signal_hook::consts::signal::SIGUSR1;
            assert_eq!(signal_name(SIGUSR1), "UNKNOWN");
        }
        #[cfg(not(unix))]
        {
            // Use an arbitrary signal number not in MANAGED_SIGNALS.
            assert_eq!(signal_name(99), "UNKNOWN");
        }
    }
}
