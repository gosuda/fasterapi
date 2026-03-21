use pyo3::prelude::*;
use pyo3::types::{PyDict, PyTuple};

/// A collection of background tasks to run after a response is sent.
///
/// Tasks are stored as `(callable, args, kwargs)` triples and executed
/// sequentially when `__call__` is invoked.  If a callable returns a
/// coroutine, it is driven to completion via `asyncio.run`.
#[pyclass]
pub struct BackgroundTasks {
    tasks: Vec<(Py<PyAny>, Vec<Py<PyAny>>, Option<Py<PyDict>>)>,
}

#[pymethods]
impl BackgroundTasks {
    #[new]
    fn new() -> Self {
        Self { tasks: Vec::new() }
    }

    /// Queue a callable to be executed as a background task.
    ///
    /// Both sync and async callables are supported.
    #[pyo3(signature = (func, *args, **kwargs))]
    fn add_task(&mut self, func: Py<PyAny>, args: Vec<Py<PyAny>>, kwargs: Option<Py<PyDict>>) {
        self.tasks.push((func, args, kwargs));
    }

    /// Execute all queued tasks in order, then drain the queue.
    ///
    /// Async callables (those returning a coroutine) are awaited via
    /// `asyncio.run`.  This means `__call__` must itself be invoked from
    /// outside a running event loop, which matches Starlette's lifecycle
    /// (background tasks run after the response has been sent and the
    /// request event-loop iteration is complete).
    fn __call__(&mut self, py: Python<'_>) -> PyResult<()> {
        let inspect = py.import("inspect")?;
        let tasks = std::mem::take(&mut self.tasks);

        for (func, args, kwargs) in tasks {
            let args_tuple = PyTuple::new(py, &args)?;
            let kw: Option<&Bound<'_, PyDict>> = kwargs.as_ref().map(|k: &Py<PyDict>| k.bind(py));
            let result = func.bind(py).call(args_tuple, kw)?;

            let is_coro: bool = inspect.call_method1("iscoroutine", (&result,))?.extract()?;
            if is_coro {
                let asyncio = py.import("asyncio")?;
                asyncio.call_method1("run", (&result,))?;
            }
        }
        Ok(())
    }

    fn __repr__(&self) -> String {
        format!("BackgroundTasks(tasks={})", self.tasks.len())
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<BackgroundTasks>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_is_empty() {
        let bt = BackgroundTasks::new();
        assert!(bt.tasks.is_empty());
    }

    // Python-backed BackgroundTasks behavior is verified only when the testing feature
    // enables PyO3 auto-initialization for unit tests in this cdylib crate.
    #[test]
    #[cfg(feature = "testing")]
    fn test_add_task_stores_callable() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            let func = py.eval(c"print", None, None).unwrap().unbind();
            bt.add_task(func, vec![], None);
            assert_eq!(bt.tasks.len(), 1);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_call_executes_and_drains() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            let func = py.eval(c"lambda: None", None, None).unwrap().unbind();
            bt.add_task(func, vec![], None);
            assert_eq!(bt.tasks.len(), 1);

            bt.__call__(py).unwrap();
            assert!(bt.tasks.is_empty());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_call_with_args() {
        Python::attach(|py| {
            // Use list.append as a callable to verify args are forwarded.
            let list = py.eval(c"[]", None, None).unwrap();
            let append = list.getattr("append").unwrap().unbind();
            let val: Py<PyAny> = 42i64.into_pyobject(py).unwrap().into_any().unbind();

            let mut bt = BackgroundTasks::new();
            bt.add_task(append, vec![val], None);
            bt.__call__(py).unwrap();

            let result: Vec<i64> = list.extract().unwrap();
            assert_eq!(result, vec![42]);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_repr() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            assert_eq!(bt.__repr__(), "BackgroundTasks(tasks=0)");

            let func = py.eval(c"lambda: None", None, None).unwrap().unbind();
            bt.add_task(func, vec![], None);
            assert_eq!(bt.__repr__(), "BackgroundTasks(tasks=1)");
        });
    }

    #[test]
    fn test_repr_no_python() {
        let bt = BackgroundTasks::new();
        assert_eq!(bt.__repr__(), "BackgroundTasks(tasks=0)");
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_multiple_tasks_execute_in_order() {
        Python::attach(|py| {
            let results = py.eval(c"[]", None, None).unwrap();
            let append = results.getattr("append").unwrap().unbind();

            let mut bt = BackgroundTasks::new();
            for i in 1..=3i64 {
                let val: Py<PyAny> = i.into_pyobject(py).unwrap().into_any().unbind();
                bt.add_task(append.clone_ref(py), vec![val], None);
            }
            bt.__call__(py).unwrap();

            let result: Vec<i64> = results.extract().unwrap();
            assert_eq!(result, vec![1, 2, 3]);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_call_with_kwargs() {
        Python::attach(|py| {
            py.run(c"results = []", None, None).unwrap();
            let func = py
                .eval(c"lambda **kw: results.append(kw['key'])", None, None)
                .unwrap()
                .unbind();
            let kwargs = PyDict::new(py);
            kwargs.set_item("key", "value").unwrap();

            let mut bt = BackgroundTasks::new();
            bt.add_task(func, vec![], Some(kwargs.unbind()));
            bt.__call__(py).unwrap();

            let results: Vec<String> = py.eval(c"results", None, None).unwrap().extract().unwrap();
            assert_eq!(results, vec!["value"]);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_add_task_increments_count() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            for _ in 0..3 {
                let func = py.eval(c"lambda: None", None, None).unwrap().unbind();
                bt.add_task(func, vec![], None);
            }
            assert_eq!(bt.tasks.len(), 3);
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_call_on_empty_is_noop() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            bt.__call__(py).unwrap();
            assert!(bt.tasks.is_empty());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_call_drains_all_tasks() {
        Python::attach(|py| {
            let mut bt = BackgroundTasks::new();
            for _ in 0..5 {
                let func = py.eval(c"lambda: None", None, None).unwrap().unbind();
                bt.add_task(func, vec![], None);
            }
            assert_eq!(bt.tasks.len(), 5);
            bt.__call__(py).unwrap();
            assert!(bt.tasks.is_empty());
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn test_async_task_execution() {
        Python::attach(|py| {
            py.run(
                c"
import asyncio
async_results = []
async def afn():
    async_results.append('done')
",
                None,
                None,
            )
            .unwrap();
            let func = py.eval(c"afn", None, None).unwrap().unbind();

            let mut bt = BackgroundTasks::new();
            bt.add_task(func, vec![], None);
            bt.__call__(py).unwrap();
            assert!(bt.tasks.is_empty());

            let results: Vec<String> = py
                .eval(c"async_results", None, None)
                .unwrap()
                .extract()
                .unwrap();
            assert_eq!(results, vec!["done"]);
        });
    }
}
