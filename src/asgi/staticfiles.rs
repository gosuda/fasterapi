use std::fs::{self, Metadata};
use std::path::{Component, Path, PathBuf};

use pyo3::exceptions::{PyKeyError, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule, PyNone};
use pyo3_async_runtimes::tokio::{future_into_py, into_future};

use crate::asgi::response::{FileResponse, Response};

fn py_none(py: Python<'_>) -> Py<PyAny> {
    PyNone::get(py).to_owned().into_any().unbind()
}

fn maybe_awaitable(py: Python<'_>, result: Bound<'_, PyAny>) -> PyResult<Option<Py<PyAny>>> {
    let inspect = py.import("inspect")?;
    let is_awaitable: bool = inspect.call_method1("isawaitable", (&result,))?.extract()?;
    if is_awaitable {
        Ok(Some(result.unbind()))
    } else {
        Ok(None)
    }
}

async fn await_python(awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let future = Python::attach(|py| into_future(awaitable.bind(py).clone()))?;
    future.await
}

fn scope_string(scope: &Bound<'_, PyDict>, key: &str) -> PyResult<String> {
    scope
        .get_item(key)?
        .ok_or_else(|| PyKeyError::new_err(key.to_owned()))?
        .extract::<String>()
}

fn get_route_path(scope: &Bound<'_, PyDict>) -> PyResult<String> {
    let path = scope_string(scope, "path")?;
    let root_path = scope
        .get_item("root_path")?
        .map(|value| value.extract::<String>())
        .transpose()?
        .unwrap_or_default();
    if root_path.is_empty() || !path.starts_with(&root_path) {
        return Ok(path);
    }

    let stripped = &path[root_path.len()..];
    if stripped.is_empty() {
        Ok(String::from("/"))
    } else {
        Ok(stripped.to_owned())
    }
}

fn safe_join(base: &Path, path: &str) -> Option<PathBuf> {
    if path.contains('\0') {
        return None;
    }

    let root = fs::canonicalize(base).ok()?;
    let mut relative = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::CurDir | Component::RootDir => {}
            Component::Normal(segment) => relative.push(segment),
            Component::ParentDir | Component::Prefix(_) => return None,
        }
    }

    let full_path = fs::canonicalize(root.join(relative)).ok()?;
    full_path.starts_with(&root).then_some(full_path)
}

fn stat_to_py(py: Python<'_>, path: &str) -> PyResult<Py<PyAny>> {
    Ok(py.import("os")?.call_method1("stat", (path,))?.unbind())
}

#[derive(Clone)]
#[pyclass(skip_from_py_object)]
pub struct StaticFiles {
    directory: PathBuf,
    packages: Option<Vec<String>>,
    html: bool,
    check_dir: bool,
}

impl StaticFiles {
    fn candidate_directories(&self) -> PyResult<Vec<PathBuf>> {
        let mut directories = Vec::new();
        if !self.directory.as_os_str().is_empty() {
            directories.push(self.directory.clone());
        }
        if let Some(packages) = &self.packages {
            let package_dirs = Python::attach(|py| -> PyResult<Vec<PathBuf>> {
                let importlib = py.import("importlib.util")?;
                let mut resolved = Vec::new();
                for package in packages {
                    let spec = importlib.call_method1("find_spec", (package,))?;
                    if spec.is_none() {
                        return Err(PyRuntimeError::new_err(format!(
                            "Package {package:?} could not be found.",
                        )));
                    }
                    let origin = spec
                        .getattr("origin")?
                        .extract::<Option<String>>()?
                        .ok_or_else(|| {
                            PyRuntimeError::new_err(format!(
                                "Package {package:?} could not be found.",
                            ))
                        })?;
                    let statics_dir = Path::new(&origin)
                        .parent()
                        .ok_or_else(|| {
                            PyRuntimeError::new_err(format!(
                                "Package {package:?} does not have a parent directory.",
                            ))
                        })?
                        .join("statics");
                    if !statics_dir.is_dir() {
                        return Err(PyRuntimeError::new_err(format!(
                            "Package {package:?} does not contain a 'statics' directory.",
                        )));
                    }
                    resolved.push(statics_dir);
                }
                Ok(resolved)
            })?;
            directories.extend(package_dirs);
        }
        Ok(directories)
    }

    fn lookup_path_internal(&self, path: &str) -> PyResult<Option<(PathBuf, Metadata)>> {
        for directory in self.candidate_directories()? {
            let Some(full_path) = safe_join(&directory, path) else {
                continue;
            };
            if let Ok(metadata) = fs::metadata(&full_path) {
                return Ok(Some((full_path, metadata)));
            }
        }
        Ok(None)
    }

    fn response_from_kwargs(
        &self,
        py: Python<'_>,
        content: &str,
        status_code: u16,
        headers: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("content", content)?;
        kwargs.set_item("status_code", status_code)?;
        kwargs.set_item("media_type", "text/plain; charset=utf-8")?;
        if let Some(headers) = headers {
            kwargs.set_item("headers", headers)?;
        }
        Ok(py.get_type::<Response>().call((), Some(&kwargs))?.unbind())
    }

    fn not_found_response(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        self.response_from_kwargs(py, "Not Found", 404, None)
    }

    fn method_not_allowed_response(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let headers = PyDict::new(py);
        headers.set_item("allow", "GET, HEAD")?;
        self.response_from_kwargs(py, "Method Not Allowed", 405, Some(&headers))
    }

    fn file_response_with_status(
        &self,
        py: Python<'_>,
        full_path: &Path,
        status_code: u16,
    ) -> PyResult<Py<PyAny>> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("path", full_path.to_string_lossy().into_owned())?;
        kwargs.set_item("status_code", status_code)?;
        Ok(py
            .get_type::<FileResponse>()
            .call((), Some(&kwargs))?
            .unbind())
    }

    fn resolve_response(&self, py: Python<'_>, scope: &Py<PyAny>) -> PyResult<Py<PyAny>> {
        let scope = scope.bind(py).cast::<PyDict>()?;
        if scope_string(scope, "type")? != "http" {
            return Err(PyRuntimeError::new_err(
                "StaticFiles only supports HTTP scopes.",
            ));
        }

        let method = scope
            .get_item("method")?
            .map(|value| value.extract::<String>())
            .transpose()?
            .unwrap_or_else(|| String::from("GET"));
        if !method.eq_ignore_ascii_case("GET") && !method.eq_ignore_ascii_case("HEAD") {
            return self.method_not_allowed_response(py);
        }

        let route_path = get_route_path(scope)?;

        if let Some((full_path, metadata)) = self.lookup_path_internal(&route_path)? {
            if metadata.is_file() {
                return self.file_response_with_status(py, &full_path, 200);
            }
            if metadata.is_dir() && self.html {
                let index_path = format!("{}/index.html", route_path.trim_end_matches('/'));
                if let Some((index_full_path, index_metadata)) =
                    self.lookup_path_internal(&index_path)?
                {
                    if index_metadata.is_file() {
                        return self.file_response_with_status(py, &index_full_path, 200);
                    }
                }
            }
        }

        if self.html {
            let not_found_path = String::from("/404.html");
            if let Some((full_path, metadata)) = self.lookup_path_internal(&not_found_path)? {
                if metadata.is_file() {
                    return self.file_response_with_status(py, &full_path, 404);
                }
            }
        }

        self.not_found_response(py)
    }
}

#[pymethods]
impl StaticFiles {
    #[new]
    #[pyo3(signature = (*, directory=None, packages=None, html=false, check_dir=true))]
    fn new(
        directory: Option<String>,
        packages: Option<Vec<String>>,
        html: bool,
        check_dir: bool,
    ) -> PyResult<Self> {
        let directory = directory.map_or_else(PathBuf::new, PathBuf::from);
        if check_dir && !directory.as_os_str().is_empty() {
            if !directory.exists() {
                return Err(PyRuntimeError::new_err(format!(
                    "Directory '{}' does not exist.",
                    directory.display()
                )));
            }
            if !directory.is_dir() {
                return Err(PyRuntimeError::new_err(format!(
                    "Path '{}' is not a directory.",
                    directory.display()
                )));
            }
        }
        Ok(Self {
            directory,
            packages,
            html,
            check_dir,
        })
    }

    #[getter]
    fn directory(&self) -> String {
        self.directory.to_string_lossy().into_owned()
    }

    #[getter]
    fn packages(&self) -> Option<Vec<String>> {
        self.packages.clone()
    }

    #[getter]
    fn html(&self) -> bool {
        self.html
    }

    #[getter]
    fn check_dir(&self) -> bool {
        self.check_dir
    }

    fn lookup_path(&self, py: Python<'_>, path: String) -> PyResult<(String, Py<PyAny>)> {
        let Some((full_path, _metadata)) = self.lookup_path_internal(&path)? else {
            return Ok((String::new(), py_none(py)));
        };
        let display = full_path.to_string_lossy().into_owned();
        Ok((display.clone(), stat_to_py(py, &display)?))
    }

    fn file_response(
        &self,
        py: Python<'_>,
        full_path: String,
        _stat_result: Py<PyAny>,
        _scope: Py<PyAny>,
    ) -> PyResult<Py<PyAny>> {
        self.file_response_with_status(py, Path::new(&full_path), 200)
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.clone();
        let scope_obj = scope.clone_ref(py);
        let receive_obj = receive.clone_ref(py);
        let send_obj = send.clone_ref(py);
        future_into_py(py, async move {
            let response = Python::attach(|py| app.resolve_response(py, &scope_obj))?;
            let awaitable = Python::attach(|py| {
                let result = response.bind(py).call1((
                    scope_obj.clone_ref(py),
                    receive_obj.clone_ref(py),
                    send_obj.clone_ref(py),
                ))?;
                maybe_awaitable(py, result)
            })?;
            if let Some(awaitable) = awaitable {
                let _ = await_python(awaitable).await?;
            }
            Python::attach(|py| Ok(py_none(py)))
        })
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<StaticFiles>()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempTree {
        root: PathBuf,
    }

    impl TempTree {
        fn new() -> Self {
            let unique = format!(
                "fasterapi-staticfiles-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("system time before unix epoch")
                    .as_nanos()
            );
            let root = std::env::temp_dir().join(unique);
            fs::create_dir_all(&root).expect("failed to create temp tree");
            Self { root }
        }

        fn write(&self, relative: &str, contents: &[u8]) {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("failed to create parent directories");
            }
            fs::write(path, contents).expect("failed to write test file");
        }

        fn display(&self) -> String {
            self.root.to_string_lossy().into_owned()
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn build_scope(
        py: Python<'_>,
        path: &str,
        root_path: &str,
        method: &str,
    ) -> PyResult<Py<PyAny>> {
        let scope = PyDict::new(py);
        scope.set_item("type", "http")?;
        scope.set_item("path", path)?;
        scope.set_item("root_path", root_path)?;
        scope.set_item("method", method)?;
        Ok(scope.into_any().unbind())
    }

    fn resolve_response(
        py: Python<'_>,
        app: &StaticFiles,
        path: &str,
        root_path: &str,
        method: &str,
    ) -> PyResult<Py<PyAny>> {
        let scope = build_scope(py, path, root_path, method)?;
        app.resolve_response(py, &scope)
    }

    fn response_status(py: Python<'_>, response: &Py<PyAny>) -> PyResult<u16> {
        response.bind(py).getattr("status_code")?.extract()
    }

    fn response_body<'py>(
        py: Python<'py>,
        response: &'py Py<PyAny>,
    ) -> PyResult<Bound<'py, pyo3::types::PyBytes>> {
        Ok(response
            .bind(py)
            .getattr("body")?
            .cast_into::<pyo3::types::PyBytes>()?)
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_lookup_path_finds_existing_file() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("hello.txt", b"hello world");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let (full_path, stat_result) = app.lookup_path(py, String::from("/hello.txt"))?;
            assert!(full_path.ends_with("hello.txt"));
            assert!(!stat_result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_lookup_path_rejects_directory_traversal() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("public.txt", b"visible");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let (full_path, stat_result) = app.lookup_path(py, String::from("../secret.txt"))?;
            assert!(full_path.is_empty());
            assert!(stat_result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_new_rejects_missing_directory_when_checking() {
        Python::initialize();
        Python::attach(|_py| {
            let missing = std::env::temp_dir().join(format!(
                "fasterapi-staticfiles-missing-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .expect("system time before unix epoch")
                    .as_nanos()
            ));
            assert!(
                StaticFiles::new(
                    Some(missing.to_string_lossy().into_owned()),
                    None,
                    false,
                    true,
                )
                .is_err(),
            );
        });
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_call_serves_existing_file() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("hello.txt", b"hello world");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let response = resolve_response(py, &app, "/hello.txt", "", "GET")?;
            assert_eq!(response_status(py, &response)?, 200);
            assert_eq!(response_body(py, &response)?.as_bytes(), b"hello world");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_call_returns_404_for_missing_file() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let response = resolve_response(py, &app, "/missing.txt", "", "GET")?;
            assert_eq!(response_status(py, &response)?, 404);
            assert_eq!(response_body(py, &response)?.as_bytes(), b"Not Found");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_call_serves_index_html_for_directory() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("docs/index.html", b"<h1>Docs</h1>");
            let app = StaticFiles::new(Some(tree.display()), None, true, true)?;
            let response = resolve_response(py, &app, "/docs/", "", "GET")?;
            assert_eq!(response_status(py, &response)?, 200);
            assert_eq!(response_body(py, &response)?.as_bytes(), b"<h1>Docs</h1>");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_call_honors_root_path_mounts() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("assets/app.css", b"body {}\n");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let response = resolve_response(py, &app, "/static/assets/app.css", "/static", "GET")?;
            assert_eq!(response_status(py, &response)?, 200);
            assert_eq!(response_body(py, &response)?.as_bytes(), b"body {}\n");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    #[cfg(feature = "testing")]
    fn staticfiles_call_uses_custom_404_html_in_html_mode() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("404.html", b"<p>missing</p>");
            let app = StaticFiles::new(Some(tree.display()), None, true, true)?;
            let response = resolve_response(py, &app, "/missing", "", "GET")?;
            assert_eq!(response_status(py, &response)?, 404);
            assert_eq!(response_body(py, &response)?.as_bytes(), b"<p>missing</p>");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn test_rejects_directory_traversal() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("public.txt", b"visible");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let (full_path, stat_result) = app.lookup_path(py, String::from("../secret.txt"))?;
            assert!(full_path.is_empty());
            assert!(stat_result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn test_rejects_null_byte() {
        Python::initialize();
        Python::attach(|py| -> PyResult<()> {
            let tree = TempTree::new();
            tree.write("public.txt", b"visible");
            let app = StaticFiles::new(Some(tree.display()), None, false, true)?;
            let (full_path, stat_result) =
                app.lookup_path(py, String::from("/public.txt\0suffix"))?;
            assert!(full_path.is_empty());
            assert!(stat_result.bind(py).is_none());
            Ok(())
        })
        .unwrap();
    }
}
