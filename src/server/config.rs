use pyo3::prelude::*;

#[pyclass(skip_from_py_object)]
#[derive(Clone, Debug)]
pub struct ServerConfig {
    #[pyo3(get, set)]
    pub host: String,
    #[pyo3(get, set)]
    pub port: u16,
    #[pyo3(get, set)]
    pub workers: usize,
    #[pyo3(get, set)]
    pub log_level: String,
    #[pyo3(get, set)]
    pub reload: bool,
    #[pyo3(get, set)]
    pub ssl_keyfile: Option<String>,
    #[pyo3(get, set)]
    pub ssl_certfile: Option<String>,
    #[pyo3(get, set)]
    pub timeout_keep_alive: u64,
    #[pyo3(get, set)]
    pub limit_concurrency: Option<usize>,
    #[pyo3(get, set)]
    pub backlog: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: String::from("127.0.0.1"),
            port: 8000,
            workers: 1,
            log_level: String::from("info"),
            reload: false,
            ssl_keyfile: None,
            ssl_certfile: None,
            timeout_keep_alive: 5,
            limit_concurrency: None,
            backlog: 2048,
        }
    }
}

#[pymethods]
impl ServerConfig {
    #[new]
    #[pyo3(signature = (
        host="127.0.0.1",
        port=8000,
        workers=1,
        log_level="info",
        reload=false,
        ssl_keyfile=None,
        ssl_certfile=None,
        timeout_keep_alive=5,
        limit_concurrency=None,
        backlog=2048,
    ))]
    fn new(
        host: &str,
        port: u16,
        workers: usize,
        log_level: &str,
        reload: bool,
        ssl_keyfile: Option<String>,
        ssl_certfile: Option<String>,
        timeout_keep_alive: u64,
        limit_concurrency: Option<usize>,
        backlog: u32,
    ) -> Self {
        Self {
            host: host.to_owned(),
            port,
            workers,
            log_level: log_level.to_owned(),
            reload,
            ssl_keyfile,
            ssl_certfile,
            timeout_keep_alive,
            limit_concurrency,
            backlog,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "ServerConfig(host={:?}, port={}, workers={}, log_level={:?}, reload={}, ssl_keyfile={:?}, ssl_certfile={:?}, timeout_keep_alive={}, limit_concurrency={:?}, backlog={})",
            self.host,
            self.port,
            self.workers,
            self.log_level,
            self.reload,
            self.ssl_keyfile,
            self.ssl_certfile,
            self.timeout_keep_alive,
            self.limit_concurrency,
            self.backlog,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ServerConfig;

    #[test]
    fn default_matches_uvicorn_style_defaults() {
        let config = ServerConfig::default();
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, 8000);
        assert_eq!(config.workers, 1);
        assert_eq!(config.log_level, "info");
        assert!(!config.reload);
        assert_eq!(config.timeout_keep_alive, 5);
        assert_eq!(config.limit_concurrency, None);
        assert_eq!(config.backlog, 2048);
    }

    #[test]
    fn custom_values_are_stored() {
        let config = ServerConfig::new(
            "0.0.0.0",
            9090,
            4,
            "debug",
            true,
            Some("key.pem".to_owned()),
            Some("cert.pem".to_owned()),
            30,
            Some(100),
            4096,
        );
        assert_eq!(config.host, "0.0.0.0");
        assert_eq!(config.port, 9090);
        assert_eq!(config.workers, 4);
        assert_eq!(config.log_level, "debug");
        assert!(config.reload);
        assert_eq!(config.ssl_keyfile.as_deref(), Some("key.pem"));
        assert_eq!(config.ssl_certfile.as_deref(), Some("cert.pem"));
        assert_eq!(config.timeout_keep_alive, 30);
        assert_eq!(config.limit_concurrency, Some(100));
        assert_eq!(config.backlog, 4096);
    }

    #[test]
    fn ssl_defaults_to_none() {
        let config = ServerConfig::default();
        assert!(config.ssl_keyfile.is_none());
        assert!(config.ssl_certfile.is_none());
    }

    #[test]
    fn repr_contains_host_and_port() {
        let config = ServerConfig::default();
        let repr = config.__repr__();
        assert!(repr.contains("127.0.0.1"));
        assert!(repr.contains("8000"));
        assert!(repr.starts_with("ServerConfig("));
    }

    #[test]
    fn debug_impl_works() {
        let config = ServerConfig::default();
        let debug_str = format!("{:?}", config);
        assert!(debug_str.contains("ServerConfig"));
    }

    #[test]
    fn clone_produces_independent_copy() {
        let config = ServerConfig::default();
        let mut cloned = config.clone();
        cloned.port = 9999;
        assert_eq!(config.port, 8000);
        assert_eq!(cloned.port, 9999);
    }
}
