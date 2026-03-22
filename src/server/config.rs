use pyo3::prelude::*;
use std::fmt;

#[pyclass(skip_from_py_object)]
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone)]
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
    pub timeout_notify: u64,
    #[pyo3(get, set)]
    pub limit_concurrency: Option<usize>,
    #[pyo3(get, set)]
    pub limit_max_requests: Option<usize>,
    #[pyo3(get, set)]
    pub backlog: u32,
    #[pyo3(get, set)]
    pub access_log: bool,
    #[pyo3(get, set)]
    pub interface: String,
    #[pyo3(get, set)]
    pub http: String,
    #[pyo3(get, set)]
    pub ws: String,
    #[pyo3(get, set)]
    pub proxy_headers: bool,
    #[pyo3(get, set)]
    pub forwarded_allow_ips: Option<Vec<String>>,
    #[pyo3(get, set)]
    pub root_path: String,
    #[pyo3(get, set)]
    pub server_header: bool,
    #[pyo3(get, set)]
    pub date_header: bool,
    #[pyo3(get, set)]
    pub headers: Vec<(String, String)>,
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
            timeout_notify: 30,
            limit_concurrency: None,
            limit_max_requests: None,
            backlog: 2048,
            access_log: true,
            interface: String::from("auto"),
            http: String::from("auto"),
            ws: String::from("auto"),
            proxy_headers: true,
            forwarded_allow_ips: None,
            root_path: String::new(),
            server_header: true,
            date_header: true,
            headers: Vec::new(),
        }
    }
}

struct RedactedOption<'a>(&'a Option<String>);

impl fmt::Debug for RedactedOption<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(_) => f.write_str("Some(\"[redacted]\")"),
            None => f.write_str("None"),
        }
    }
}

impl fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("workers", &self.workers)
            .field("log_level", &self.log_level)
            .field("reload", &self.reload)
            .field("ssl_keyfile", &RedactedOption(&self.ssl_keyfile))
            .field("ssl_certfile", &RedactedOption(&self.ssl_certfile))
            .field("timeout_keep_alive", &self.timeout_keep_alive)
            .field("timeout_notify", &self.timeout_notify)
            .field("limit_concurrency", &self.limit_concurrency)
            .field("limit_max_requests", &self.limit_max_requests)
            .field("backlog", &self.backlog)
            .field("access_log", &self.access_log)
            .field("interface", &self.interface)
            .field("http", &self.http)
            .field("ws", &self.ws)
            .field("proxy_headers", &self.proxy_headers)
            .field("forwarded_allow_ips", &self.forwarded_allow_ips)
            .field("root_path", &self.root_path)
            .field("server_header", &self.server_header)
            .field("date_header", &self.date_header)
            .field("headers", &self.headers)
            .finish()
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
        timeout_notify=30,
        limit_concurrency=None,
        limit_max_requests=None,
        backlog=2048,
        access_log=true,
        interface="auto",
        http="auto",
        ws="auto",
        proxy_headers=true,
        forwarded_allow_ips=None,
        root_path="",
        server_header=true,
        date_header=true,
        headers=None,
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
        timeout_notify: u64,
        limit_concurrency: Option<usize>,
        limit_max_requests: Option<usize>,
        backlog: u32,
        access_log: bool,
        interface: &str,
        http: &str,
        ws: &str,
        proxy_headers: bool,
        forwarded_allow_ips: Option<Vec<String>>,
        root_path: &str,
        server_header: bool,
        date_header: bool,
        headers: Option<Vec<(String, String)>>,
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
            timeout_notify,
            limit_concurrency,
            limit_max_requests,
            backlog,
            access_log,
            interface: interface.to_owned(),
            http: http.to_owned(),
            ws: ws.to_owned(),
            proxy_headers,
            forwarded_allow_ips,
            root_path: root_path.to_owned(),
            server_header,
            date_header,
            headers: headers.unwrap_or_default(),
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "ServerConfig(host={:?}, port={}, workers={}, log_level={:?}, reload={}, ssl_keyfile={:?}, ssl_certfile={:?}, timeout_keep_alive={}, timeout_notify={}, limit_concurrency={:?}, limit_max_requests={:?}, backlog={}, access_log={}, interface={:?}, http={:?}, ws={:?}, proxy_headers={}, forwarded_allow_ips={:?}, root_path={:?}, server_header={}, date_header={}, headers={:?})",
            self.host,
            self.port,
            self.workers,
            self.log_level,
            self.reload,
            self.ssl_keyfile,
            self.ssl_certfile,
            self.timeout_keep_alive,
            self.timeout_notify,
            self.limit_concurrency,
            self.limit_max_requests,
            self.backlog,
            self.access_log,
            self.interface,
            self.http,
            self.ws,
            self.proxy_headers,
            self.forwarded_allow_ips,
            self.root_path,
            self.server_header,
            self.date_header,
            self.headers,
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
        assert_eq!(config.timeout_notify, 30);
        assert_eq!(config.limit_concurrency, None);
        assert_eq!(config.limit_max_requests, None);
        assert_eq!(config.backlog, 2048);
        assert!(config.access_log);
        assert_eq!(config.interface, "auto");
        assert_eq!(config.http, "auto");
        assert_eq!(config.ws, "auto");
        assert!(config.proxy_headers);
        assert!(config.forwarded_allow_ips.is_none());
        assert_eq!(config.root_path, "");
        assert!(config.server_header);
        assert!(config.date_header);
        assert!(config.headers.is_empty());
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
            45,
            Some(100),
            Some(250),
            4096,
            false,
            "asgi3",
            "h11",
            "wsproto",
            false,
            Some(vec!["10.0.0.1".to_owned(), "10.0.0.2".to_owned()]),
            "/edge",
            false,
            false,
            Some(vec![
                ("x-env".to_owned(), "prod".to_owned()),
                ("x-region".to_owned(), "iad".to_owned()),
            ]),
        );
        assert_eq!(config.host, "0.0.0.0");
        assert_eq!(config.port, 9090);
        assert_eq!(config.workers, 4);
        assert_eq!(config.log_level, "debug");
        assert!(config.reload);
        assert_eq!(config.ssl_keyfile.as_deref(), Some("key.pem"));
        assert_eq!(config.ssl_certfile.as_deref(), Some("cert.pem"));
        assert_eq!(config.timeout_keep_alive, 30);
        assert_eq!(config.timeout_notify, 45);
        assert_eq!(config.limit_concurrency, Some(100));
        assert_eq!(config.limit_max_requests, Some(250));
        assert_eq!(config.backlog, 4096);
        assert!(!config.access_log);
        assert_eq!(config.interface, "asgi3");
        assert_eq!(config.http, "h11");
        assert_eq!(config.ws, "wsproto");
        assert!(!config.proxy_headers);
        assert_eq!(
            config.forwarded_allow_ips,
            Some(vec!["10.0.0.1".to_owned(), "10.0.0.2".to_owned()]),
        );
        assert_eq!(config.root_path, "/edge");
        assert!(!config.server_header);
        assert!(!config.date_header);
        assert_eq!(
            config.headers,
            vec![
                ("x-env".to_owned(), "prod".to_owned()),
                ("x-region".to_owned(), "iad".to_owned()),
            ],
        );
    }

    #[test]
    fn ssl_defaults_to_none() {
        let config = ServerConfig::default();
        assert!(config.ssl_keyfile.is_none());
        assert!(config.ssl_certfile.is_none());
    }

    #[test]
    fn repr_contains_extended_fields() {
        let config = ServerConfig::default();
        let repr = config.__repr__();
        assert!(repr.contains("127.0.0.1"));
        assert!(repr.contains("timeout_notify=30"));
        assert!(repr.contains("interface=\"auto\""));
        assert!(repr.contains("server_header=true"));
        assert!(repr.starts_with("ServerConfig("));
    }

    #[test]
    fn debug_impl_redacts_ssl_paths() {
        let config = ServerConfig::new(
            "127.0.0.1",
            8000,
            1,
            "info",
            false,
            Some("secret-key.pem".to_owned()),
            Some("secret-cert.pem".to_owned()),
            5,
            30,
            None,
            None,
            2048,
            true,
            "auto",
            "auto",
            "auto",
            true,
            None,
            "",
            true,
            true,
            None,
        );
        let debug_str = format!("{:?}", config);
        assert!(debug_str.contains("ServerConfig"));
        assert!(debug_str.contains("host: \"127.0.0.1\""));
        assert!(debug_str.contains("timeout_notify: 30"));
        assert!(debug_str.contains("ssl_keyfile: Some(\"[redacted]\")"));
        assert!(debug_str.contains("ssl_certfile: Some(\"[redacted]\")"));
        assert!(!debug_str.contains("secret-key.pem"));
        assert!(!debug_str.contains("secret-cert.pem"));
    }

    #[test]
    fn clone_produces_independent_copy() {
        let config = ServerConfig::default();
        let mut cloned = config.clone();
        cloned.port = 9999;
        cloned.root_path = "/tenant-a".to_owned();
        cloned.headers.push(("x-tenant".to_owned(), "a".to_owned()));
        assert_eq!(config.port, 8000);
        assert_eq!(config.root_path, "");
        assert!(config.headers.is_empty());
        assert_eq!(cloned.port, 9999);
        assert_eq!(cloned.root_path, "/tenant-a");
        assert_eq!(cloned.headers.len(), 1);
    }

    #[test]
    fn constructor_normalizes_missing_headers() {
        let config = ServerConfig::new(
            "127.0.0.1",
            8000,
            1,
            "info",
            false,
            None,
            None,
            5,
            30,
            None,
            None,
            2048,
            true,
            "auto",
            "auto",
            "auto",
            true,
            None,
            "",
            true,
            true,
            None,
        );
        assert!(config.headers.is_empty());
    }
}
