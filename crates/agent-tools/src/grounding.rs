use serde_json::Value;

use platform_ports::{KeyCode, MouseButton, ScreenSnapshot, parse_hold_keys_list};
use agent_core::tool::BoxFuture;
pub use llm_client::GroundingPlatformHint;
use llm_client::LlmClient;
use vlm_client::{GroundingRequest, VlmClient};
pub use vlm_client::{GroundingPoint, GroundingResult};

pub const MAX_GROUNDING_TARGET_CHARS: usize = 500;
pub const MAX_GROUNDING_CONTEXT_CHARS: usize = 500;

pub(crate) fn parse_required_target(args: &Value, field: &str) -> Result<String, String> {
    let Some(raw) = args.get(field).and_then(Value::as_str) else {
        return Err(format!(
            "Missing or invalid '{field}' argument: expected a non-empty string."
        ));
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "Invalid '{field}' argument: expected a non-empty string."
        ));
    }

    if trimmed.chars().count() > MAX_GROUNDING_TARGET_CHARS {
        return Err(format!(
            "Invalid '{field}' argument: exceeds maximum length of {MAX_GROUNDING_TARGET_CHARS} characters."
        ));
    }

    Ok(trimmed.to_string())
}

pub(crate) fn parse_optional_text(
    args: &Value,
    field: &str,
    max_chars: usize,
) -> Result<Option<String>, String> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > max_chars {
                return Err(format!(
                    "Invalid '{field}' argument: exceeds maximum length of {max_chars} characters."
                ));
            }
            Ok(Some(trimmed.to_string()))
        }
        Some(_) => Err(format!("Invalid '{field}' argument: expected a string.")),
    }
}

pub(crate) fn parse_optional_mouse_button(args: &Value) -> Result<MouseButton, String> {
    match args.get("button") {
        None | Some(Value::Null) => Ok(MouseButton::Left),
        Some(Value::String(raw)) => MouseButton::parse(raw).ok_or_else(|| {
            format!(
                "Invalid 'button' argument '{raw}': expected one of 'left', 'right', 'middle'."
            )
        }),
        Some(_) => Err(
            "Invalid 'button' argument: expected a string ('left', 'right', or 'middle')."
                .to_string(),
        ),
    }
}

pub fn parse_optional_hold_keys(args: &Value) -> Result<Vec<KeyCode>, String> {
    match args.get("hold_keys") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut raw_keys = Vec::with_capacity(items.len());
            for item in items {
                let Some(s) = item.as_str() else {
                    return Err(
                        "Invalid 'hold_keys' argument: expected an array of key name strings."
                            .to_string(),
                    );
                };
                raw_keys.push(s.to_string());
            }
            parse_hold_keys_list(&raw_keys)
                .map_err(|err| format!("Invalid 'hold_keys' argument: {err:#}"))
        }
        Some(_) => Err(
            "Invalid 'hold_keys' argument: expected an array of key name strings.".to_string(),
        ),
    }
}

pub trait ScreenGrounder: Send + Sync {
    fn locate<'a>(
        &'a self,
        target: &'a str,
        context: Option<&'a str>,
        snapshot: &'a ScreenSnapshot,
    ) -> BoxFuture<'a, anyhow::Result<GroundingResult>>;
}

pub struct VlmScreenGrounder {
    client: VlmClient,
}

impl VlmScreenGrounder {
    pub fn new(client: VlmClient) -> Self {
        Self { client }
    }
}

impl ScreenGrounder for VlmScreenGrounder {
    fn locate<'a>(
        &'a self,
        target: &'a str,
        context: Option<&'a str>,
        snapshot: &'a ScreenSnapshot,
    ) -> BoxFuture<'a, anyhow::Result<GroundingResult>> {
        Box::pin(async move {
            let req = GroundingRequest {
                target,
                context,
                image_bytes: snapshot.data.as_ref(),
                mime_type: snapshot.mime_type,
            };
            self.client.locate(&req).await
        })
    }
}

pub struct LlmScreenGrounder {
    client: LlmClient,
    platform: GroundingPlatformHint,
}

impl LlmScreenGrounder {
    pub fn new(client: LlmClient, platform: GroundingPlatformHint) -> Self {
        Self { client, platform }
    }
}

impl ScreenGrounder for LlmScreenGrounder {
    fn locate<'a>(
        &'a self,
        target: &'a str,
        context: Option<&'a str>,
        snapshot: &'a ScreenSnapshot,
    ) -> BoxFuture<'a, anyhow::Result<GroundingResult>> {
        Box::pin(async move {
            let out = self
                .client
                .locate_element(
                    target,
                    context,
                    snapshot.data.as_ref(),
                    snapshot.mime_type,
                    self.platform,
                )
                .await?;
            Ok(GroundingResult {
                found: out.found,
                point: out.x.zip(out.y).map(|(x, y)| GroundingPoint { x, y }),
                reason: out.reason,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Duration;

    use llm_client::{LlmClientConfig, LlmProvider};

    use super::*;

    fn spawn_single_response_server(response_body: String) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf);
            let raw = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            socket.write_all(raw.as_bytes()).unwrap();
            let _ = socket.flush();
        });
        (format!("http://{addr}/v1"), handle)
    }

    fn sample_snapshot() -> ScreenSnapshot {
        ScreenSnapshot {
            mime_type: "image/png",
            data: b"png".as_slice().into(),
            width: 100,
            height: 200,
            source_width: 100,
            source_height: 200,
        }
    }

    #[tokio::test]
    async fn llm_screen_grounder_maps_found_and_not_found() {
        let (url_found, h1) = spawn_single_response_server(
            serde_json::json!({
                "choices": [{
                    "message": { "content": r#"{"found": true, "x": 250, "y": 750}"# }
                }]
            })
            .to_string(),
        );
        let client_found = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(url_found),
            model: "test-model".to_string(),
            api_key: None,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        let grounder_found = LlmScreenGrounder::new(client_found, GroundingPlatformHint::Mobile);
        let res = grounder_found
            .locate("Submit", None, &sample_snapshot())
            .await
            .unwrap();
        h1.join().unwrap();
        assert_eq!(
            res,
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.25, y: 0.75 }),
                reason: None,
            }
        );

        let (url_missing, h2) = spawn_single_response_server(
            serde_json::json!({
                "choices": [{
                    "message": { "content": r#"{"found": false, "reason": "not visible"}"# }
                }]
            })
            .to_string(),
        );
        let client_missing = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(url_missing),
            model: "test-model".to_string(),
            api_key: None,
            timeout: Duration::from_secs(5),
        })
        .unwrap();
        let grounder_missing =
            LlmScreenGrounder::new(client_missing, GroundingPlatformHint::Desktop);
        let res = grounder_missing
            .locate("Missing", Some("toolbar"), &sample_snapshot())
            .await
            .unwrap();
        h2.join().unwrap();
        assert_eq!(
            res,
            GroundingResult {
                found: false,
                point: None,
                reason: Some("not visible".to_string()),
            }
        );
    }
}
