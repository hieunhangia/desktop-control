use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use tracing::debug;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: usize,
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
}

pub const DEFAULT_HTTP_RETRY_POLICY: RetryPolicy = RetryPolicy {
    max_retries: 2,
    initial_backoff: Duration::from_millis(300),
    max_backoff: Duration::from_millis(2000),
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponseText {
    pub status: reqwest::StatusCode,
    pub body: String,
}

pub fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 429 | 500 | 502 | 503 | 504)
}

pub fn is_retryable_reqwest_error(err: &reqwest::Error) -> bool {
    err.is_timeout() || err.is_connect() || err.is_body()
}

fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(Duration::from_secs(secs))
}

fn backoff_delay(policy: RetryPolicy, attempt: usize, retry_after: Option<Duration>) -> Duration {
    if let Some(delay) = retry_after {
        return delay.min(policy.max_backoff);
    }
    let multiplier = 1u32.checked_shl(attempt as u32).unwrap_or(u32::MAX);
    policy
        .initial_backoff
        .saturating_mul(multiplier)
        .min(policy.max_backoff)
}

/// Send an HTTP request and read its text body, retrying transient failures per `policy`.
pub async fn send_with_retry<F>(
    policy: RetryPolicy,
    label: &str,
    mut make_request: F,
) -> Result<HttpResponseText>
where
    F: FnMut() -> reqwest::RequestBuilder,
{
    let mut attempt = 0usize;
    loop {
        let response = match make_request().send().await {
            Ok(resp) => resp,
            Err(err) => {
                if attempt < policy.max_retries && is_retryable_reqwest_error(&err) {
                    let delay = backoff_delay(policy, attempt, None);
                    debug!(
                        target = label,
                        attempt = attempt + 1,
                        max_retries = policy.max_retries,
                        delay_ms = delay.as_millis() as u64,
                        error = %err,
                        "transient HTTP request error; retrying"
                    );
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    attempt += 1;
                    continue;
                }
                return Err(err).with_context(|| format!("{label} HTTP request failed"));
            }
        };

        let status = response.status();
        let retry_after = parse_retry_after(response.headers());
        if attempt < policy.max_retries && is_retryable_status(status) {
            let delay = backoff_delay(policy, attempt, retry_after);
            debug!(
                target = label,
                status = status.as_u16(),
                attempt = attempt + 1,
                max_retries = policy.max_retries,
                delay_ms = delay.as_millis() as u64,
                "transient HTTP status; retrying"
            );
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            attempt += 1;
            continue;
        }

        let body = match response.text().await {
            Ok(text) => text,
            Err(err) => {
                if attempt < policy.max_retries && is_retryable_reqwest_error(&err) {
                    let delay = backoff_delay(policy, attempt, None);
                    debug!(
                        target = label,
                        attempt = attempt + 1,
                        max_retries = policy.max_retries,
                        delay_ms = delay.as_millis() as u64,
                        error = %err,
                        "transient HTTP body read error; retrying"
                    );
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    attempt += 1;
                    continue;
                }
                return Err(err).with_context(|| format!("failed to read {label} response body"));
            }
        };

        return Ok(HttpResponseText { status, body });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;

    struct MockResponse {
        status_line: &'static str,
        extra_headers: &'static str,
        body: &'static str,
    }

    async fn spawn_sequence_server(
        responses: Vec<MockResponse>,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);

        let handle = tokio::spawn(async move {
            loop {
                let next = queue.lock().await.pop_front();
                let Some(resp) = next else {
                    break;
                };
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let _ = socket.read(&mut buf).await;
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let raw = format!(
                    "{}\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.status_line,
                    resp.extra_headers,
                    resp.body.len(),
                    resp.body
                );
                let _ = socket.write_all(raw.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        (format!("http://{addr}/test"), hits, handle)
    }

    #[test]
    fn retryable_status_classification() {
        for code in [408, 429, 500, 502, 503, 504] {
            assert!(is_retryable_status(reqwest::StatusCode::from_u16(code).unwrap()));
        }
        for code in [200, 201, 400, 401, 403, 404, 422] {
            assert!(!is_retryable_status(reqwest::StatusCode::from_u16(code).unwrap()));
        }
    }

    #[tokio::test]
    async fn recovers_from_503_and_429_to_200() {
        let (url, hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 503 Service Unavailable",
                extra_headers: "",
                body: "busy",
            },
            MockResponse {
                status_line: "HTTP/1.1 429 Too Many Requests",
                extra_headers: "",
                body: "slow down",
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK",
                extra_headers: "",
                body: "ok",
            },
        ])
        .await;

        let client = crate::build_client(Duration::from_secs(5)).unwrap();
        let policy = RetryPolicy {
            max_retries: 2,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        };
        let res = send_with_retry(policy, "test", || client.get(&url))
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(res.status, reqwest::StatusCode::OK);
        assert_eq!(res.body, "ok");
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn stops_immediately_on_401() {
        let (url, hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 401 Unauthorized",
                extra_headers: "",
                body: "unauthorized",
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK",
                extra_headers: "",
                body: "should not reach",
            },
        ])
        .await;

        let client = crate::build_client(Duration::from_secs(5)).unwrap();
        let policy = RetryPolicy {
            max_retries: 2,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        };
        let res = send_with_retry(policy, "auth", || client.get(&url))
            .await
            .unwrap();
        handle.abort();
        assert_eq!(res.status, reqwest::StatusCode::UNAUTHORIZED);
        assert_eq!(res.body, "unauthorized");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn exhausts_retries_on_persistent_500() {
        let (url, hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 500 Internal Server Error",
                extra_headers: "",
                body: "err1",
            },
            MockResponse {
                status_line: "HTTP/1.1 500 Internal Server Error",
                extra_headers: "",
                body: "err2",
            },
            MockResponse {
                status_line: "HTTP/1.1 500 Internal Server Error",
                extra_headers: "",
                body: "err3",
            },
        ])
        .await;

        let client = crate::build_client(Duration::from_secs(5)).unwrap();
        let policy = RetryPolicy {
            max_retries: 2,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        };
        let res = send_with_retry(policy, "srv", || client.get(&url))
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(res.status, reqwest::StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(res.body, "err3");
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn respects_retry_after_clamped_to_max_backoff() {
        let (url, hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 429 Too Many Requests",
                extra_headers: "Retry-After: 5\r\n",
                body: "wait",
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK",
                extra_headers: "",
                body: "ok",
            },
        ])
        .await;

        let client = crate::build_client(Duration::from_secs(5)).unwrap();
        let policy = RetryPolicy {
            max_retries: 1,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(80),
        };
        let started = Instant::now();
        let res = send_with_retry(policy, "rl", || client.get(&url))
            .await
            .unwrap();
        let elapsed = started.elapsed();
        handle.await.unwrap();
        assert_eq!(res.status, reqwest::StatusCode::OK);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(elapsed >= Duration::from_millis(60), "elapsed={elapsed:?}");
        assert!(elapsed < Duration::from_millis(1000), "elapsed={elapsed:?}");
    }
}
