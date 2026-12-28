use std::fmt;
use std::time::Duration;

use agent_core::{ToolCall, ToolDeclaration};
use anyhow::{Result, bail};
use bytes::Bytes;
use serde_json::Value;

pub const DEFAULT_LLM_TIMEOUT: Duration = Duration::from_secs(60);
pub const DEFAULT_GROUNDING_TIMEOUT: Duration = Duration::from_secs(20);
pub const DEFAULT_GOOGLE_AI_STUDIO_BASE_URL: &str = "https://generativelanguage.googleapis.com";
pub const DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL: &str = "https://aiplatform.googleapis.com";
pub const SUPPORTED_IMAGE_MIME_TYPES: &[&str] = &["image/jpeg", "image/png", "image/webp"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmProvider {
    OpenAiCompatible,
    GoogleAiStudio,
    GeminiPlatformExpress,
}

impl LlmProvider {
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
pub struct LlmClientConfig {
    pub provider: LlmProvider,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout: Duration,
}

impl fmt::Debug for LlmClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmClientConfig")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl LlmClientConfig {
    pub fn validate(&self) -> Result<()> {
        if self.timeout.is_zero() {
            bail!("LLM request timeout must be greater than zero");
        }

        let model = self.model.trim();
        if model.is_empty() {
            bail!("LLM model must not be empty");
        }

        match self.provider {
            LlmProvider::OpenAiCompatible => {
                let raw_url = self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        anyhow::anyhow!("openai-compatible provider requires a non-empty base_url")
                    })?;
                validate_base_url(raw_url)?;
            }
            LlmProvider::GoogleAiStudio => {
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
                        "google-ai-studio provider uses a hardcoded base_url and does not accept a custom base_url"
                    );
                }

                let has_key = self
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_key {
                    bail!("google-ai-studio provider requires a non-empty api_key");
                }
            }
            LlmProvider::GeminiPlatformExpress => {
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
                        "gemini-platform-express provider uses a hardcoded base_url and does not accept a custom base_url"
                    );
                }

                let has_key = self
                    .api_key
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_key {
                    bail!("gemini-platform-express provider requires a non-empty api_key");
                }
            }
        }

        Ok(())
    }

    pub fn effective_base_url(&self) -> String {
        match self.provider {
            LlmProvider::GoogleAiStudio => DEFAULT_GOOGLE_AI_STUDIO_BASE_URL.to_string(),
            LlmProvider::GeminiPlatformExpress => {
                DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL.to_string()
            }
            LlmProvider::OpenAiCompatible => self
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageAttachment {
    pub mime_type: String,
    pub data: Bytes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserContentPart {
    Text(String),
    Image(ImageAttachment),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantToolCall {
    pub id: Option<String>,
    pub name: String,
    pub args: Value,
    pub thought_signature: Option<String>,
}

impl AssistantToolCall {
    pub fn to_tool_call(&self) -> ToolCall {
        ToolCall {
            id: self.id.clone(),
            name: self.name.clone(),
            args: self.args.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResultMessage {
    pub call_id: Option<String>,
    pub name: String,
    pub response: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatMessage {
    User {
        parts: Vec<UserContentPart>,
    },
    Assistant {
        text: Option<String>,
        tool_calls: Vec<AssistantToolCall>,
    },
    ToolResults {
        results: Vec<ToolResultMessage>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub system_instruction: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDeclaration>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub json_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatResponse {
    pub text: Option<String>,
    pub tool_calls: Vec<AssistantToolCall>,
    pub finish_reason: Option<String>,
}

pub(crate) fn validate_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = if let Some(after) = trimmed.strip_prefix("https://") {
        after
    } else if let Some(after) = trimmed.strip_prefix("http://") {
        after
    } else {
        bail!("LLM base_url must start with http:// or https://");
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = match authority.split_once(':') {
        Some((h, _port)) => h,
        None => authority,
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        bail!("LLM base_url must contain a non-empty host");
    }

    Ok(trimmed.to_string())
}

pub(crate) fn normalize_google_model_name(model: &str) -> &str {
    let trimmed = model.trim();
    trimmed.strip_prefix("models/").unwrap_or(trimmed)
}

pub(crate) fn normalize_gemini_platform_model_name(model: &str) -> &str {
    let trimmed = model.trim();
    trimmed
        .strip_prefix("publishers/google/models/")
        .or_else(|| trimmed.strip_prefix("models/"))
        .unwrap_or(trimmed)
}

pub(crate) fn validate_image_bytes_and_mime<'a>(
    image_bytes: &[u8],
    mime_type: &'a str,
) -> Result<&'a str> {
    if image_bytes.is_empty() {
        bail!("image attachment data must not be empty");
    }
    let mime = mime_type.trim();
    if !SUPPORTED_IMAGE_MIME_TYPES.contains(&mime) {
        bail!("unsupported image mime_type: {mime}");
    }
    Ok(mime)
}
