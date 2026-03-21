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


#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn gzip_bytes_round_trips() {
        let original = b"hello world, this is a test of gzip compression";
        let compressed = gzip_bytes(original, 6).unwrap();
        // Compressed output should differ from original
        assert_ne!(&compressed[..], &original[..]);
        // Decompress and verify round-trip
        let mut decoder = GzDecoder::new(&compressed[..]);
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed).unwrap();
        assert_eq!(decompressed, original);
    }

    #[test]
    fn gzip_bytes_level_0_still_produces_valid_gzip() {
        let original = b"data at minimum compression";
        let compressed = gzip_bytes(original, 0).unwrap();
        let mut decoder = GzDecoder::new(&compressed[..]);
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed).unwrap();
        assert_eq!(decompressed, original);
    }

    #[test]
    fn gzip_bytes_level_9_compresses_more_than_level_1() {
        // Use a large enough body where compression ratio differs
        let original: Vec<u8> = b"abcdefghij".iter().copied().cycle().take(5000).collect();
        let compressed_low = gzip_bytes(&original, 1).unwrap();
        let compressed_high = gzip_bytes(&original, 9).unwrap();
        assert!(compressed_high.len() <= compressed_low.len());
    }

    #[test]
    fn gzip_bytes_empty_input() {
        let compressed = gzip_bytes(b"", 6).unwrap();
        let mut decoder = GzDecoder::new(&compressed[..]);
        let mut decompressed = Vec::new();
        decoder.read_to_end(&mut decompressed).unwrap();
        assert!(decompressed.is_empty());
    }

    #[test]
    fn gzip_bytes_output_has_gzip_magic_number() {
        let compressed = gzip_bytes(b"test", 6).unwrap();
        // Gzip magic number is 0x1f 0x8b
        assert!(compressed.len() >= 2);
        assert_eq!(compressed[0], 0x1f);
        assert_eq!(compressed[1], 0x8b);
    }
}