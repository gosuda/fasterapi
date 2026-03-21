use nix::sys::signal::{self, SaFlags, SigAction, SigHandler, SigSet, Signal};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::wrap_pyfunction;

const MANAGED_SIGNALS: [Signal; 4] = [
    Signal::SIGTERM,
    Signal::SIGINT,
    Signal::SIGHUP,
    Signal::SIGCHLD,
];

fn managed_signal_set() -> SigSet {
    let mut set = SigSet::empty();
    for signal in MANAGED_SIGNALS {
        set.add(signal);
    }
    set
}

fn signal_name(signal: Signal) -> &'static str {
    match signal {
        Signal::SIGTERM => "SIGTERM",
        Signal::SIGINT => "SIGINT",
        Signal::SIGHUP => "SIGHUP",
        Signal::SIGCHLD => "SIGCHLD",
        _ => "UNKNOWN",
    }
}

pub fn setup_signal_handlers() -> PyResult<()> {
    let signal_set = managed_signal_set();
    let action = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());

    for signal in MANAGED_SIGNALS {
        // Safety: installing the default disposition for a fixed set of process signals.
        unsafe {
            signal::sigaction(signal, &action).map_err(|err| {
                PyRuntimeError::new_err(format!(
                    "sigaction failed for {}: {err}",
                    signal_name(signal)
                ))
            })?;
        }
    }

    signal::pthread_sigmask(signal::SigmaskHow::SIG_BLOCK, Some(&signal_set), None)
        .map_err(|err| PyRuntimeError::new_err(format!("pthread_sigmask failed: {err}")))?;

    Ok(())
}

pub fn wait_for_signal() -> Signal {
    managed_signal_set()
        .wait()
        .expect("waiting for a managed process signal should not fail")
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
