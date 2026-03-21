use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;

use anyhow::{Context, anyhow};
use tokio_rustls::TlsAcceptor;

use crate::server::config::ServerConfig;

pub fn tls_acceptor(config: &ServerConfig) -> anyhow::Result<Option<TlsAcceptor>> {
    let Some(certfile) = config.ssl_certfile.as_deref() else {
        if config.ssl_keyfile.is_some() {
            return Err(anyhow!("ssl_keyfile requires ssl_certfile"));
        }
        return Ok(None);
    };
    let keyfile = config
        .ssl_keyfile
        .as_deref()
        .ok_or_else(|| anyhow!("ssl_certfile requires ssl_keyfile"))?;

    let cert_reader = File::open(certfile)
        .with_context(|| format!("failed to open TLS certificate file {certfile}"))?;
    let mut cert_reader = BufReader::new(cert_reader);
    let certs = rustls_pemfile::certs(&mut cert_reader)
        .collect::<Result<Vec<_>, _>>()
        .with_context(|| format!("failed to parse TLS certificate chain from {certfile}"))?;
    if certs.is_empty() {
        return Err(anyhow!("no certificates found in {certfile}"));
    }

    let key_reader = File::open(keyfile)
        .with_context(|| format!("failed to open TLS private key file {keyfile}"))?;
    let mut key_reader = BufReader::new(key_reader);
    let key = rustls_pemfile::private_key(&mut key_reader)
        .with_context(|| format!("failed to parse TLS private key from {keyfile}"))?
        .ok_or_else(|| anyhow!("no private key found in {keyfile}"))?;

    let mut tls_config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .context("failed to build rustls server config")?;
    tls_config.alpn_protocols = vec![b"http/1.1".to_vec()];

    Ok(Some(TlsAcceptor::from(Arc::new(tls_config))))
}
