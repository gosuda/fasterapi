use super::{
    add_vary_header, call_asgi_app, get_header, has_header, make_message_collector, message_body,
    message_headers, message_status, message_type, messages_to_vec, remove_header, replay_messages,
    scope_headers, scope_type, send_body, send_start, upsert_header,
};
use flate2::Compression;
use flate2::write::GzEncoder;
use pyo3::prelude::*;
use std::io::Write;

const DEFAULT_EXCLUDED_CONTENT_TYPES: [&str; 1] = ["text/event-stream"];

#[pyclass]
pub struct GZipMiddleware {
    app: Py<PyAny>,
    minimum_size: usize,
    compresslevel: u32,
}

#[pymethods]
impl GZipMiddleware {
    #[new]
    #[pyo3(signature = (app, minimum_size=500, compresslevel=9))]
    fn new(app: Py<PyAny>, minimum_size: usize, compresslevel: u32) -> Self {
        Self {
            app,
            minimum_size,
            compresslevel,
        }
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        scope: Py<PyAny>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let app = self.app.clone_ref(py);
        let minimum_size = self.minimum_size;
        let compresslevel = self.compresslevel;

        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            if Python::attach(|py| scope_type(py, &scope))? != "http" {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let request_headers = Python::attach(|py| scope_headers(py, &scope))?;
            let Some(accept_encoding) = get_header(&request_headers, "accept-encoding") else {
                return call_asgi_app(&app, scope, receive, send).await;
            };
            if !accept_encoding.to_ascii_lowercase().contains("gzip") {
                return call_asgi_app(&app, scope, receive, send).await;
            }

            let (capture_send, messages) = Python::attach(make_message_collector)?;
            call_asgi_app(&app, scope, receive, capture_send).await?;
            let captured = Python::attach(|py| messages_to_vec(py, &messages))?;
            if captured.is_empty() {
                return Ok(());
            }

            let Some(first) = captured.first() else {
                return Ok(());
            };
            if Python::attach(|py| message_type(py, first))? != "http.response.start" {
                return replay_messages(&send, &captured).await;
            }

            if captured.iter().any(|message| {
                matches!(
                    Python::attach(|py| message_type(py, message)),
                    Ok(kind) if kind == "http.response.pathsend"
                )
            }) {
                return replay_messages(&send, &captured).await;
            }

            let status = Python::attach(|py| message_status(py, first))?;
            let mut headers = Python::attach(|py| message_headers(py, first))?;
            if has_header(&headers, "content-encoding") {
                return replay_messages(&send, &captured).await;
            }
            if let Some(content_type) = get_header(&headers, "content-type") {
                if DEFAULT_EXCLUDED_CONTENT_TYPES
                    .iter()
                    .any(|excluded| content_type.to_ascii_lowercase().starts_with(excluded))
                {
                    return replay_messages(&send, &captured).await;
                }
            }

            let mut body = Vec::new();
            let mut saw_body = false;
            for message in captured.iter().skip(1) {
                match Python::attach(|py| message_type(py, message))?.as_str() {
                    "http.response.body" => {
                        saw_body = true;
                        body.extend_from_slice(&Python::attach(|py| message_body(py, message))?);
                    }
                    _ => return replay_messages(&send, &captured).await,
                }
            }

            if !saw_body || body.len() < minimum_size {
                return replay_messages(&send, &captured).await;
            }

            let compressed = gzip_bytes(&body, compresslevel)?;
            add_vary_header(&mut headers, "Accept-Encoding");
            upsert_header(&mut headers, "content-encoding", "gzip");
            remove_header(&mut headers, "content-length");
            upsert_header(
                &mut headers,
                "content-length",
                &compressed.len().to_string(),
            );

            send_start(&send, status, &headers).await?;
            send_body(&send, &compressed, false).await?;
            Ok(())
        })
    }
}

fn gzip_bytes(body: &[u8], compresslevel: u32) -> PyResult<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(compresslevel));
    encoder
        .write_all(body)
        .map_err(|err| pyo3::exceptions::PyRuntimeError::new_err(err.to_string()))?;
    encoder
        .finish()
        .map_err(|err| pyo3::exceptions::PyRuntimeError::new_err(err.to_string()))
}

#[allow(dead_code)]
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<GZipMiddleware>()?;
    Ok(())
}
