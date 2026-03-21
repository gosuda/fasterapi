use std::sync::Arc;

use parking_lot::Mutex;
use pyo3::exceptions::{PyRuntimeError, PyStopAsyncIteration, PyStopIteration};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyIterator, PyTuple};

#[pyfunction]
#[pyo3(signature = (func, *args, **kwargs))]
fn run_in_threadpool<'py>(
    py: Python<'py>,
    func: Py<PyAny>,
    args: Vec<Py<PyAny>>,
    kwargs: Option<Py<PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    pyo3_async_runtimes::tokio::future_into_py(py, async move {
        tokio::task::spawn_blocking(move || {
            Python::attach(|py| {
                let args = PyTuple::new(py, &args)?;
                let kwargs = kwargs.as_ref().map(|kwargs| kwargs.bind(py));
                Ok(func.bind(py).call(args, kwargs)?.unbind())
            })
        })
        .await
        .map_err(|err| PyRuntimeError::new_err(format!("threadpool task failed: {err}")))?
    })
}

#[pyclass]
struct ThreadpoolIterator {
    iterator: Arc<Mutex<Py<PyAny>>>,
}

#[pymethods]
impl ThreadpoolIterator {
    fn __aiter__(slf: PyRef<'_, Self>) -> PyRef<'_, Self> {
        slf
    }

    fn __anext__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let iterator = Arc::clone(&self.iterator);
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let next_item = tokio::task::spawn_blocking(move || {
                Python::attach(|py| {
                    let iterator = iterator.lock();
                    match iterator.bind(py).call_method0("__next__") {
                        Ok(item) => Ok(Some(item.unbind())),
                        Err(err) => {
                            if err.is_instance_of::<PyStopIteration>(py) {
                                Ok(None)
                            } else {
                                Err(err)
                            }
                        }
                    }
                })
            })
            .await
            .map_err(|err| PyRuntimeError::new_err(format!("threadpool task failed: {err}")))?;

            match next_item? {
                Some(item) => Ok(item),
                None => Err(PyStopAsyncIteration::new_err("iterator exhausted")),
            }
        })
    }
}

#[pyfunction]
fn iterate_in_threadpool(py: Python<'_>, iterator: Py<PyAny>) -> PyResult<ThreadpoolIterator> {
    let iterator = PyIterator::from_object(iterator.bind(py))?.into_any().unbind();
    Ok(ThreadpoolIterator {
        iterator: Arc::new(Mutex::new(iterator)),
    })
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(run_in_threadpool, m)?)?;
    m.add_function(wrap_pyfunction!(iterate_in_threadpool, m)?)?;
    m.add_class::<ThreadpoolIterator>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn awaitable_result(py: Python<'_>, awaitable: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        Ok(py
            .import("asyncio")?
            .call_method1("run", (&awaitable,))?
            .unbind())
    }

    #[test]
    #[cfg(feature = "testing")]
    fn run_in_threadpool_invokes_function() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let func = py.eval(c"lambda a, b: a + b", None, None)?.unbind();
            let arg1 = 2i64.into_pyobject(py)?.into_any().unbind();
            let arg2 = 3i64.into_pyobject(py)?.into_any().unbind();
            let awaitable = run_in_threadpool(py, func, vec![arg1, arg2], None)?;
            let result: i64 = awaitable_result(py, awaitable)?.bind(py).extract()?;
            assert_eq!(result, 5);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn run_in_threadpool_passes_kwargs() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let func = py.eval(c"lambda *, value: value.upper()", None, None)?.unbind();
            let kwargs = PyDict::new(py);
            kwargs.set_item("value", "hello")?;
            let awaitable = run_in_threadpool(py, func, vec![], Some(kwargs.unbind()))?;
            let result: String = awaitable_result(py, awaitable)?.bind(py).extract()?;
            assert_eq!(result, "HELLO");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn iterate_in_threadpool_returns_async_iterator() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let iterator = iterate_in_threadpool(py, py.eval(c"iter([1, 2])", None, None)?.unbind())?;
            let iterator = Py::new(py, iterator)?;
            let bound = iterator.bind(py);
            assert!(bound.call_method0("__aiter__")?.is(&bound));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn iterate_in_threadpool_yields_values() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let iterator = iterate_in_threadpool(py, py.eval(c"iter([1, 2, 3])", None, None)?.unbind())?;
            let iterator = Py::new(py, iterator)?;
            let locals = PyDict::new(py);
            locals.set_item("iterator", iterator)?;
            py.run(c"async def collect(iterator):\n    return [item async for item in iterator]", None, Some(&locals))?;
            let awaitable = locals.get_item("collect")?.unwrap().call1((locals.get_item("iterator")?.unwrap(),))?;
            let values: Vec<i64> = awaitable_result(py, awaitable)?.bind(py).extract()?;
            assert_eq!(values, vec![1, 2, 3]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn iterate_in_threadpool_accepts_iterable() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let iterator = iterate_in_threadpool(py, py.eval(c"[4, 5]", None, None)?.unbind())?;
            let iterator = Py::new(py, iterator)?;
            let locals = PyDict::new(py);
            locals.set_item("iterator", iterator)?;
            py.run(c"async def collect(iterator):\n    return [item async for item in iterator]", None, Some(&locals))?;
            let awaitable = locals.get_item("collect")?.unwrap().call1((locals.get_item("iterator")?.unwrap(),))?;
            let values: Vec<i64> = awaitable_result(py, awaitable)?.bind(py).extract()?;
            assert_eq!(values, vec![4, 5]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn iterate_in_threadpool_stops_cleanly() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let iterator = iterate_in_threadpool(py, py.eval(c"iter([])", None, None)?.unbind())?;
            let iterator = Py::new(py, iterator)?;
            let locals = PyDict::new(py);
            locals.set_item("iterator", iterator)?;
            py.run(c"async def collect(iterator):\n    return [item async for item in iterator]", None, Some(&locals))?;
            let awaitable = locals.get_item("collect")?.unwrap().call1((locals.get_item("iterator")?.unwrap(),))?;
            let values: Vec<i64> = awaitable_result(py, awaitable)?.bind(py).extract()?;
            assert!(values.is_empty());
            Ok(())
        })
        .unwrap();
    }
}
