use std::collections::HashMap;
use std::fs;

use pyo3::exceptions::{PyKeyError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyModule;

fn parse_env_file(contents: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            values.insert(
                key.trim().to_owned(),
                value.trim().trim_matches('"').trim_matches('\'').to_owned(),
            );
        }
    }
    values
}

#[pyclass]
pub struct Config {
    #[pyo3(get)]
    env_file: Option<String>,
    #[pyo3(get)]
    environ: Py<PyAny>,
    file_values: HashMap<String, String>,
}

impl Config {
    fn get_mapping_value<'py>(
        &self,
        py: Python<'py>,
        key: &str,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        let sentinel = py.import("builtins")?.getattr("object")?.call0()?;
        let value = self
            .environ
            .bind(py)
            .call_method1("get", (key, &sentinel))?;
        if value.is(&sentinel) {
            Ok(None)
        } else {
            Ok(Some(value))
        }
    }

    fn cast_value(
        &self,
        py: Python<'_>,
        key: &str,
        value: Py<PyAny>,
        cast: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        let Some(cast) = cast else {
            return Ok(value);
        };
        let cast_bound = cast.bind(py);
        if cast_bound.is(py.get_type::<pyo3::types::PyBool>()) {
            let raw = value.bind(py).extract::<String>()?.to_ascii_lowercase();
            return match raw.as_str() {
                "true" | "1" => Ok(true.into_pyobject(py)?.to_owned().into_any().unbind()),
                "false" | "0" => Ok(false.into_pyobject(py)?.to_owned().into_any().unbind()),
                _ => Err(PyValueError::new_err(format!(
                    "Config '{key}' has value '{raw}'. Not a valid bool.",
                ))),
            };
        }
        cast_bound
            .call1((value.bind(py),))
            .map(Bound::unbind)
            .map_err(|_| PyValueError::new_err(format!("Config '{key}' cannot be cast.")))
    }
}

#[pymethods]
impl Config {
    #[new]
    #[pyo3(signature = (env_file=None, environ=None))]
    fn new(py: Python<'_>, env_file: Option<String>, environ: Option<Py<PyAny>>) -> PyResult<Self> {
        let environ = match environ {
            Some(environ) => environ,
            None => py.import("os")?.getattr("environ")?.unbind(),
        };
        let file_values = if let Some(path) = env_file.as_deref() {
            match fs::read_to_string(path) {
                Ok(contents) => parse_env_file(&contents),
                Err(_) => HashMap::new(),
            }
        } else {
            HashMap::new()
        };
        Ok(Self {
            env_file,
            environ,
            file_values,
        })
    }

    #[pyo3(signature = (key, cast=None, default=None))]
    fn __call__(
        &self,
        py: Python<'_>,
        key: &str,
        cast: Option<Py<PyAny>>,
        default: Option<Py<PyAny>>,
    ) -> PyResult<Py<PyAny>> {
        if let Some(value) = self.get_mapping_value(py, key)? {
            return self.cast_value(py, key, value.unbind(), cast);
        }
        if let Some(value) = self.file_values.get(key) {
            let value = value.clone().into_pyobject(py)?.clone().into_any().unbind();
            return self.cast_value(py, key, value, cast);
        }
        if let Some(default) = default {
            return self.cast_value(py, key, default, cast);
        }
        Err(PyKeyError::new_err(format!(
            "Config '{key}' is missing, and has no default.",
        )))
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Config>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use pyo3::types::PyDict;

    use super::*;

    fn make_env_file(contents: &str) -> std::path::PathBuf {
        let mut path = std::env::temp_dir();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        path.push(format!("fasterapi-config-{nonce}.env"));
        fs::write(&path, contents).expect("write env file");
        path
    }

    #[test]
    fn reads_values_from_environ_mapping() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            environ.set_item("APP_NAME", "fasterapi")?;
            let config = Config::new(py, None, Some(environ.into_any().unbind()))?;
            let value = config.__call__(py, "APP_NAME", None, None)?;
            assert_eq!(value.bind(py).extract::<String>()?, "fasterapi");
            Ok(())
        })
    }

    #[test]
    fn applies_integer_cast() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            environ.set_item("PORT", "9000")?;
            let config = Config::new(py, None, Some(environ.into_any().unbind()))?;
            let value = config.__call__(
                py,
                "PORT",
                Some(py.import("builtins")?.getattr("int")?.unbind()),
                None,
            )?;
            assert_eq!(value.bind(py).extract::<i32>()?, 9000);
            Ok(())
        })
    }

    #[test]
    fn applies_bool_cast() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            environ.set_item("DEBUG", "true")?;
            let config = Config::new(py, None, Some(environ.into_any().unbind()))?;
            let value = config.__call__(
                py,
                "DEBUG",
                Some(py.get_type::<pyo3::types::PyBool>().unbind().into_any()),
                None,
            )?;
            assert!(value.bind(py).extract::<bool>()?);
            Ok(())
        })
    }

    #[test]
    fn uses_default_when_key_missing() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            let config = Config::new(py, None, Some(environ.into_any().unbind()))?;
            let default = 42i32.into_pyobject(py)?.to_owned().into_any().unbind();
            let value = config.__call__(
                py,
                "TIMEOUT",
                Some(py.import("builtins")?.getattr("int")?.unbind()),
                Some(default),
            )?;
            assert_eq!(value.bind(py).extract::<i32>()?, 42);
            Ok(())
        })
    }

    #[test]
    fn reads_values_from_env_file() -> PyResult<()> {
        let path = make_env_file("SECRET=topsecret\n");
        Python::initialize();
        let result = Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            let config = Config::new(
                py,
                Some(path.display().to_string()),
                Some(environ.into_any().unbind()),
            )?;
            let value = config.__call__(py, "SECRET", None, None)?;
            assert_eq!(value.bind(py).extract::<String>()?, "topsecret");
            Ok(())
        });
        let _ = fs::remove_file(&path);
        result
    }

    #[test]
    fn missing_key_without_default_errors() -> PyResult<()> {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let environ = PyDict::new(py);
            let config = Config::new(py, None, Some(environ.into_any().unbind()))?;
            let err = config
                .__call__(py, "MISSING", None, None)
                .expect_err("expected missing key");
            assert!(err.is_instance_of::<PyKeyError>(py));
            Ok(())
        })
    }
}
