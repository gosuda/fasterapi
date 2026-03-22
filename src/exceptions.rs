use std::ffi::CString;

use pyo3::exceptions::{PyException, PyRuntimeError};
use pyo3::prelude::*;
use pyo3::types::PyString;

// ─── HTTPException ──────────────────────────────────────────────────

/// HTTP exception with status code, detail, and optional headers.
///
/// Mirrors Starlette/FastAPI `HTTPException`. Extends `Exception` so it is
/// raisable from Python (`raise HTTPException(status_code=404)`).
///
/// When `detail` is omitted the canonical HTTP phrase for `status_code` is used.
#[pyclass(extends = PyException, subclass, module = "_fasterapi")]
pub struct HTTPException {
    #[pyo3(get, set)]
    pub status_code: u16,
    #[pyo3(get, set)]
    pub detail: Py<PyAny>,
    #[pyo3(get, set)]
    pub headers: Option<Py<PyAny>>,
}

#[pymethods]
impl HTTPException {
    #[new]
    #[pyo3(signature = (status_code, detail=None, headers=None))]
    fn new(
        py: Python<'_>,
        status_code: u16,
        detail: Option<Py<PyAny>>,
        headers: Option<Py<PyAny>>,
    ) -> Self {
        let detail = detail.unwrap_or_else(|| {
            let phrase = http::StatusCode::from_u16(status_code)
                .ok()
                .and_then(|s| s.canonical_reason())
                .unwrap_or("");
            PyString::new(py, phrase).into_any().unbind()
        });
        Self {
            status_code,
            detail,
            headers,
        }
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let detail_repr = self.detail.bind(py).repr()?;
        Ok(format!(
            "HTTPException(status_code={}, detail={})",
            self.status_code,
            detail_repr.to_str()?
        ))
    }

    fn __str__(&self, py: Python<'_>) -> PyResult<String> {
        let detail_str = self.detail.bind(py).str()?;
        Ok(format!("{}: {}", self.status_code, detail_str.to_str()?))
    }
}

// ─── WebSocketException ─────────────────────────────────────────────

/// WebSocket close exception with close code and reason.
///
/// Mirrors Starlette/FastAPI `WebSocketException`. The `reason` is stored as
/// an empty string when not provided, matching Starlette semantics.
#[pyclass(extends = PyException, subclass, module = "_fasterapi")]
pub struct WebSocketException {
    #[pyo3(get, set)]
    pub code: u16,
    #[pyo3(get, set)]
    pub reason: String,
}

#[pymethods]
impl WebSocketException {
    #[new]
    #[pyo3(signature = (code=1008, reason=None))]
    fn new(code: u16, reason: Option<String>) -> Self {
        Self {
            code,
            reason: reason.unwrap_or_default(),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "WebSocketException(code={}, reason={:?})",
            self.code, self.reason
        )
    }

    fn __str__(&self) -> String {
        format!("{}: {}", self.code, self.reason)
    }
}

// ─── Validation errors ──────────────────────────────────────────────

/// Format a Python list of validation errors into a human-readable message.
///
/// Produces output like:
/// ```text
/// 2 validation errors:
///   field required
///   value is not a valid integer
/// ```
fn format_validation_errors(errors: &Py<PyAny>, py: Python<'_>) -> PyResult<String> {
    let bound = errors.bind(py);
    let len: usize = bound.len()?;
    let plural = if len == 1 { "" } else { "s" };
    let mut msg = format!("{len} validation error{plural}:\n");
    for i in 0..len {
        let item = bound.get_item(i)?;
        msg.push_str("  ");
        msg.push_str(item.str()?.to_str()?);
        msg.push('\n');
    }
    Ok(msg.trim_end().to_owned())
}

/// Generates a `#[pyclass]` validation error type that stores an error list
/// and an optional body.
///
/// All three validation error types (`RequestValidationError`,
/// `ResponseValidationError`, `WebSocketRequestValidationError`) share this
/// shape: `errors: list, *, body: Any = None` with an `errors()` accessor
/// method and a `__str__` that formats the error list.
macro_rules! validation_error {
    ($name:ident) => {
        #[pyclass(extends = PyException, subclass, module = "_fasterapi")]
        pub struct $name {
            errors_list: Py<PyAny>,
            #[pyo3(get, set)]
            pub body: Option<Py<PyAny>>,
        }

        #[pymethods]
        impl $name {
            #[new]
            #[pyo3(signature = (errors, *, body=None))]
            fn new(errors: Py<PyAny>, body: Option<Py<PyAny>>) -> Self {
                Self {
                    errors_list: errors,
                    body,
                }
            }

            /// Return the list of validation errors.
            fn errors(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
                Ok(self.errors_list.clone_ref(py))
            }

            fn __str__(&self, py: Python<'_>) -> PyResult<String> {
                format_validation_errors(&self.errors_list, py)
            }

            fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
                let errors_repr = self.errors_list.bind(py).repr()?;
                Ok(format!("{}({})", stringify!($name), errors_repr.to_str()?))
            }
        }
    };
}

validation_error!(RequestValidationError);
validation_error!(ResponseValidationError);
validation_error!(WebSocketRequestValidationError);

// ─── FastAPIError ───────────────────────────────────────────────────

/// Generic internal `FastAPI` error, equivalent to Python's
/// `class FastAPIError(RuntimeError)`.
#[pyclass(extends = PyRuntimeError, subclass, module = "_fasterapi")]
pub struct FastAPIError {
    #[pyo3(get)]
    pub message: String,
}

#[pymethods]
impl FastAPIError {
    #[new]
    fn new(message: String) -> Self {
        Self { message }
    }

    fn __str__(&self) -> &str {
        &self.message
    }

    fn __repr__(&self) -> String {
        format!("FastAPIError('{}')", self.message)
    }
}

// ─── Python-defined exception classes ────────────────────────────────
//
// PyO3's `#[pyclass(extends=PyException)]` does not support keyword
// arguments. We define all exception classes in embedded Python so they
// accept kwargs matching the vendored FastAPI API exactly.

const EXCEPTION_CLASSES: &str = r#"
# Try to import from fasterapi.exceptions first (canonical source).
# Fall back to defining inline if fasterapi.exceptions isn't available yet
# (happens during _core module initialization).
import sys as _sys

_fapi_exc = None
try:
    if 'fasterapi.exceptions' in _sys.modules:
        _fapi_exc = _sys.modules['fasterapi.exceptions']
    else:
        import importlib
        _fapi_exc = importlib.import_module('fasterapi.exceptions')
except (ImportError, AttributeError):
    pass

if _fapi_exc is not None:
    HTTPException = _fapi_exc.HTTPException
    WebSocketException = _fapi_exc.WebSocketException
    ValidationException = _fapi_exc.ValidationException
    RequestValidationError = _fapi_exc.RequestValidationError
    ResponseValidationError = _fapi_exc.ResponseValidationError
    WebSocketRequestValidationError = _fapi_exc.WebSocketRequestValidationError
    FastAPIError = _fapi_exc.FastAPIError
    DependencyScopeError = _fapi_exc.DependencyScopeError
    PydanticV1NotSupportedError = _fapi_exc.PydanticV1NotSupportedError
else:
    from http import HTTPStatus
    from starlette.exceptions import HTTPException as _StarletteHTTPException
    from starlette.exceptions import WebSocketException as _StarletteWebSocketException

    class HTTPException(_StarletteHTTPException):
        def __init__(self, status_code=500, detail=None, headers=None):
            self.status_code = status_code
            if detail is None:
                try:
                    phrase = HTTPStatus(status_code).phrase
                except ValueError:
                    phrase = ''
                self.detail = phrase
            else:
                self.detail = detail
            self.headers = headers
            super().__init__(status_code=status_code, detail=self.detail)

        def __repr__(self):
            return f'HTTPException(status_code={self.status_code}, detail={self.detail!r})'

        def __str__(self):
            return f'{self.status_code}: {self.detail}'


    class WebSocketException(_StarletteWebSocketException):
        def __init__(self, code=1008, reason=None):
            self.code = code
            self.reason = reason or ''
            super().__init__(code=code, reason=self.reason)

        def __repr__(self):
            return f'WebSocketException(code={self.code}, reason={self.reason!r})'

        def __str__(self):
            return f'{self.code}: {self.reason}'


    class ValidationException(Exception):
        def __init__(self, errors, *, endpoint_ctx=None):
            self._errors = errors
            self.endpoint_ctx = endpoint_ctx or {}
            self.endpoint_function = self.endpoint_ctx.get('function')
            self.endpoint_path = self.endpoint_ctx.get('path')
            self.endpoint_file = self.endpoint_ctx.get('file')
            self.endpoint_line = self.endpoint_ctx.get('line')
            super().__init__(str(self))

        def errors(self):
            return self._errors

        def _format_endpoint_context(self):
            if not (self.endpoint_file and self.endpoint_line and self.endpoint_function):
                if self.endpoint_path:
                    return f'\n  Endpoint: {self.endpoint_path}'
                return ''
            context = f'\n  File "{self.endpoint_file}", line {self.endpoint_line}, in {self.endpoint_function}'
            if self.endpoint_path:
                context += f'\n    {self.endpoint_path}'
            return context

        def __str__(self):
            s = 's' if len(self._errors) != 1 else ''
            message = f'{len(self._errors)} validation error{s}:\n'
            for err in self._errors:
                message += f'  {err}\n'
            message += self._format_endpoint_context()
            return message.rstrip()


    class RequestValidationError(ValidationException):
        def __init__(self, errors, *, body=None, endpoint_ctx=None):
            super().__init__(errors, endpoint_ctx=endpoint_ctx)
            self.body = body


    class ResponseValidationError(ValidationException):
        def __init__(self, errors, *, body=None, endpoint_ctx=None):
            super().__init__(errors, endpoint_ctx=endpoint_ctx)
            self.body = body


    class WebSocketRequestValidationError(ValidationException):
        def __init__(self, errors, *, endpoint_ctx=None):
            super().__init__(errors, endpoint_ctx=endpoint_ctx)


    class FastAPIError(RuntimeError):
        pass


    class DependencyScopeError(FastAPIError):
        pass


    class PydanticV1NotSupportedError(FastAPIError):
        pass


class FastAPIDeprecationWarning(UserWarning):
    pass
"#;

// ─── Default exception handlers ─────────────────────────────────────

const EXCEPTION_HANDLER_HELPER: &str = r#"
try:
    from fasterapi._core.utils import is_body_allowed_for_status_code
except ImportError:
    from fasterapi.utils import is_body_allowed_for_status_code

try:
    from fasterapi._core.encoders import jsonable_encoder
except ImportError:
    from fasterapi.encoders import jsonable_encoder

from starlette.responses import Response, JSONResponse

WS_1008_POLICY_VIOLATION = 1008


async def http_exception_handler(request, exc):
    headers = getattr(exc, "headers", None)
    if not is_body_allowed_for_status_code(exc.status_code):
        return Response(status_code=exc.status_code, headers=headers)
    return JSONResponse(
        {"detail": exc.detail}, status_code=exc.status_code, headers=headers
    )


async def request_validation_exception_handler(request, exc):
    return JSONResponse(
        status_code=422,
        content={"detail": jsonable_encoder(exc.errors())},
    )


async def websocket_request_validation_exception_handler(websocket, exc):
    await websocket.close(
        code=WS_1008_POLICY_VIOLATION, reason=jsonable_encoder(exc.errors())
    )
"#;

fn load_exception_handler_helper(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code = CString::new(EXCEPTION_HANDLER_HELPER)
        .expect("exception handler helper must not contain NUL bytes");
    let filename =
        CString::new("fasterapi_exception_handlers.py").expect("static filename must be valid");
    let name =
        CString::new("fasterapi_exception_handlers").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

fn load_exception_classes(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    let code =
        CString::new(EXCEPTION_CLASSES).expect("exception classes must not contain NUL bytes");
    let filename = CString::new("fasterapi_exceptions.py").expect("static filename must be valid");
    let name = CString::new("fasterapi_exceptions").expect("static module name must be valid");
    PyModule::from_code(py, code.as_c_str(), filename.as_c_str(), name.as_c_str())
}

// ─── Registration ───────────────────────────────────────────────────

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();

    // Register Python-defined exception classes (accept kwargs).
    let exc_mod = load_exception_classes(py)?;
    for name in [
        "HTTPException",
        "WebSocketException",
        "ValidationException",
        "RequestValidationError",
        "ResponseValidationError",
        "WebSocketRequestValidationError",
        "FastAPIError",
        "DependencyScopeError",
        "PydanticV1NotSupportedError",
        "FastAPIDeprecationWarning",
    ] {
        m.setattr(name, exc_mod.getattr(name)?)?;
    }

    // Register default exception handler functions.
    let helper = load_exception_handler_helper(py)?;
    m.setattr(
        "http_exception_handler",
        helper.getattr("http_exception_handler")?,
    )?;
    m.setattr(
        "request_validation_exception_handler",
        helper.getattr("request_validation_exception_handler")?,
    )?;
    m.setattr(
        "websocket_request_validation_exception_handler",
        helper.getattr("websocket_request_validation_exception_handler")?,
    )?;

    Ok(())
}

// ─── Tests ──────────────────────────────────────────────────────────

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use pyo3::types::PyList;

    #[test]
    fn http_exception_default_detail() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 404, None, None);
            assert_eq!(exc.status_code, 404);
            assert!(exc.headers.is_none());

            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "Not Found");
        });
    }

    #[test]
    fn http_exception_custom_detail_and_repr() {
        Python::initialize();
        Python::attach(|py| {
            let detail = PyString::new(py, "Item not found").into_any().unbind();
            let exc = HTTPException::new(py, 422, Some(detail), None);

            assert_eq!(exc.status_code, 422);
            assert_eq!(exc.__str__(py).unwrap(), "422: Item not found");

            let repr = exc.__repr__(py).unwrap();
            assert!(repr.starts_with("HTTPException(status_code=422, detail="));
            assert!(repr.contains("Item not found"));
        });
    }

    #[test]
    fn websocket_exception_defaults() {
        let exc = WebSocketException::new(1008, None);
        assert_eq!(exc.code, 1008);
        assert_eq!(exc.reason, "");
        assert_eq!(exc.__str__(), "1008: ");
    }

    #[test]
    fn websocket_exception_with_reason() {
        let exc = WebSocketException::new(1003, Some("unsupported".into()));
        assert_eq!(exc.code, 1003);
        assert_eq!(exc.reason, "unsupported");
        assert_eq!(exc.__str__(), "1003: unsupported");
        assert_eq!(
            exc.__repr__(),
            "WebSocketException(code=1003, reason=\"unsupported\")"
        );
    }

    #[test]
    fn fastapi_error_message() {
        let err = FastAPIError::new("internal failure".into());
        assert_eq!(err.__str__(), "internal failure");
        assert_eq!(err.message, "internal failure");
        assert_eq!(err.__repr__(), "FastAPIError('internal failure')");
    }

    #[test]
    fn validation_error_formatting() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["field required", "not a valid int"]).unwrap();
            let exc = RequestValidationError::new(errors.into_any().unbind(), None);

            let formatted = exc.__str__(py).unwrap();
            assert!(formatted.starts_with("2 validation errors:"));
            assert!(formatted.contains("  field required"));
            assert!(formatted.contains("  not a valid int"));

            // errors() round-trips the stored list.
            let returned = exc.errors(py).unwrap();
            let returned_len: usize = returned.bind(py).len().unwrap();
            assert_eq!(returned_len, 2);
        });
    }

    #[test]
    fn validation_error_singular() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["oops"]).unwrap();
            let exc = ResponseValidationError::new(errors.into_any().unbind(), None);

            let formatted = exc.__str__(py).unwrap();
            assert!(formatted.starts_with("1 validation error:"));
        });
    }

    #[test]
    fn http_exception_200_ok_default_detail() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 200, None, None);
            assert_eq!(exc.status_code, 200);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "OK");
        });
    }

    #[test]
    fn http_exception_500_default_detail() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 500, None, None);
            assert_eq!(exc.status_code, 500);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "Internal Server Error");
        });
    }

    #[test]
    fn http_exception_unknown_status_code() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 999, None, None);
            assert_eq!(exc.status_code, 999);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "");
        });
    }

    #[test]
    fn http_exception_with_headers() {
        Python::initialize();
        Python::attach(|py| {
            let detail = PyString::new(py, "Forbidden access").into_any().unbind();
            let headers = pyo3::types::PyDict::new(py);
            headers.set_item("X-Error", "custom").unwrap();
            let exc = HTTPException::new(py, 403, Some(detail), Some(headers.into_any().unbind()));
            assert_eq!(exc.status_code, 403);
            assert!(exc.headers.is_some());
            assert_eq!(exc.__str__(py).unwrap(), "403: Forbidden access");
        });
    }

    #[test]
    fn websocket_exception_custom_code_no_reason() {
        let exc = WebSocketException::new(1003, None);
        assert_eq!(exc.code, 1003);
        assert_eq!(exc.reason, "");
    }

    #[test]
    fn http_exception_204_no_content() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 204, None, None);
            assert_eq!(exc.status_code, 204);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "No Content");
        });
    }

    #[test]
    fn validation_error_with_body() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["field required"]).unwrap();
            let exc = RequestValidationError::new(errors.into_any().unbind(), Some(py.None()));
            assert!(exc.body.is_some());
            let returned = exc.errors(py).unwrap();
            let returned_len: usize = returned.bind(py).len().unwrap();
            assert_eq!(returned_len, 1);
        });
    }

    #[test]
    fn websocket_request_validation_error_formatting() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["bad input"]).unwrap();
            let exc = WebSocketRequestValidationError::new(errors.into_any().unbind(), None);
            let formatted = exc.__str__(py).unwrap();
            assert!(formatted.starts_with("1 validation error:"));
            assert!(formatted.contains("bad input"));
        });
    }

    #[test]
    fn response_validation_error_repr() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["err1", "err2"]).unwrap();
            let exc = ResponseValidationError::new(errors.into_any().unbind(), None);
            let repr = exc.__repr__(py).unwrap();
            assert!(repr.starts_with("ResponseValidationError("));
        });
    }

    #[test]
    fn fastapi_error_empty_message() {
        let err = FastAPIError::new(String::new());
        assert_eq!(err.__str__(), "");
        assert_eq!(err.__repr__(), "FastAPIError('')");
    }

    #[test]
    fn http_exception_301_moved_permanently() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 301, None, None);
            assert_eq!(exc.status_code, 301);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "Moved Permanently");
        });
    }

    #[test]
    fn http_exception_422_unprocessable_entity() {
        Python::initialize();
        Python::attach(|py| {
            let exc = HTTPException::new(py, 422, None, None);
            assert_eq!(exc.status_code, 422);
            let detail = exc.detail.bind(py).str().unwrap();
            assert_eq!(detail.to_str().unwrap(), "Unprocessable Entity");
        });
    }

    #[test]
    fn validation_error_empty_list() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::empty(py);
            let exc = RequestValidationError::new(errors.into_any().unbind(), None);
            let formatted = exc.__str__(py).unwrap();
            assert!(formatted.starts_with("0 validation errors:"));
        });
    }

    #[test]
    fn request_validation_error_repr_prefix() {
        Python::initialize();
        Python::attach(|py| {
            let errors = PyList::new(py, ["err"]).unwrap();
            let exc = RequestValidationError::new(errors.into_any().unbind(), None);
            let repr = exc.__repr__(py).unwrap();
            assert!(repr.starts_with("RequestValidationError("));
        });
    }
}
