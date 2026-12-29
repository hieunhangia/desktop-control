pub mod retry;
pub mod util;

use std::sync::{Once, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};

pub use retry::{
    DEFAULT_HTTP_RETRY_POLICY, HttpResponseText, RetryPolicy, is_retryable_reqwest_error,
    is_retryable_status, send_with_retry,
};
pub use util::{
    extract_first_json_object, extract_first_json_value, format_redacted_error_body,
    strip_markdown_fences, strip_thinking_tags, truncate_at_char_boundary, validate_http_base_url,
};

static RUSTLS_PROVIDER_INIT: Once = Once::new();
static WEBPKI_ROOT_CERTS: OnceLock<Vec<reqwest::Certificate>> = OnceLock::new();

/// Idempotently install the `ring`-backed `rustls` default crypto provider.
pub fn ensure_rustls_crypto_provider() {
    RUSTLS_PROVIDER_INIT.call_once(|| {
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
        }
    });
}

/// Return the parsed WebPKI root certificates cached once for the lifetime of the process.
fn webpki_root_certificates() -> &'static [reqwest::Certificate] {
    WEBPKI_ROOT_CERTS
        .get_or_init(|| {
            let certs: Vec<reqwest::Certificate> = webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .map(|cert| {
                    reqwest::Certificate::from_der(cert.as_ref())
                        .expect("bundled WebPKI root certificate must be valid DER")
                })
                .collect();
            assert!(
                !certs.is_empty(),
                "bundled WebPKI root certificate store must not be empty"
            );
            certs
        })
        .as_slice()
}

/// Construct a `reqwest::ClientBuilder` configured with `rustls` (`ring`) and WebPKI roots only.
///
/// Using `tls_certs_only` prevents `reqwest` from invoking `rustls-platform-verifier` on Android.
fn client_builder(timeout: Duration) -> reqwest::ClientBuilder {
    ensure_rustls_crypto_provider();
    reqwest::Client::builder()
        .tls_backend_rustls()
        .tls_certs_only(webpki_root_certificates().iter().cloned())
        .timeout(timeout)
}

/// Build an HTTP client configured with `rustls` (`ring`), WebPKI roots, and the given timeout.
pub fn build_client(timeout: Duration) -> Result<reqwest::Client> {
    client_builder(timeout)
        .build()
        .context("failed to build HTTP client")
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[test]
    fn ensure_rustls_crypto_provider_is_idempotent() {
        ensure_rustls_crypto_provider();
        ensure_rustls_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }

    #[test]
    fn webpki_root_certificates_loads_non_empty_bundle() {
        let first = webpki_root_certificates();
        let second = webpki_root_certificates();
        assert!(first.len() > 50, "expected >50 WebPKI roots, got {}", first.len());
        assert_eq!(first.as_ptr(), second.as_ptr());
        assert_eq!(first.len(), second.len());
    }

    #[tokio::test]
    async fn build_client_handles_http_request() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await.unwrap();
            let body = "ok";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        });

        let client = build_client(Duration::from_secs(5)).unwrap();
        let resp = client
            .get(format!("http://{addr}/health"))
            .send()
            .await
            .unwrap();
        assert!(resp.status().is_success());
        assert_eq!(resp.text().await.unwrap(), "ok");
        server.await.unwrap();
    }
}
