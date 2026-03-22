use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pyo3::prelude::*;
use tokio::sync::Notify;

const DEFAULT_HIGH_WATER_LIMIT: usize = 65_536;
const DEFAULT_LOW_WATER_LIMIT: usize = 16_384;

#[pyclass(skip_from_py_object, module = "_fasterapi.server")]
#[derive(Clone, Debug)]
pub struct FlowControl {
    #[pyo3(get)]
    pub transport_is_writing: bool,
    #[pyo3(get)]
    pub write_paused: bool,
    // Shared pause state so cloned handles observe resume notifications.
    write_paused_signal: Arc<AtomicBool>,
    #[pyo3(get)]
    pub read_paused: bool,
    #[pyo3(get)]
    pub buffered_bytes: usize,
    #[pyo3(get)]
    pub high_water_limit: usize,
    #[pyo3(get)]
    pub low_water_limit: usize,
    writable: Arc<Notify>,
}

impl FlowControl {
    pub(crate) fn new_internal(high_water_limit: usize, low_water_limit: usize) -> Self {
        let normalized_high = high_water_limit.max(1);
        let normalized_low = low_water_limit.min(normalized_high);
        Self {
            transport_is_writing: false,
            write_paused: false,
            write_paused_signal: Arc::new(AtomicBool::new(false)),
            read_paused: false,
            buffered_bytes: 0,
            high_water_limit: normalized_high,
            low_water_limit: normalized_low,
            writable: Arc::new(Notify::new()),
        }
    }

    pub(crate) fn set_buffered_bytes(&mut self, buffered_bytes: usize) -> bool {
        self.buffered_bytes = buffered_bytes;
        if buffered_bytes >= self.high_water_limit {
            self.pause_writing_inner();
            return true;
        }
        if self.write_paused_signal.load(Ordering::Acquire)
            && buffered_bytes <= self.low_water_limit
        {
            self.resume_writing_inner();
        }
        false
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) async fn wait_until_writable(&self) {
        loop {
            if !self.write_paused_signal.load(Ordering::Acquire) {
                return;
            }
            self.writable.notified().await;
        }
    }

    pub(crate) fn pause_reading_inner(&mut self) {
        self.read_paused = true;
    }

    pub(crate) fn resume_reading_inner(&mut self) {
        self.read_paused = false;
    }

    pub(crate) fn pause_writing_inner(&mut self) {
        self.transport_is_writing = true;
        self.write_paused = true;
        self.write_paused_signal.store(true, Ordering::Release);
    }

    pub(crate) fn resume_writing_inner(&mut self) {
        self.transport_is_writing = false;
        self.write_paused = false;
        if self.write_paused_signal.swap(false, Ordering::AcqRel) {
            self.writable.notify_waiters();
        }
    }
}

#[pymethods]
impl FlowControl {
    #[new]
    #[pyo3(signature = (high_water_limit=DEFAULT_HIGH_WATER_LIMIT, low_water_limit=DEFAULT_LOW_WATER_LIMIT))]
    fn new(high_water_limit: usize, low_water_limit: usize) -> Self {
        Self::new_internal(high_water_limit, low_water_limit)
    }

    fn pause_reading(&mut self) {
        self.pause_reading_inner();
    }

    fn resume_reading(&mut self) {
        self.resume_reading_inner();
    }

    fn pause_writing(&mut self) {
        self.pause_writing_inner();
    }

    fn resume_writing(&mut self) {
        self.resume_writing_inner();
    }

    fn update_buffered_bytes(&mut self, buffered_bytes: usize) -> bool {
        self.set_buffered_bytes(buffered_bytes)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<FlowControl>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::FlowControl;

    #[test]
    fn defaults_match_uvicorn_style_watermarks() {
        let flow = FlowControl::new_internal(65_536, 16_384);
        assert_eq!(flow.high_water_limit, 65_536);
        assert_eq!(flow.low_water_limit, 16_384);
        assert!(!flow.transport_is_writing);
        assert!(!flow.write_paused);
        assert!(!flow.read_paused);
    }

    #[test]
    fn high_watermark_pauses_writing() {
        let mut flow = FlowControl::new_internal(10, 4);
        assert!(flow.set_buffered_bytes(10));
        assert!(flow.transport_is_writing);
        assert!(flow.write_paused);
        assert_eq!(flow.buffered_bytes, 10);
    }

    #[test]
    fn low_watermark_resumes_writing() {
        let mut flow = FlowControl::new_internal(10, 4);
        flow.set_buffered_bytes(12);
        flow.set_buffered_bytes(4);
        assert!(!flow.transport_is_writing);
        assert!(!flow.write_paused);
        assert_eq!(flow.buffered_bytes, 4);
    }

    #[test]
    fn pause_and_resume_reading_are_idempotent() {
        let mut flow = FlowControl::new_internal(10, 4);
        flow.pause_reading();
        flow.pause_reading();
        assert!(flow.read_paused);
        flow.resume_reading();
        flow.resume_reading();
        assert!(!flow.read_paused);
    }

    #[test]
    fn constructor_normalizes_low_watermark() {
        let flow = FlowControl::new_internal(8, 32);
        assert_eq!(flow.high_water_limit, 8);
        assert_eq!(flow.low_water_limit, 8);
    }

    #[test]
    fn wait_until_writable_blocks_until_resume() {
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        runtime.block_on(async {
            let mut flow = FlowControl::new_internal(10, 4);
            flow.pause_writing();
            let shared = Arc::new(tokio::sync::Mutex::new(flow));
            let waiter = {
                let shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    let snapshot = { shared.lock().await.clone() };
                    snapshot.wait_until_writable().await;
                })
            };
            tokio::time::sleep(Duration::from_millis(25)).await;
            assert!(!waiter.is_finished());
            {
                let mut locked = shared.lock().await;
                locked.resume_writing();
            }
            tokio::time::timeout(Duration::from_secs(1), waiter)
                .await
                .expect("resume should wake waiter")
                .expect("waiter task should complete");
        });
    }
}
