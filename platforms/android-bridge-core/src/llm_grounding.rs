use std::fmt;
use std::time::Duration;

use agent_tools::{GroundingPoint, GroundingResult, ScreenGrounder};
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use live_session::tool::BoxFuture;
use platform_ports::ScreenSnapshot;
use serde_json::{Value, json};
use tracing::debug;

pub const DEFAULT_GROUNDING_TIMEOUT: Duration = Duration::from_secs(20);
pub const DEFAULT_GOOGLE_AI_STUDIO_BASE_URL: &str = "https://generativelanguage.googleapis.com";
pub const DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL: &str = "https://aiplatform.googleapis.com";

const MAX_ERROR_BODY_CHARS: usize = 300;
const SUPPORTED_MIME_TYPES: &[&str] = &["image/jpeg", "image/png", "image/webp"];

const SYSTEM_PROMPT: &str = r#"You are a precise mobile UI visual grounding assistant. Locate the requested UI element in the screenshot and return its center point in normalized coordinates on a 0 to 1000 scale, where (0, 0) is the top-left corner and (1000, 1000) is the bottom-right corner. Respond with ONLY a single JSON object and no other text: if found -> {"found": true, "x": <integer 0..1000>, "y": <integer 0..1000>}; if not visible -> {"found": false, "reason": "<brief reason>"}. Always return x first (horizontal), then y (vertical). Aim for the clickable center of the element."#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundingProvider {
    OpenAiCompatible,
    GoogleAiStudio,
    GeminiPlatformExpress,
}

impl GroundingProvider {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai-compatible" => Some(Self::OpenAiCompatible),
            "google-ai-studio" => Some(Self::GoogleAiStudio),
            "gemini-platform-express" => Some(Self::GeminiPlatformExpress),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai-compatible",
            Self::GoogleAiStudio => "google-ai-studio",
            Self::GeminiPlatformExpress => "gemini-platform-express",
        }
    }

    pub fn uses_hardcoded_base_url(&self) -> bool {
        matches!(self, Self::GoogleAiStudio | Self::GeminiPlatformExpress)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct MobileGroundingConfig {
    pub provider: GroundingProvider,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout: Duration,
}

impl fmt::Debug for MobileGroundingConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MobileGroundingConfig")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl MobileGroundingConfig {
    pub fn validate(&self) -> Result<()> {
        if self.timeout.is_zero() {
            bail!("grounding request timeout must be greater than zero");
        }

        let model = self.model.trim();
        if model.is_empty() {
            bail!("grounding model must not be empty");
        }

        match self.provider {
            GroundingProvider::OpenAiCompatible => {
                let raw_url = self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("openai-compatible grounding requires a non-empty base_url")
                    })?;
                validate_base_url(raw_url)?;
            }
            GroundingProvider::GoogleAiStudio => {
                let normalized_model = normalize_google_model_name(model);
                if normalized_model.is_empty() {
                    bail!("google-ai-studio model must not be empty");
                }
                if normalized_model
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '?' | '#' | '/'))
                {
                    bail!(
                        "google-ai-studio model must not contain whitespace, '?', '#', or '/' (after optional 'models/' prefix)"
                    );
                }

                if self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty())
                {
                    bail!(
                        "google-ai-studio grounding uses a hardcoded base_url and does not accept a custom base_url"
                    );
                }

                let has_key = self
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_key {
                    bail!("google-ai-studio grounding requires a non-empty api_key");
                }
            }
            GroundingProvider::GeminiPlatformExpress => {
                let normalized_model = normalize_gemini_platform_model_name(model);
                if normalized_model.is_empty() {
                    bail!("gemini-platform-express model must not be empty");
                }
                if normalized_model
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '?' | '#' | '/'))
                {
                    bail!(
                        "gemini-platform-express model must not contain whitespace, '?', '#', or '/' (after optional 'models/' or 'publishers/google/models/' prefix)"
                    );
                }

                if self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty())
                {
                    bail!(
                        "gemini-platform-express grounding uses a hardcoded base_url and does not accept a custom base_url"
                    );
                }

                let has_key = self
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_key {
                    bail!("gemini-platform-express grounding requires a non-empty api_key");
                }
            }
        }

        Ok(())
    }

    pub fn effective_base_url(&self) -> String {
        match self.provider {
            GroundingProvider::GoogleAiStudio => DEFAULT_GOOGLE_AI_STUDIO_BASE_URL.to_string(),
            GroundingProvider::GeminiPlatformExpress => {
                DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL.to_string()
            }
            GroundingProvider::OpenAiCompatible => self
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.trim_end_matches('/'))
                .unwrap_or("")
                .to_string(),
        }
    }
}

#[derive(Clone)]
pub struct MobileLlmGrounder {
    http: reqwest::Client,
    provider: GroundingProvider,
    base_url: String,
    model: String,
    api_key: Option<String>,
}

impl fmt::Debug for MobileLlmGrounder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MobileLlmGrounder")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl MobileLlmGrounder {
    pub fn new(config: &MobileGroundingConfig) -> Result<Self> {
        config.validate()?;
        let base_url = config.effective_base_url();
        let model = config.model.trim().to_string();
        let api_key = config
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let http = http_client::build_client(config.timeout)
            .context("failed to build mobile grounding HTTP client")?;

        Ok(Self {
            http,
            provider: config.provider,
            base_url,
            model,
            api_key,
        })
    }

    #[cfg(test)]
    fn with_base_url_for_test(mut self, base_url: String) -> Self {
        self.base_url = base_url;
        self
    }

    async fn locate_inner(
        &self,
        target: &str,
        context: Option<&str>,
        snapshot: &ScreenSnapshot,
    ) -> Result<GroundingResult> {
        validate_snapshot_request(target, snapshot)?;

        let mime_type = snapshot.mime_type.trim();
        let b64 = BASE64_STANDARD.encode(snapshot.data.as_ref());
        let user_prompt = build_user_prompt(target.trim(), context);

        let (url, body) = match self.provider {
            GroundingProvider::OpenAiCompatible => {
                let url = build_openai_endpoint(&self.base_url);
                let data_url = format!("data:{mime_type};base64,{b64}");
                let body = json!({
                    "model": self.model,
                    "temperature": 0.0,
                    "max_tokens": 512,
                    "messages": [
                        {
                            "role": "system",
                            "content": SYSTEM_PROMPT
                        },
                        {
                            "role": "user",
                            "content": [
                                {
                                    "type": "image_url",
                                    "image_url": { "url": data_url }
                                },
                                {
                                    "type": "text",
                                    "text": user_prompt
                                }
                            ]
                        }
                    ]
                });
                (url, body)
            }
            GroundingProvider::GoogleAiStudio | GroundingProvider::GeminiPlatformExpress => {
                let url = match self.provider {
                    GroundingProvider::GoogleAiStudio => {
                        build_google_ai_studio_endpoint(&self.base_url, &self.model)
                    }
                    GroundingProvider::GeminiPlatformExpress => {
                        build_gemini_platform_express_endpoint(&self.base_url, &self.model)
                    }
                    GroundingProvider::OpenAiCompatible => unreachable!(),
                };
                let body = build_gemini_generate_content_body(mime_type, &b64, &user_prompt);
                (url, body)
            }
        };

        debug!(
            provider = self.provider.as_str(),
            model = %self.model,
            has_api_key = self.api_key.is_some(),
            "sending mobile LLM grounding request"
        );

        let mut request = self.http.post(&url).json(&body);
        if let Some(api_key) = self.api_key.as_deref() {
            request = match self.provider {
                GroundingProvider::OpenAiCompatible => request.bearer_auth(api_key),
                GroundingProvider::GoogleAiStudio | GroundingProvider::GeminiPlatformExpress => {
                    request.header("x-goog-api-key", api_key)
                }
            };
        }

        let response = request
            .send()
            .await
            .context("mobile grounding HTTP request failed")?;

        let status = response.status();
        let text = response
            .text()
            .await
            .context("failed to read mobile grounding response body")?;

        if !status.is_success() {
            bail!(
                "mobile grounding request failed with HTTP status {status}: {}",
                format_error_body(&text, self.api_key.as_deref())
            );
        }

        let value: Value = serde_json::from_str(&text)
            .context("failed to parse mobile grounding JSON response envelope")?;

        let raw_text = match self.provider {
            GroundingProvider::OpenAiCompatible => extract_openai_text(&value)?,
            GroundingProvider::GoogleAiStudio | GroundingProvider::GeminiPlatformExpress => {
                extract_gemini_text(&value, self.provider.as_str())?
            }
        };

        Self::parse_grounding_response(&raw_text)
    }

    pub(crate) fn parse_grounding_response(raw: &str) -> Result<GroundingResult> {
        let without_think = strip_tag_block(raw, "think");
        let without_thought = strip_tag_block(&without_think, "thought");
        let stripped = strip_markdown_fences(without_thought.trim());
        let json_slice = extract_first_json_object(stripped)
            .context("grounding response did not contain a JSON object")?;

        let value: Value = serde_json::from_str(json_slice)
            .context("failed to parse grounding JSON object")?;
        let obj = value
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("grounding response JSON must be an object"))?;

        match obj.get("found") {
            Some(Value::Bool(false)) => {
                let reason = obj
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                Ok(GroundingResult {
                    found: false,
                    point: None,
                    reason,
                })
            }
            Some(Value::Bool(true)) | None => {
                let x = obj
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| anyhow::anyhow!("grounding response missing numeric 'x'"))?;
                let y = obj
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| anyhow::anyhow!("grounding response missing numeric 'y'"))?;

                if !x.is_finite() || !(0.0..=1000.0).contains(&x) {
                    bail!("grounding coordinate 'x' out of range [0, 1000]: {x}");
                }
                if !y.is_finite() || !(0.0..=1000.0).contains(&y) {
                    bail!("grounding coordinate 'y' out of range [0, 1000]: {y}");
                }

                Ok(GroundingResult {
                    found: true,
                    point: Some(GroundingPoint {
                        x: x / 1000.0,
                        y: y / 1000.0,
                    }),
                    reason: None,
                })
            }
            Some(other) => {
                bail!("grounding response field 'found' must be a boolean, got {other}")
            }
        }
    }
}

impl ScreenGrounder for MobileLlmGrounder {
    fn locate<'a>(
        &'a self,
        target: &'a str,
        context: Option<&'a str>,
        snapshot: &'a ScreenSnapshot,
    ) -> BoxFuture<'a, Result<GroundingResult>> {
        Box::pin(async move { self.locate_inner(target, context, snapshot).await })
    }
}

fn validate_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = if let Some(after) = trimmed.strip_prefix("https://") {
        after
    } else if let Some(after) = trimmed.strip_prefix("http://") {
        after
    } else {
        bail!("grounding base_url must start with http:// or https://");
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.split_once(':') {
        Some((h, _port)) => h,
        None => authority,
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        bail!("grounding base_url must contain a non-empty host");
    }

    Ok(trimmed.to_string())
}

fn validate_snapshot_request(target: &str, snapshot: &ScreenSnapshot) -> Result<()> {
    if target.trim().is_empty() {
        bail!("grounding target must not be empty");
    }
    if snapshot.data.is_empty() {
        bail!("grounding snapshot image data must not be empty");
    }
    let mime = snapshot.mime_type.trim();
    if !SUPPORTED_MIME_TYPES.contains(&mime) {
        bail!("unsupported grounding mime_type: {mime}");
    }
    Ok(())
}

fn normalize_google_model_name(model: &str) -> &str {
    let trimmed = model.trim();
    trimmed.strip_prefix("models/").unwrap_or(trimmed)
}

fn normalize_gemini_platform_model_name(model: &str) -> &str {
    let trimmed = model.trim();
    trimmed
        .strip_prefix("publishers/google/models/")
        .or_else(|| trimmed.strip_prefix("models/"))
        .unwrap_or(trimmed)
}

fn build_gemini_generate_content_body(mime_type: &str, b64: &str, user_prompt: &str) -> Value {
    json!({
        "systemInstruction": {
            "parts": [{ "text": SYSTEM_PROMPT }]
        },
        "contents": [
            {
                "role": "user",
                "parts": [
                    {
                        "inlineData": {
                            "mimeType": mime_type,
                            "data": b64
                        }
                    },
                    {
                        "text": user_prompt
                    }
                ]
            }
        ],
        "generationConfig": {
            "temperature": 0.0,
            "maxOutputTokens": 1024,
            "responseMimeType": "application/json"
        }
    })
}

fn build_user_prompt(target: &str, context: Option<&str>) -> String {
    match context.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ctx) => format!("Locate the UI element: {target}\nAdditional context: {ctx}"),
        None => format!("Locate the UI element: {target}"),
    }
}

fn build_openai_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

fn build_google_ai_studio_endpoint(base_url: &str, model: &str) -> String {
    let normalized_model = normalize_google_model_name(model);
    format!(
        "{}/v1beta/models/{normalized_model}:generateContent",
        base_url.trim_end_matches('/')
    )
}

fn build_gemini_platform_express_endpoint(base_url: &str, model: &str) -> String {
    let normalized_model = normalize_gemini_platform_model_name(model);
    format!(
        "{}/v1/publishers/google/models/{normalized_model}:generateContent",
        base_url.trim_end_matches('/')
    )
}

fn extract_openai_text(value: &Value) -> Result<String> {
    let content = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .context("openai-compatible response missing choices[0].message.content")?;

    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => {
            let mut segments = Vec::new();
            for part in parts {
                if part.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(segment) = part.get("text").and_then(Value::as_str)
                {
                    segments.push(segment);
                }
            }
            segments.join("\n")
        }
        _ => bail!("openai-compatible message content must be a string or array of parts"),
    };

    if text.trim().is_empty() {
        bail!("openai-compatible response contained empty text content");
    }
    Ok(text)
}

fn extract_gemini_text(value: &Value, provider_label: &str) -> Result<String> {
    let block_reason = value
        .pointer("/promptFeedback/blockReason")
        .and_then(Value::as_str);

    let Some(candidate) = value
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
    else {
        if let Some(reason) = block_reason {
            bail!("{provider_label} response returned no candidates (blockReason: {reason})");
        }
        bail!("{provider_label} response missing candidates[0]");
    };

    let finish_reason = candidate.get("finishReason").and_then(Value::as_str);

    let mut segments = Vec::new();
    if let Some(parts) = candidate
        .pointer("/content/parts")
        .and_then(Value::as_array)
    {
        for part in parts {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                segments.push(text);
            }
        }
    }

    let joined = segments.join("\n");
    if joined.trim().is_empty() {
        let mut details = Vec::new();
        if let Some(reason) = finish_reason {
            details.push(format!("finishReason: {reason}"));
        }
        if let Some(reason) = block_reason {
            details.push(format!("blockReason: {reason}"));
        }
        if details.is_empty() {
            bail!("{provider_label} response contained empty text content");
        }
        bail!(
            "{provider_label} response contained empty text content ({})",
            details.join(", ")
        );
    }

    Ok(joined)
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&open) {
        let start = cursor + rel_start;
        out.push_str(&input[cursor..start]);
        let search_from = start + open.len();
        if let Some(rel_end) = lower[search_from..].find(&close) {
            cursor = search_from + rel_end + close.len();
        } else {
            // Unclosed tag: drop remaining text inside tag.
            return out;
        }
    }

    out.push_str(&input[cursor..]);
    out
}

fn strip_markdown_fences(input: &str) -> &str {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("```") {
        let after_lang = if let Some(nl) = rest.find('\n') {
            &rest[nl + 1..]
        } else {
            rest
        };
        if let Some(end) = after_lang.rfind("```") {
            return after_lang[..end].trim();
        }
    }
    trimmed
}

fn extract_first_json_object(input: &str) -> Option<&str> {
    let start = input.find('{')?;
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (offset, &b) in bytes[start..].iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }

        match b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&input[start..start + offset + 1]);
                }
            }
            _ => {}
        }
    }

    None
}

fn format_error_body(body: &str, api_key: Option<&str>) -> String {
    let sanitized = match api_key {
        Some(key) if !key.is_empty() => body.replace(key, "[REDACTED]"),
        _ => body.to_string(),
    };
    truncate_at_char_boundary(sanitized.trim(), MAX_ERROR_BODY_CHARS)
}

fn truncate_at_char_boundary(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        None => input.to_string(),
        Some((cutoff_byte, _)) => format!("{}...", input[..cutoff_byte].trim_end()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;

    #[derive(Debug, Default)]
    struct CapturedRequest {
        path: String,
        authorization: Option<String>,
        goog_api_key: Option<String>,
        body: Vec<u8>,
    }

    async fn spawn_mock_server(
        status_line: &str,
        response_body: String,
        delay: Duration,
    ) -> (
        String,
        Arc<Mutex<Option<CapturedRequest>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(None));
        let captured_clone = Arc::clone(&captured);
        let status_line = status_line.to_string();

        let handle = tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];

            let header_end = loop {
                let Ok(n) = socket.read(&mut chunk).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };

            let header_str = std::str::from_utf8(&buf[..header_end]).unwrap();
            let mut lines = header_str.lines();
            let request_line = lines.next().unwrap_or("");
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .to_string();

            let mut content_length: usize = 0;
            let mut authorization = None;
            let mut goog_api_key = None;
            for line in lines {
                if let Some((name, val)) = line.split_once(':') {
                    let lower = name.trim().to_ascii_lowercase();
                    if lower == "content-length" {
                        content_length = val.trim().parse().unwrap_or(0);
                    } else if lower == "authorization" {
                        authorization = Some(val.trim().to_string());
                    } else if lower == "x-goog-api-key" {
                        goog_api_key = Some(val.trim().to_string());
                    }
                }
            }

            while buf.len() < header_end + content_length {
                let Ok(n) = socket.read(&mut chunk).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
            }

            let body = buf[header_end..header_end + content_length].to_vec();
            *captured_clone.lock().await = Some(CapturedRequest {
                path,
                authorization,
                goog_api_key,
                body,
            });

            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }

            let response = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        });

        (format!("http://{addr}"), captured, handle)
    }

    fn test_snapshot(mime_type: &'static str, data: &'static [u8]) -> ScreenSnapshot {
        ScreenSnapshot {
            mime_type,
            data: data.into(),
            width: 1080,
            height: 2400,
            source_width: 1080,
            source_height: 2400,
        }
    }

    #[test]
    fn provider_parse_accepts_only_canonical_ids() {
        assert_eq!(
            GroundingProvider::parse("openai-compatible"),
            Some(GroundingProvider::OpenAiCompatible)
        );
        assert_eq!(
            GroundingProvider::parse("  OPENAI-COMPATIBLE  "),
            Some(GroundingProvider::OpenAiCompatible)
        );
        assert_eq!(
            GroundingProvider::parse("google-ai-studio"),
            Some(GroundingProvider::GoogleAiStudio)
        );
        assert_eq!(
            GroundingProvider::parse("  Google-AI-Studio "),
            Some(GroundingProvider::GoogleAiStudio)
        );
        assert_eq!(
            GroundingProvider::parse("gemini-platform-express"),
            Some(GroundingProvider::GeminiPlatformExpress)
        );
        assert_eq!(
            GroundingProvider::parse("  Gemini-Platform-Express  "),
            Some(GroundingProvider::GeminiPlatformExpress)
        );
        assert_eq!(
            GroundingProvider::GeminiPlatformExpress.as_str(),
            "gemini-platform-express"
        );
        assert!(!GroundingProvider::OpenAiCompatible.uses_hardcoded_base_url());
        assert!(GroundingProvider::GoogleAiStudio.uses_hardcoded_base_url());
        assert!(GroundingProvider::GeminiPlatformExpress.uses_hardcoded_base_url());
        assert_eq!(GroundingProvider::parse("lfm3-vl"), None);
        assert_eq!(GroundingProvider::parse("holo3.1"), None);
        assert_eq!(GroundingProvider::parse("openai"), None);
        assert_eq!(GroundingProvider::parse("gemini"), None);
        assert_eq!(GroundingProvider::parse("vertex"), None);
        assert_eq!(GroundingProvider::parse("vertex-ai"), None);
        assert_eq!(GroundingProvider::parse("gemini-platform"), None);
    }

    #[test]
    fn config_validation_and_debug_redaction() {
        let openai_cfg = MobileGroundingConfig {
            provider: GroundingProvider::OpenAiCompatible,
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "gpt-4o-mini".to_string(),
            api_key: Some("secret-openai-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        openai_cfg.validate().unwrap();
        let dbg = format!("{openai_cfg:?}");
        assert!(!dbg.contains("secret-openai-key"));
        assert!(dbg.contains("[REDACTED]"));

        let google_cfg = MobileGroundingConfig {
            provider: GroundingProvider::GoogleAiStudio,
            base_url: None,
            model: "models/gemini-2.5-flash".to_string(),
            api_key: Some("secret-google-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        google_cfg.validate().unwrap();
        assert_eq!(
            google_cfg.effective_base_url(),
            DEFAULT_GOOGLE_AI_STUDIO_BASE_URL
        );

        let grounder = MobileLlmGrounder::new(&google_cfg).unwrap();
        let grounder_dbg = format!("{grounder:?}");
        assert!(!grounder_dbg.contains("secret-google-key"));
        assert!(grounder_dbg.contains("[REDACTED]"));

        // Invalid OpenAI configs
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::OpenAiCompatible,
                base_url: None,
                model: "m".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .is_err()
        );
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::OpenAiCompatible,
                base_url: Some("ftp://bad.example.com".to_string()),
                model: "m".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .is_err()
        );
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::OpenAiCompatible,
                base_url: Some("http://127.0.0.1:8080/v1".to_string()),
                model: "   ".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .is_err()
        );
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::OpenAiCompatible,
                base_url: Some("http://127.0.0.1:8080/v1".to_string()),
                model: "m".to_string(),
                api_key: None,
                timeout: Duration::ZERO,
            }
            .validate()
            .is_err()
        );

        // Invalid Google AI Studio configs
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::GoogleAiStudio,
                base_url: Some("https://proxy.example.com".to_string()),
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("key".to_string()),
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .unwrap_err()
            .to_string()
            .contains("does not accept a custom base_url")
        );
        let google_blank_url = MobileGroundingConfig {
            provider: GroundingProvider::GoogleAiStudio,
            base_url: Some("   ".to_string()),
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        google_blank_url.validate().unwrap();
        assert_eq!(
            google_blank_url.effective_base_url(),
            DEFAULT_GOOGLE_AI_STUDIO_BASE_URL
        );
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::GoogleAiStudio,
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .is_err()
        );
        for bad_model in [
            "gemini 2.5",
            "gemini?key=x",
            "gemini#frag",
            "models/a/b",
            "models/",
        ] {
            assert!(
                MobileGroundingConfig {
                    provider: GroundingProvider::GoogleAiStudio,
                    base_url: None,
                    model: bad_model.to_string(),
                    api_key: Some("key".to_string()),
                    timeout: DEFAULT_GROUNDING_TIMEOUT,
                }
                .validate()
                .is_err(),
                "expected bad model '{bad_model}' to be rejected"
            );
        }

        // Valid and invalid Gemini Platform Express configs
        let express_cfg = MobileGroundingConfig {
            provider: GroundingProvider::GeminiPlatformExpress,
            base_url: None,
            model: "publishers/google/models/gemini-2.5-flash".to_string(),
            api_key: Some("secret-express-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        express_cfg.validate().unwrap();
        assert_eq!(
            express_cfg.effective_base_url(),
            DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL
        );
        let express_dbg = format!("{express_cfg:?}");
        assert!(!express_dbg.contains("secret-express-key"));
        assert!(express_dbg.contains("[REDACTED]"));

        let express_grounder = MobileLlmGrounder::new(&express_cfg).unwrap();
        let express_grounder_dbg = format!("{express_grounder:?}");
        assert!(!express_grounder_dbg.contains("secret-express-key"));
        assert!(express_grounder_dbg.contains("[REDACTED]"));

        let express_blank_url = MobileGroundingConfig {
            provider: GroundingProvider::GeminiPlatformExpress,
            base_url: Some("   ".to_string()),
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        express_blank_url.validate().unwrap();
        assert_eq!(
            express_blank_url.effective_base_url(),
            DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL
        );

        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::GeminiPlatformExpress,
                base_url: Some("https://proxy.example.com".to_string()),
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("key".to_string()),
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .unwrap_err()
            .to_string()
            .contains("does not accept a custom base_url")
        );
        assert!(
            MobileGroundingConfig {
                provider: GroundingProvider::GeminiPlatformExpress,
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("   ".to_string()),
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .unwrap_err()
            .to_string()
            .contains("requires a non-empty api_key")
        );
        for bad_model in [
            "publishers/google/models/",
            "models/",
            "a/b",
            "m?x",
            "m#f",
            "m n",
        ] {
            assert!(
                MobileGroundingConfig {
                    provider: GroundingProvider::GeminiPlatformExpress,
                    base_url: None,
                    model: bad_model.to_string(),
                    api_key: Some("key".to_string()),
                    timeout: DEFAULT_GROUNDING_TIMEOUT,
                }
                .validate()
                .is_err(),
                "expected bad express model '{bad_model}' to be rejected"
            );
        }
    }

    #[tokio::test]
    async fn openai_compatible_without_auth_and_string_content() {
        let response_body = json!({
            "choices": [{
                "message": {
                    "content": r#"{"found": true, "x": 500, "y": 250}"#
                }
            }]
        })
        .to_string();
        let (base_url, captured, handle) =
            spawn_mock_server("HTTP/1.1 200 OK", response_body, Duration::ZERO).await;

        let grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::OpenAiCompatible,
            base_url: Some(format!("{base_url}/v1")),
            model: "local-vlm".to_string(),
            api_key: None,
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap();

        let res = grounder
            .locate("Save", Some("bottom bar"), &test_snapshot("image/png", b"png"))
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(
            res,
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.5, y: 0.25 }),
                reason: None,
            }
        );

        let req = captured.lock().await.take().unwrap();
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.authorization, None);
        let sent: Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(sent["model"], "local-vlm");
        assert!(sent.get("response_format").is_none());
        assert!(sent.get("chat_template_kwargs").is_none());
        assert_eq!(sent["messages"][0]["role"], "system");
        assert_eq!(sent["messages"][0]["content"], SYSTEM_PROMPT);
        assert_eq!(sent["messages"][1]["content"][0]["type"], "image_url");
    }

    #[tokio::test]
    async fn openai_compatible_with_bearer_auth_full_endpoint_and_array_content() {
        let response_body = json!({
            "choices": [{
                "message": {
                    "content": [
                        { "type": "text", "text": r#"{"found": true, "x": 120, "y": 880}"# }
                    ]
                }
            }]
        })
        .to_string();
        let (base_url, captured, handle) =
            spawn_mock_server("HTTP/1.1 200 OK", response_body, Duration::ZERO).await;

        let grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::OpenAiCompatible,
            base_url: Some(format!("{base_url}/v1/chat/completions")),
            model: "cloud-model".to_string(),
            api_key: Some("bearer-secret".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap();

        let res = grounder
            .locate("Send", None, &test_snapshot("image/jpeg", b"jpg"))
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(
            res,
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.12, y: 0.88 }),
                reason: None,
            }
        );

        let req = captured.lock().await.take().unwrap();
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.authorization.as_deref(), Some("Bearer bearer-secret"));
    }

    #[tokio::test]
    async fn google_ai_studio_uses_header_skips_thought_parts_and_sets_json_mime() {
        let response_body = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "thought": true, "text": "thinking about where the button is" },
                        { "text": r#"{"found": true, "x": 750, "y": 400}"# }
                    ]
                }
            }]
        })
        .to_string();
        let (base_url, captured, handle) =
            spawn_mock_server("HTTP/1.1 200 OK", response_body, Duration::ZERO).await;

        let grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::GoogleAiStudio,
            base_url: None,
            model: "models/gemini-2.5-flash".to_string(),
            api_key: Some("goog-secret-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap()
        .with_base_url_for_test(base_url);

        let res = grounder
            .locate("Search", Some("top right"), &test_snapshot("image/webp", b"webp"))
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(
            res,
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.75, y: 0.4 }),
                reason: None,
            }
        );

        let req = captured.lock().await.take().unwrap();
        assert_eq!(req.path, "/v1beta/models/gemini-2.5-flash:generateContent");
        assert!(!req.path.contains("goog-secret-key"));
        assert_eq!(req.goog_api_key.as_deref(), Some("goog-secret-key"));
        assert_eq!(req.authorization, None);
        let sent: Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(sent["systemInstruction"]["parts"][0]["text"], SYSTEM_PROMPT);
        assert_eq!(
            sent["generationConfig"]["responseMimeType"],
            "application/json"
        );
    }

    #[test]
    fn google_endpoint_uses_hardcoded_v1beta_path() {
        assert_eq!(
            build_google_ai_studio_endpoint(DEFAULT_GOOGLE_AI_STUDIO_BASE_URL, "gemini-2.5-flash"),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            build_google_ai_studio_endpoint(
                DEFAULT_GOOGLE_AI_STUDIO_BASE_URL,
                "models/gemini-2.5-flash"
            ),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
    }

    #[tokio::test]
    async fn gemini_platform_express_uses_header_skips_thought_parts_and_sets_json_mime() {
        let response_body = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "thought": true, "text": "thinking about where the button is" },
                        { "text": r#"{"found": true, "x": 320, "y": 640}"# }
                    ]
                }
            }]
        })
        .to_string();
        let (base_url, captured, handle) =
            spawn_mock_server("HTTP/1.1 200 OK", response_body, Duration::ZERO).await;

        let grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::GeminiPlatformExpress,
            base_url: None,
            model: "publishers/google/models/gemini-2.5-flash".to_string(),
            api_key: Some("express-secret-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap()
        .with_base_url_for_test(base_url);

        let res = grounder
            .locate("Menu", Some("top left"), &test_snapshot("image/jpeg", b"jpg"))
            .await
            .unwrap();
        handle.await.unwrap();

        assert_eq!(
            res,
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.32, y: 0.64 }),
                reason: None,
            }
        );

        let req = captured.lock().await.take().unwrap();
        assert_eq!(
            req.path,
            "/v1/publishers/google/models/gemini-2.5-flash:generateContent"
        );
        assert!(!req.path.contains("express-secret-key"));
        assert_eq!(req.goog_api_key.as_deref(), Some("express-secret-key"));
        assert_eq!(req.authorization, None);
        let sent: Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(sent["systemInstruction"]["parts"][0]["text"], SYSTEM_PROMPT);
        assert_eq!(
            sent["contents"][0]["parts"][0]["inlineData"]["mimeType"],
            "image/jpeg"
        );
        assert_eq!(
            sent["generationConfig"]["responseMimeType"],
            "application/json"
        );
    }

    #[test]
    fn gemini_platform_express_endpoint_uses_hardcoded_v1_publishers_path() {
        assert_eq!(
            build_gemini_platform_express_endpoint(
                DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL,
                "gemini-2.5-flash"
            ),
            "https://aiplatform.googleapis.com/v1/publishers/google/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            build_gemini_platform_express_endpoint(
                DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL,
                "models/gemini-2.5-flash"
            ),
            "https://aiplatform.googleapis.com/v1/publishers/google/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(
            build_gemini_platform_express_endpoint(
                DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL,
                "publishers/google/models/gemini-2.5-flash"
            ),
            "https://aiplatform.googleapis.com/v1/publishers/google/models/gemini-2.5-flash:generateContent"
        );
    }

    #[test]
    fn parse_grounding_response_variants_and_errors() {
        assert_eq!(
            MobileLlmGrounder::parse_grounding_response(r#"{"found": true, "x": 0, "y": 1000}"#)
                .unwrap(),
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.0, y: 1.0 }),
                reason: None,
            }
        );

        assert_eq!(
            MobileLlmGrounder::parse_grounding_response(
                r#"{"found": false, "reason": "not on screen"}"#
            )
            .unwrap(),
            GroundingResult {
                found: false,
                point: None,
                reason: Some("not on screen".to_string()),
            }
        );

        let wrapped = r#"<think>internal reasoning</think>
<thought>more reasoning</thought>
```json
Here is the answer: {"found": true, "x": 420, "y": 690}
```"#;
        assert_eq!(
            MobileLlmGrounder::parse_grounding_response(wrapped).unwrap(),
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.42, y: 0.69 }),
                reason: None,
            }
        );

        // Omitted found defaults to true when x, y present
        assert_eq!(
            MobileLlmGrounder::parse_grounding_response(r#"{"x": 250, "y": 750}"#).unwrap(),
            GroundingResult {
                found: true,
                point: Some(GroundingPoint { x: 0.25, y: 0.75 }),
                reason: None,
            }
        );

        // Out-of-range coordinates MUST error (no clamping)
        assert!(
            MobileLlmGrounder::parse_grounding_response(r#"{"found": true, "x": -1, "y": 500}"#)
                .is_err()
        );
        assert!(
            MobileLlmGrounder::parse_grounding_response(r#"{"found": true, "x": 500, "y": 1001}"#)
                .is_err()
        );
        assert!(
            MobileLlmGrounder::parse_grounding_response(r#"{"found": true, "x": 500}"#).is_err()
        );
        assert!(MobileLlmGrounder::parse_grounding_response("not json at all").is_err());
    }

    #[tokio::test]
    async fn non_2xx_redacts_api_key_and_timeout_errors() {
        let secret = "super-secret-grounding-key";
        let (base_url, _captured, handle) = spawn_mock_server(
            "HTTP/1.1 403 Forbidden",
            format!(r#"{{"error":"invalid key {secret}"}}"#),
            Duration::ZERO,
        )
        .await;

        let grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::GoogleAiStudio,
            base_url: None,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some(secret.to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap()
        .with_base_url_for_test(base_url);

        let err = grounder
            .locate("btn", None, &test_snapshot("image/png", b"png"))
            .await
            .unwrap_err();
        handle.await.unwrap();

        let msg = err.to_string();
        assert!(msg.contains("403"));
        assert!(!msg.contains(secret));
        assert!(msg.contains("[REDACTED]"));

        let express_secret = "super-secret-express-key";
        let (express_base_url, _captured, express_handle) = spawn_mock_server(
            "HTTP/1.1 401 Unauthorized",
            format!(r#"{{"error":"bad key {express_secret}"}}"#),
            Duration::ZERO,
        )
        .await;

        let express_grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::GeminiPlatformExpress,
            base_url: None,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some(express_secret.to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap()
        .with_base_url_for_test(express_base_url);

        let express_err = express_grounder
            .locate("btn", None, &test_snapshot("image/png", b"png"))
            .await
            .unwrap_err();
        express_handle.await.unwrap();

        let express_msg = express_err.to_string();
        assert!(express_msg.contains("401"));
        assert!(!express_msg.contains(express_secret));
        assert!(express_msg.contains("[REDACTED]"));

        let (slow_url, _captured, slow_handle) = spawn_mock_server(
            "HTTP/1.1 200 OK",
            json!({"choices":[{"message":{"content":r#"{"found":false}"#}}]}).to_string(),
            Duration::from_millis(250),
        )
        .await;

        let fast_grounder = MobileLlmGrounder::new(&MobileGroundingConfig {
            provider: GroundingProvider::OpenAiCompatible,
            base_url: Some(slow_url),
            model: "m".to_string(),
            api_key: None,
            timeout: Duration::from_millis(50),
        })
        .unwrap();

        let err = fast_grounder
            .locate("btn", None, &test_snapshot("image/png", b"png"))
            .await
            .unwrap_err();
        let _ = slow_handle.await;
        assert!(err.to_string().contains("mobile grounding HTTP request failed"));
    }
}
