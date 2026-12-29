use std::fmt;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use bytes::Bytes;
use http_client::{DEFAULT_HTTP_RETRY_POLICY, RetryPolicy, build_client, send_with_retry};
use reqwest::header::CONTENT_TYPE;
use serde_json::{Map, Value, json};
use tracing::debug;

use crate::grounding::{
    GroundingPlatformHint, LlmGroundingOutput, build_grounding_chat_request,
    parse_grounding_response,
};
use crate::types::{
    AssistantToolCall, ChatMessage, ChatRequest, ChatResponse, LlmClientConfig, LlmProvider,
    LlmResponseFormatError, ToolResultMessage, UserContentPart,
    normalize_gemini_platform_model_name, normalize_google_model_name,
    validate_image_bytes_and_mime,
};

const MAX_ERROR_BODY_CHARS: usize = 300;

fn format_err(msg: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(LlmResponseFormatError(msg.into()))
}

#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    provider: LlmProvider,
    base_url: String,
    model: String,
    api_key: Option<String>,
    retry_policy: RetryPolicy,
}

impl fmt::Debug for LlmClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LlmClient")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("retry_policy", &self.retry_policy)
            .finish()
    }
}

impl LlmClient {
    pub fn new(config: &LlmClientConfig) -> Result<Self> {
        config.validate()?;
        let base_url = config.effective_base_url();
        let model = config.model.trim().to_string();
        let api_key = config
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let http = build_client(config.timeout).context("failed to build LLM HTTP client")?;

        Ok(Self {
            http,
            provider: config.provider,
            base_url,
            model,
            api_key,
            retry_policy: DEFAULT_HTTP_RETRY_POLICY,
        })
    }

    pub fn with_retry_policy(mut self, policy: RetryPolicy) -> Self {
        self.retry_policy = policy;
        self
    }

    pub fn provider(&self) -> LlmProvider {
        self.provider
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    #[cfg(test)]
    pub(crate) fn with_base_url_for_test(mut self, base_url: String) -> Self {
        self.base_url = base_url;
        self
    }

    pub async fn chat(&self, req: &ChatRequest) -> Result<ChatResponse> {
        validate_chat_request(req)?;

        let (url, body) = match self.provider {
            LlmProvider::OpenAiCompatible => {
                let url = build_openai_endpoint(&self.base_url);
                let body = build_openai_request_body(&self.model, req)?;
                (url, body)
            }
            LlmProvider::GoogleAiStudio => {
                let url = build_google_ai_studio_endpoint(&self.base_url, &self.model);
                let body = build_gemini_request_body(req)?;
                (url, body)
            }
            LlmProvider::GeminiPlatformExpress => {
                let url = build_gemini_platform_express_endpoint(&self.base_url, &self.model);
                let body = build_gemini_request_body(req)?;
                (url, body)
            }
        };

        let body_bytes =
            Bytes::from(serde_json::to_vec(&body).context("failed to serialize LLM request body")?);

        debug!(
            provider = self.provider.as_str(),
            model = %self.model,
            has_api_key = self.api_key.is_some(),
            message_count = req.messages.len(),
            tool_count = req.tools.len(),
            "sending LLM chat request"
        );

        let res = send_with_retry(self.retry_policy, "LLM", || {
            let mut request = self
                .http
                .post(&url)
                .header(CONTENT_TYPE, "application/json")
                .body(body_bytes.clone());
            if let Some(api_key) = self.api_key.as_deref() {
                request = match self.provider {
                    LlmProvider::OpenAiCompatible => request.bearer_auth(api_key),
                    LlmProvider::GoogleAiStudio | LlmProvider::GeminiPlatformExpress => {
                        request.header("x-goog-api-key", api_key)
                    }
                };
            }
            request
        })
        .await?;

        if !res.status.is_success() {
            bail!(
                "LLM request failed with HTTP status {}: {}",
                res.status,
                http_client::format_redacted_error_body(
                    &res.body,
                    self.api_key.as_deref(),
                    MAX_ERROR_BODY_CHARS
                )
            );
        }

        let value: Value = serde_json::from_str(&res.body)
            .map_err(|err| format_err(format!("failed to parse LLM JSON response envelope: {err}")))?;

        match self.provider {
            LlmProvider::OpenAiCompatible => parse_openai_response(&value),
            LlmProvider::GoogleAiStudio | LlmProvider::GeminiPlatformExpress => {
                parse_gemini_response(&value, self.provider.as_str())
            }
        }
    }

    pub async fn locate_element(
        &self,
        target: &str,
        context: Option<&str>,
        image_bytes: &[u8],
        mime_type: &str,
        platform: GroundingPlatformHint,
    ) -> Result<LlmGroundingOutput> {
        let req = build_grounding_chat_request(
            target,
            context,
            image_bytes,
            mime_type,
            platform,
            self.provider,
        )?;
        let resp = self.chat(&req).await?;
        let text = resp
            .text
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format_err("grounding response did not contain text content"))?;
        parse_grounding_response(text)
    }
}

fn validate_chat_request(req: &ChatRequest) -> Result<()> {
    if req.messages.is_empty() {
        bail!("LLM chat request must contain at least one message");
    }
    for message in &req.messages {
        match message {
            ChatMessage::User { parts } => {
                if parts.is_empty() {
                    bail!("LLM user message must contain at least one part");
                }
                let mut has_non_blank_text = false;
                let mut has_image = false;
                for part in parts {
                    match part {
                        UserContentPart::Text(text) => {
                            if !text.trim().is_empty() {
                                has_non_blank_text = true;
                            }
                        }
                        UserContentPart::Image(img) => {
                            validate_image_bytes_and_mime(img.data.as_ref(), &img.mime_type)?;
                            has_image = true;
                        }
                    }
                }
                if !has_non_blank_text && !has_image {
                    bail!("LLM user message must contain non-blank text or an image attachment");
                }
            }
            ChatMessage::Assistant { text, tool_calls } => {
                let has_text = text.as_deref().is_some_and(|t| !t.trim().is_empty());
                if !has_text && tool_calls.is_empty() {
                    bail!("LLM assistant message must contain non-blank text or tool calls");
                }
            }
            ChatMessage::ToolResults { results } => {
                if results.is_empty() {
                    bail!("LLM tool results message must contain at least one result");
                }
            }
        }
    }
    Ok(())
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

fn build_openai_request_body(model: &str, req: &ChatRequest) -> Result<Value> {
    let mut messages = Vec::new();

    if let Some(system) = req
        .system_instruction
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        messages.push(json!({
            "role": "system",
            "content": system,
        }));
    }

    let mut turn_idx = 0usize;
    let mut last_assistant_call_ids: Vec<String> = Vec::new();

    for msg in &req.messages {
        match msg {
            ChatMessage::User { parts } => {
                last_assistant_call_ids.clear();
                let mut content = Vec::with_capacity(parts.len());
                for part in parts {
                    match part {
                        UserContentPart::Text(text) => {
                            content.push(json!({
                                "type": "text",
                                "text": text,
                            }));
                        }
                        UserContentPart::Image(img) => {
                            let mime = img.mime_type.trim();
                            let encoded_len = base64::encoded_len(img.data.len(), true)
                                .context("LLM image payload too large to base64-encode")?;
                            let mut data_url = String::with_capacity(
                                "data:".len() + mime.len() + ";base64,".len() + encoded_len,
                            );
                            data_url.push_str("data:");
                            data_url.push_str(mime);
                            data_url.push_str(";base64,");
                            BASE64_STANDARD.encode_string(img.data.as_ref(), &mut data_url);
                            content.push(json!({
                                "type": "image_url",
                                "image_url": { "url": data_url },
                            }));
                        }
                    }
                }
                if let Some(prev) = messages.last_mut()
                    && prev.get("role").and_then(Value::as_str) == Some("user")
                    && let Some(prev_content) = prev.get_mut("content").and_then(Value::as_array_mut)
                {
                    prev_content.extend(content);
                } else {
                    messages.push(json!({
                        "role": "user",
                        "content": content,
                    }));
                }
            }
            ChatMessage::Assistant { text, tool_calls } => {
                last_assistant_call_ids.clear();
                let mut obj = Map::new();
                obj.insert("role".to_string(), json!("assistant"));
                match text {
                    Some(t) => {
                        obj.insert("content".to_string(), json!(t));
                    }
                    None if !tool_calls.is_empty() => {
                        obj.insert("content".to_string(), Value::Null);
                    }
                    None => {
                        obj.insert("content".to_string(), json!(""));
                    }
                }
                if !tool_calls.is_empty() {
                    let mut serialized_calls = Vec::with_capacity(tool_calls.len());
                    for (idx, tc) in tool_calls.iter().enumerate() {
                        let id = tc
                            .id
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("call_{turn_idx}_{idx}"));
                        last_assistant_call_ids.push(id.clone());
                        let arguments = serde_json::to_string(&tc.args).with_context(|| {
                            format!("failed to serialize tool call arguments for '{}'", tc.name)
                        })?;
                        serialized_calls.push(json!({
                            "id": id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": arguments,
                            }
                        }));
                    }
                    turn_idx += 1;
                    obj.insert("tool_calls".to_string(), Value::Array(serialized_calls));
                }
                messages.push(Value::Object(obj));
            }
            ChatMessage::ToolResults { results } => {
                for (idx, result) in results.iter().enumerate() {
                    messages.push(serialize_openai_tool_result(
                        turn_idx,
                        idx,
                        &last_assistant_call_ids,
                        result,
                    )?);
                }
                last_assistant_call_ids.clear();
            }
        }
    }

    let mut body = Map::new();
    body.insert("model".to_string(), json!(model));
    body.insert("messages".to_string(), Value::Array(messages));
    if let Some(temperature) = req.temperature {
        body.insert("temperature".to_string(), json!(temperature));
    }
    if let Some(max_tokens) = req.max_tokens {
        body.insert("max_tokens".to_string(), json!(max_tokens));
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|decl| {
                json!({
                    "type": "function",
                    "function": {
                        "name": decl.name,
                        "description": decl.description,
                        "parameters": decl.parameters,
                    }
                })
            })
            .collect();
        body.insert("tools".to_string(), Value::Array(tools));
    }
    if req.json_mode && req.tools.is_empty() {
        body.insert(
            "response_format".to_string(),
            json!({ "type": "json_object" }),
        );
    }

    Ok(Value::Object(body))
}

fn serialize_openai_tool_result(
    turn_idx: usize,
    idx: usize,
    last_assistant_call_ids: &[String],
    result: &ToolResultMessage,
) -> Result<Value> {
    let call_id = result
        .call_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| last_assistant_call_ids.get(idx).cloned())
        .unwrap_or_else(|| format!("call_orphan_{turn_idx}_{idx}"));
    let content = serde_json::to_string(&result.response).with_context(|| {
        format!(
            "failed to serialize tool result payload for '{}'",
            result.name
        )
    })?;
    Ok(json!({
        "role": "tool",
        "tool_call_id": call_id,
        "name": result.name,
        "content": content,
    }))
}

fn is_gemini_tool_result_turn(entry: &Value) -> bool {
    entry.get("role").and_then(Value::as_str) == Some("user")
        && entry
            .get("parts")
            .and_then(Value::as_array)
            .is_some_and(|parts| parts.iter().any(|p| p.get("functionResponse").is_some()))
}

fn push_gemini_user_parts(contents: &mut Vec<Value>, g_parts: Vec<Value>, is_tool_result: bool) {
    if let Some(prev) = contents.last_mut()
        && prev.get("role").and_then(Value::as_str) == Some("user")
        && is_gemini_tool_result_turn(prev) == is_tool_result
        && let Some(prev_parts) = prev.get_mut("parts").and_then(Value::as_array_mut)
    {
        prev_parts.extend(g_parts);
    } else {
        contents.push(json!({
            "role": "user",
            "parts": g_parts,
        }));
    }
}

fn build_gemini_request_body(req: &ChatRequest) -> Result<Value> {
    let mut body = Map::new();

    if let Some(system) = req
        .system_instruction
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        body.insert(
            "systemInstruction".to_string(),
            json!({
                "parts": [{ "text": system }]
            }),
        );
    }

    let mut contents = Vec::with_capacity(req.messages.len());
    for msg in &req.messages {
        match msg {
            ChatMessage::User { parts } => {
                let mut g_parts = Vec::with_capacity(parts.len());
                for part in parts {
                    match part {
                        UserContentPart::Text(text) => {
                            g_parts.push(json!({ "text": text }));
                        }
                        UserContentPart::Image(img) => {
                            let mime = img.mime_type.trim();
                            let encoded_len = base64::encoded_len(img.data.len(), true)
                                .context("LLM image payload too large to base64-encode")?;
                            let mut b64 = String::with_capacity(encoded_len);
                            BASE64_STANDARD.encode_string(img.data.as_ref(), &mut b64);
                            g_parts.push(json!({
                                "inlineData": {
                                    "mimeType": mime,
                                    "data": b64,
                                }
                            }));
                        }
                    }
                }
                push_gemini_user_parts(&mut contents, g_parts, false);
            }
            ChatMessage::Assistant { text, tool_calls } => {
                let mut g_parts = Vec::new();
                if let Some(t) = text
                    && (!t.trim().is_empty() || tool_calls.is_empty())
                {
                    g_parts.push(json!({ "text": t }));
                }
                for tc in tool_calls {
                    let mut fc = json!({
                        "name": tc.name,
                        "args": tc.args,
                    });
                    if let Some(id) = tc.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                        fc["id"] = json!(id);
                    }
                    let mut part = json!({ "functionCall": fc });
                    if let Some(sig) = tc.thought_signature.as_deref() {
                        part["thoughtSignature"] = json!(sig);
                    }
                    g_parts.push(part);
                }
                contents.push(json!({
                    "role": "model",
                    "parts": g_parts,
                }));
            }
            ChatMessage::ToolResults { results } => {
                let mut g_parts = Vec::with_capacity(results.len());
                for result in results {
                    let response = if result.response.is_object() {
                        result.response.clone()
                    } else {
                        json!({ "result": result.response })
                    };
                    let mut fr = json!({
                        "name": result.name,
                        "response": response,
                    });
                    if let Some(id) = result
                        .call_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        fr["id"] = json!(id);
                    }
                    g_parts.push(json!({ "functionResponse": fr }));
                }
                push_gemini_user_parts(&mut contents, g_parts, true);
            }
        }
    }
    body.insert("contents".to_string(), Value::Array(contents));

    if !req.tools.is_empty() {
        body.insert(
            "tools".to_string(),
            json!([{
                "functionDeclarations": req.tools,
            }]),
        );
    }

    let mut generation_config = Map::new();
    if let Some(temperature) = req.temperature {
        generation_config.insert("temperature".to_string(), json!(temperature));
    }
    if let Some(max_tokens) = req.max_tokens {
        generation_config.insert("maxOutputTokens".to_string(), json!(max_tokens));
    }
    if req.json_mode && req.tools.is_empty() {
        generation_config.insert("responseMimeType".to_string(), json!("application/json"));
    }
    if !generation_config.is_empty() {
        body.insert(
            "generationConfig".to_string(),
            Value::Object(generation_config),
        );
    }

    Ok(Value::Object(body))
}

fn parse_openai_response(value: &Value) -> Result<ChatResponse> {
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .ok_or_else(|| format_err("openai-compatible response missing choices[0]"))?;

    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(str::to_string);

    let message = choice
        .get("message")
        .ok_or_else(|| format_err("openai-compatible response missing choices[0].message"))?;

    let text = match message.get("content") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => (!s.trim().is_empty()).then(|| s.clone()),
        Some(Value::Array(parts)) => {
            let mut segments = Vec::new();
            for part in parts {
                if part.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(segment) = part.get("text").and_then(Value::as_str)
                {
                    segments.push(segment);
                }
            }
            let joined = segments.join("\n");
            (!joined.trim().is_empty()).then_some(joined)
        }
        Some(_) => {
            return Err(format_err(
                "openai-compatible message content must be a string or array of parts",
            ));
        }
    };

    let mut tool_calls = Vec::new();
    if let Some(raw_calls) = message.get("tool_calls").and_then(Value::as_array) {
        for call in raw_calls {
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string);
            let name = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    format_err("openai-compatible tool call missing function.name")
                })?
                .to_string();
            let args = match call.pointer("/function/arguments") {
                None | Some(Value::Null) => json!({}),
                Some(Value::String(raw_args)) if raw_args.trim().is_empty() => json!({}),
                Some(Value::String(raw_args)) => serde_json::from_str::<Value>(raw_args).map_err(
                    |err| {
                        format_err(format!(
                            "failed to parse openai-compatible tool call arguments JSON for '{name}': {err}"
                        ))
                    },
                )?,
                Some(other) => {
                    return Err(format_err(format!(
                        "openai-compatible tool call arguments for '{name}' must be a JSON string, got {other}"
                    )));
                }
            };
            tool_calls.push(AssistantToolCall {
                id,
                name,
                args,
                thought_signature: None,
            });
        }
    }

    if text.is_none() && tool_calls.is_empty() {
        return Err(format_err(
            "openai-compatible response contained neither text content nor tool calls",
        ));
    }

    Ok(ChatResponse {
        text,
        tool_calls,
        finish_reason,
    })
}

fn parse_gemini_response(value: &Value, provider_label: &str) -> Result<ChatResponse> {
    let block_reason = value
        .pointer("/promptFeedback/blockReason")
        .and_then(Value::as_str);

    let Some(candidate) = value
        .get("candidates")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
    else {
        if let Some(reason) = block_reason {
            return Err(format_err(format!(
                "{provider_label} response returned no candidates (blockReason: {reason})"
            )));
        }
        return Err(format_err(format!(
            "{provider_label} response missing candidates[0]"
        )));
    };

    let finish_reason = candidate
        .get("finishReason")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut text_segments = Vec::new();
    let mut tool_calls = Vec::new();

    if let Some(parts) = candidate
        .pointer("/content/parts")
        .and_then(Value::as_array)
    {
        for part in parts {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(t) = part.get("text").and_then(Value::as_str) {
                text_segments.push(t);
            }
            if let Some(fc) = part.get("functionCall").and_then(Value::as_object) {
                let name = fc
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        format_err(format!("{provider_label} functionCall missing name"))
                    })?
                    .to_string();
                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                let id = fc.get("id").and_then(Value::as_str).map(str::to_string);
                let thought_signature = part
                    .get("thoughtSignature")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                tool_calls.push(AssistantToolCall {
                    id,
                    name,
                    args,
                    thought_signature,
                });
            }
        }
    }

    let joined = text_segments.join("\n");
    let text = (!joined.trim().is_empty()).then_some(joined);

    if text.is_none() && tool_calls.is_empty() {
        let mut details = Vec::new();
        if let Some(reason) = finish_reason.as_deref() {
            details.push(format!("finishReason: {reason}"));
        }
        if let Some(reason) = block_reason {
            details.push(format!("blockReason: {reason}"));
        }
        if details.is_empty() {
            return Err(format_err(format!(
                "{provider_label} response contained neither text content nor tool calls"
            )));
        }
        return Err(format_err(format!(
            "{provider_label} response contained neither text content nor tool calls ({})",
            details.join(", ")
        )));
    }

    Ok(ChatResponse {
        text,
        tool_calls,
        finish_reason,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use agent_core::ToolDeclaration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;
    use crate::grounding::build_grounding_system_prompt;
    use crate::types::{
        DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL, DEFAULT_GOOGLE_AI_STUDIO_BASE_URL,
        DEFAULT_GROUNDING_TIMEOUT, DEFAULT_LLM_TIMEOUT, ImageAttachment,
    };

    #[derive(Debug, Default)]
    struct CapturedRequest {
        path: String,
        authorization: Option<String>,
        goog_api_key: Option<String>,
        body: Vec<u8>,
    }

    struct MockResponse {
        status_line: String,
        body: String,
        delay: Duration,
    }

    async fn spawn_sequence_server(
        responses: Vec<MockResponse>,
    ) -> (
        String,
        Arc<Mutex<Vec<CapturedRequest>>>,
        Arc<AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured);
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
                captured_clone.lock().await.push(CapturedRequest {
                    path,
                    authorization,
                    goog_api_key,
                    body,
                });
                hits_clone.fetch_add(1, Ordering::SeqCst);

                if !resp.delay.is_zero() {
                    tokio::time::sleep(resp.delay).await;
                }

                let raw = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.status_line,
                    resp.body.len(),
                    resp.body
                );
                let _ = socket.write_all(raw.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        (format!("http://{addr}"), captured, hits, handle)
    }

    fn fast_retry_policy() -> RetryPolicy {
        RetryPolicy {
            max_retries: 2,
            initial_backoff: Duration::from_millis(5),
            max_backoff: Duration::from_millis(20),
        }
    }

    fn sample_tool() -> ToolDeclaration {
        ToolDeclaration {
            name: "get_weather".to_string(),
            description: "Fetch weather".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "city": { "type": "string" } },
                "required": ["city"]
            }),
        }
    }

    #[test]
    fn provider_parse_and_helpers() {
        assert_eq!(
            LlmProvider::parse("openai-compatible"),
            Some(LlmProvider::OpenAiCompatible)
        );
        assert_eq!(
            LlmProvider::parse("  OPENAI-COMPATIBLE  "),
            Some(LlmProvider::OpenAiCompatible)
        );
        assert_eq!(
            LlmProvider::parse("google-ai-studio"),
            Some(LlmProvider::GoogleAiStudio)
        );
        assert_eq!(
            LlmProvider::parse("  Google-AI-Studio "),
            Some(LlmProvider::GoogleAiStudio)
        );
        assert_eq!(
            LlmProvider::parse("gemini-platform-express"),
            Some(LlmProvider::GeminiPlatformExpress)
        );
        assert_eq!(
            LlmProvider::parse("  Gemini-Platform-Express  "),
            Some(LlmProvider::GeminiPlatformExpress)
        );
        assert_eq!(LlmProvider::OpenAiCompatible.as_str(), "openai-compatible");
        assert_eq!(LlmProvider::GoogleAiStudio.as_str(), "google-ai-studio");
        assert_eq!(
            LlmProvider::GeminiPlatformExpress.as_str(),
            "gemini-platform-express"
        );
        assert!(!LlmProvider::OpenAiCompatible.uses_hardcoded_base_url());
        assert!(LlmProvider::GoogleAiStudio.uses_hardcoded_base_url());
        assert!(LlmProvider::GeminiPlatformExpress.uses_hardcoded_base_url());
        for bad in [
            "lfm3-vl",
            "holo3.1",
            "openai",
            "gemini",
            "vertex",
            "vertex-ai",
            "gemini-platform",
        ] {
            assert_eq!(LlmProvider::parse(bad), None);
        }
        assert_eq!(DEFAULT_LLM_TIMEOUT, Duration::from_secs(60));
        assert_eq!(DEFAULT_GROUNDING_TIMEOUT, Duration::from_secs(20));
    }

    #[test]
    fn config_validation_and_debug_redaction_all_providers() {
        let openai_cfg = LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "gpt-4o-mini".to_string(),
            api_key: Some("secret-openai-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        openai_cfg.validate().unwrap();
        let dbg = format!("{openai_cfg:?}");
        assert!(!dbg.contains("secret-openai-key"));
        assert!(dbg.contains("[REDACTED]"));

        let google_cfg = LlmClientConfig {
            provider: LlmProvider::GoogleAiStudio,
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
        let google_client = LlmClient::new(&google_cfg).unwrap();
        assert_eq!(google_client.provider(), LlmProvider::GoogleAiStudio);
        assert_eq!(google_client.model(), "models/gemini-2.5-flash");
        assert!(!format!("{google_client:?}").contains("secret-google-key"));
        assert!(format!("{google_client:?}").contains("[REDACTED]"));

        let express_cfg = LlmClientConfig {
            provider: LlmProvider::GeminiPlatformExpress,
            base_url: Some("   ".to_string()),
            model: "publishers/google/models/gemini-2.5-flash".to_string(),
            api_key: Some("secret-express-key".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };
        express_cfg.validate().unwrap();
        assert_eq!(
            express_cfg.effective_base_url(),
            DEFAULT_GEMINI_PLATFORM_EXPRESS_BASE_URL
        );
        let express_client = LlmClient::new(&express_cfg).unwrap();
        assert!(!format!("{express_client:?}").contains("secret-express-key"));
        assert!(format!("{express_client:?}").contains("[REDACTED]"));

        // Invalid OpenAI configs
        for bad in [
            LlmClientConfig {
                provider: LlmProvider::OpenAiCompatible,
                base_url: None,
                model: "m".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            },
            LlmClientConfig {
                provider: LlmProvider::OpenAiCompatible,
                base_url: Some("ftp://bad.example.com".to_string()),
                model: "m".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            },
            LlmClientConfig {
                provider: LlmProvider::OpenAiCompatible,
                base_url: Some("http://bad host:8080".to_string()),
                model: "m".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            },
            LlmClientConfig {
                provider: LlmProvider::OpenAiCompatible,
                base_url: Some("http://127.0.0.1:8080/v1".to_string()),
                model: "   ".to_string(),
                api_key: None,
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            },
            LlmClientConfig {
                provider: LlmProvider::OpenAiCompatible,
                base_url: Some("http://127.0.0.1:8080/v1".to_string()),
                model: "m".to_string(),
                api_key: None,
                timeout: Duration::ZERO,
            },
        ] {
            assert!(bad.validate().is_err());
        }

        // Invalid Google AI Studio & Gemini Platform Express configs
        for provider in [
            LlmProvider::GoogleAiStudio,
            LlmProvider::GeminiPlatformExpress,
        ] {
            assert!(
                LlmClientConfig {
                    provider,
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
                LlmClientConfig {
                    provider,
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
            for bad_model in ["gemini 2.5", "m?x", "m#f", "models/a/b", "models/"] {
                assert!(
                    LlmClientConfig {
                        provider,
                        base_url: None,
                        model: bad_model.to_string(),
                        api_key: Some("key".to_string()),
                        timeout: DEFAULT_GROUNDING_TIMEOUT,
                    }
                    .validate()
                    .is_err(),
                    "expected bad model '{bad_model}' for {provider:?}"
                );
            }
        }
        assert!(
            LlmClientConfig {
                provider: LlmProvider::GeminiPlatformExpress,
                base_url: None,
                model: "publishers/google/models/".to_string(),
                api_key: Some("key".to_string()),
                timeout: DEFAULT_GROUNDING_TIMEOUT,
            }
            .validate()
            .is_err()
        );
    }

    #[tokio::test]
    async fn openai_multimodal_chat_tool_roundtrip_and_malformed_args() {
        let (base_url, captured, _hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "content": null,
                            "tool_calls": [
                                {
                                    "id": "call_weather_1",
                                    "type": "function",
                                    "function": {
                                        "name": "get_weather",
                                        "arguments": r#"{"city":"Hanoi"}"#
                                    }
                                },
                                {
                                    "type": "function",
                                    "function": {
                                        "name": "ping",
                                        "arguments": "   "
                                    }
                                }
                            ]
                        }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "choices": [{
                        "finish_reason": "stop",
                        "message": {
                            "content": [
                                { "type": "text", "text": "Sunny 30C in Hanoi" }
                            ]
                        }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "choices": [{
                        "finish_reason": "tool_calls",
                        "message": {
                            "content": null,
                            "tool_calls": [{
                                "id": "bad_call",
                                "type": "function",
                                "function": {
                                    "name": "get_weather",
                                    "arguments": "{not valid json"
                                }
                            }]
                        }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
        ])
        .await;

        let client = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(format!("{base_url}/v1/chat/completions")),
            model: "local-llm".to_string(),
            api_key: Some("openai-bearer".to_string()),
            timeout: DEFAULT_LLM_TIMEOUT,
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy());

        // Turn 1: multimodal user message + tool declaration -> tool_calls response with null content
        let req1 = ChatRequest {
            system_instruction: Some("Be helpful.".to_string()),
            messages: vec![ChatMessage::User {
                parts: vec![
                    UserContentPart::Image(ImageAttachment {
                        mime_type: "image/png".to_string(),
                        data: Bytes::from_static(b"png-bytes"),
                    }),
                    UserContentPart::Text("Check weather".to_string()),
                ],
            }],
            tools: vec![sample_tool()],
            temperature: Some(0.0),
            max_tokens: Some(256),
            json_mode: true,
        };
        let resp1 = client.chat(&req1).await.unwrap();
        assert_eq!(resp1.text, None);
        assert_eq!(resp1.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(resp1.tool_calls.len(), 2);
        assert_eq!(resp1.tool_calls[0].id.as_deref(), Some("call_weather_1"));
        assert_eq!(resp1.tool_calls[0].args, json!({ "city": "Hanoi" }));
        assert_eq!(
            resp1.tool_calls[0].to_tool_call(),
            agent_core::ToolCall {
                id: Some("call_weather_1".to_string()),
                name: "get_weather".to_string(),
                args: json!({ "city": "Hanoi" }),
            }
        );
        assert_eq!(resp1.tool_calls[1].name, "ping");
        assert_eq!(resp1.tool_calls[1].args, json!({}));

        // Turn 2: echo Assistant tool_calls + ToolResults -> final text array response
        let req2 = ChatRequest {
            system_instruction: None,
            messages: vec![
                req1.messages[0].clone(),
                ChatMessage::Assistant {
                    text: None,
                    tool_calls: resp1.tool_calls.clone(),
                },
                ChatMessage::ToolResults {
                    results: vec![
                        ToolResultMessage {
                            call_id: Some("call_weather_1".to_string()),
                            name: "get_weather".to_string(),
                            response: json!({ "temp_c": 30 }),
                        },
                        ToolResultMessage {
                            call_id: None,
                            name: "ping".to_string(),
                            response: json!("pong"),
                        },
                    ],
                },
            ],
            tools: vec![sample_tool()],
            temperature: None,
            max_tokens: None,
            json_mode: false,
        };
        let resp2 = client.chat(&req2).await.unwrap();
        assert_eq!(resp2.text.as_deref(), Some("Sunny 30C in Hanoi"));
        assert_eq!(resp2.finish_reason.as_deref(), Some("stop"));
        assert!(resp2.tool_calls.is_empty());

        // Turn 3: malformed JSON arguments must error
        let err = client.chat(&req1).await.unwrap_err();
        assert!(
            err.to_string()
                .contains("failed to parse openai-compatible tool call arguments JSON")
        );

        handle.await.unwrap();

        let reqs = captured.lock().await;
        assert_eq!(reqs[0].path, "/v1/chat/completions");
        assert_eq!(reqs[0].authorization.as_deref(), Some("Bearer openai-bearer"));
        let body1: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert!(body1.get("response_format").is_none());
        assert_eq!(body1["messages"][0]["role"], "system");
        assert_eq!(body1["messages"][1]["content"][0]["type"], "image_url");
        assert_eq!(body1["messages"][1]["content"][1]["type"], "text");
        assert_eq!(body1["tools"][0]["type"], "function");
        assert_eq!(body1["tools"][0]["function"]["name"], "get_weather");

        let body2: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(body2["messages"][1]["role"], "assistant");
        assert_eq!(body2["messages"][1]["tool_calls"][0]["id"], "call_weather_1");
        assert_eq!(body2["messages"][1]["tool_calls"][1]["id"], "call_0_1");
        assert_eq!(body2["messages"][2]["role"], "tool");
        assert_eq!(body2["messages"][2]["tool_call_id"], "call_weather_1");
        assert_eq!(body2["messages"][3]["role"], "tool");
        assert_eq!(body2["messages"][3]["tool_call_id"], "call_0_1");
    }

    #[tokio::test]
    async fn gemini_ai_studio_and_express_multimodal_tool_roundtrip_and_block_reason() {
        let (base_url, captured, _hits, handle) = spawn_sequence_server(vec![
            // 1. AI Studio: thought text skipped, functionCall + thoughtSignature returned
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "candidates": [{
                        "finishReason": "STOP",
                        "content": {
                            "parts": [
                                { "thought": true, "text": "internal thought" },
                                {
                                    "functionCall": {
                                        "name": "get_weather",
                                        "args": { "city": "Saigon" }
                                    },
                                    "thoughtSignature": "sig-abc-123"
                                }
                            ]
                        }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
            // 2. Gemini Platform Express: receives echoed thoughtSignature + wrapped non-object tool result
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "candidates": [{
                        "finishReason": "STOP",
                        "content": {
                            "parts": [
                                { "text": "Done!" }
                            ]
                        }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
            // 3. blockReason with no candidates
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "promptFeedback": { "blockReason": "SAFETY" }
                })
                .to_string(),
                delay: Duration::ZERO,
            },
        ])
        .await;

        let ai_studio = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::GoogleAiStudio,
            base_url: None,
            model: "models/gemini-2.5-flash".to_string(),
            api_key: Some("goog-key".to_string()),
            timeout: DEFAULT_LLM_TIMEOUT,
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy())
        .with_base_url_for_test(base_url.clone());

        let req1 = ChatRequest {
            system_instruction: Some("Sys".to_string()),
            messages: vec![ChatMessage::User {
                parts: vec![
                    UserContentPart::Image(ImageAttachment {
                        mime_type: "image/webp".to_string(),
                        data: Bytes::from_static(b"webp"),
                    }),
                    UserContentPart::Text("Weather?".to_string()),
                ],
            }],
            tools: vec![sample_tool()],
            temperature: Some(0.0),
            max_tokens: Some(1024),
            json_mode: true,
        };
        let resp1 = ai_studio.chat(&req1).await.unwrap();
        assert_eq!(resp1.text, None);
        assert_eq!(resp1.tool_calls.len(), 1);
        assert_eq!(resp1.tool_calls[0].name, "get_weather");
        assert_eq!(
            resp1.tool_calls[0].thought_signature.as_deref(),
            Some("sig-abc-123")
        );

        let express = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::GeminiPlatformExpress,
            base_url: None,
            model: "publishers/google/models/gemini-2.5-flash".to_string(),
            api_key: Some("express-key".to_string()),
            timeout: DEFAULT_LLM_TIMEOUT,
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy())
        .with_base_url_for_test(base_url);

        let req2 = ChatRequest {
            system_instruction: None,
            messages: vec![
                req1.messages[0].clone(),
                ChatMessage::Assistant {
                    text: None,
                    tool_calls: resp1.tool_calls.clone(),
                },
                ChatMessage::ToolResults {
                    results: vec![ToolResultMessage {
                        call_id: None,
                        name: "get_weather".to_string(),
                        response: json!("rainy"),
                    }],
                },
            ],
            tools: vec![sample_tool()],
            temperature: None,
            max_tokens: None,
            json_mode: false,
        };
        let resp2 = express.chat(&req2).await.unwrap();
        assert_eq!(resp2.text.as_deref(), Some("Done!"));

        let err = express.chat(&req1).await.unwrap_err();
        assert!(err.to_string().contains("blockReason: SAFETY"));

        handle.await.unwrap();

        let reqs = captured.lock().await;
        assert_eq!(
            reqs[0].path,
            "/v1beta/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(reqs[0].goog_api_key.as_deref(), Some("goog-key"));
        assert_eq!(reqs[0].authorization, None);
        let body1: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(
            body1["contents"][0]["parts"][0]["inlineData"]["mimeType"],
            "image/webp"
        );
        assert!(body1["tools"][0]["functionDeclarations"].is_array());
        // json_mode + tools must NOT emit responseMimeType
        assert!(body1["generationConfig"].get("responseMimeType").is_none());

        assert_eq!(
            reqs[1].path,
            "/v1/publishers/google/models/gemini-2.5-flash:generateContent"
        );
        assert_eq!(reqs[1].goog_api_key.as_deref(), Some("express-key"));
        let body2: Value = serde_json::from_slice(&reqs[1].body).unwrap();
        assert_eq!(
            body2["contents"][1]["parts"][0]["thoughtSignature"],
            "sig-abc-123"
        );
        assert_eq!(
            body2["contents"][2]["parts"][0]["functionResponse"]["response"],
            json!({ "result": "rainy" })
        );
    }

    #[tokio::test]
    async fn locate_element_and_grounding_prompt_and_parser() {
        assert!(build_grounding_system_prompt(GroundingPlatformHint::Mobile).contains("mobile UI"));
        assert!(
            build_grounding_system_prompt(GroundingPlatformHint::Desktop).contains("desktop UI")
        );

        let req = build_grounding_chat_request(
            "Save",
            Some("bottom bar"),
            b"png",
            "image/png",
            GroundingPlatformHint::Desktop,
            LlmProvider::OpenAiCompatible,
        )
        .unwrap();
        assert_eq!(req.max_tokens, Some(512));
        assert!(req.json_mode);
        let ChatMessage::User { parts } = &req.messages[0] else {
            panic!("expected user message");
        };
        assert!(matches!(parts[0], UserContentPart::Image(_)));
        assert!(matches!(parts[1], UserContentPart::Text(_)));

        let g_req = build_grounding_chat_request(
            "Save",
            None,
            b"jpg",
            "image/jpeg",
            GroundingPlatformHint::Mobile,
            LlmProvider::GoogleAiStudio,
        )
        .unwrap();
        assert_eq!(g_req.max_tokens, Some(1024));

        assert_eq!(
            parse_grounding_response(r#"{"found": true, "x": 0, "y": 1000}"#).unwrap(),
            LlmGroundingOutput {
                found: true,
                x: Some(0.0),
                y: Some(1.0),
                reason: None,
            }
        );
        assert_eq!(
            parse_grounding_response(r#"{"found": false, "reason": "hidden"}"#).unwrap(),
            LlmGroundingOutput {
                found: false,
                x: None,
                y: None,
                reason: Some("hidden".to_string()),
            }
        );
        let wrapped = "<THINK>reasoning</THINK>\n<thought>more</thought>\n```json\n{\"x\": 420, \"y\": 690}\n```";
        assert_eq!(
            parse_grounding_response(wrapped).unwrap(),
            LlmGroundingOutput {
                found: true,
                x: Some(0.42),
                y: Some(0.69),
                reason: None,
            }
        );
        // Unclosed think tag drops tail -> fails to find JSON
        assert!(parse_grounding_response("<think>{\"found\": true, \"x\": 10, \"y\": 20}").is_err());
        // Out-of-range coordinates rejected (no clamping)
        assert!(parse_grounding_response(r#"{"found": true, "x": -1, "y": 500}"#).is_err());
        assert!(parse_grounding_response(r#"{"found": true, "x": 500, "y": 1001}"#).is_err());
        assert!(parse_grounding_response(r#"{"found": true, "x": 500}"#).is_err());

        // locate_element end-to-end with Google AI Studio sets responseMimeType
        let (base_url, captured, _hits, handle) = spawn_sequence_server(vec![MockResponse {
            status_line: "HTTP/1.1 200 OK".to_string(),
            body: json!({
                "candidates": [{
                    "content": {
                        "parts": [
                            { "text": r#"{"found": true, "x": 750, "y": 400}"# }
                        ]
                    }
                }]
            })
            .to_string(),
            delay: Duration::ZERO,
        }])
        .await;

        let client = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::GoogleAiStudio,
            base_url: None,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("k".to_string()),
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy())
        .with_base_url_for_test(base_url);

        let out = client
            .locate_element("Search", None, b"webp", "image/webp", GroundingPlatformHint::Mobile)
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(
            out,
            LlmGroundingOutput {
                found: true,
                x: Some(0.75),
                y: Some(0.4),
                reason: None,
            }
        );
        let reqs = captured.lock().await;
        let body: Value = serde_json::from_slice(&reqs[0].body).unwrap();
        assert_eq!(
            body["generationConfig"]["responseMimeType"],
            "application/json"
        );
    }

    #[tokio::test]
    async fn retries_503_to_200_stops_on_401_redacts_secret_and_times_out() {
        // 1. 503 -> 200 retry succeeds
        let (base_url, _captured, hits, handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 503 Service Unavailable".to_string(),
                body: "busy".to_string(),
                delay: Duration::ZERO,
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: json!({
                    "choices": [{
                        "message": { "content": "recovered" }
                    }]
                })
                .to_string(),
                delay: Duration::ZERO,
            },
        ])
        .await;

        let client = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(base_url),
            model: "m".to_string(),
            api_key: None,
            timeout: Duration::from_secs(5),
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy());

        let req = ChatRequest {
            messages: vec![ChatMessage::User {
                parts: vec![UserContentPart::Text("hi".to_string())],
            }],
            ..Default::default()
        };
        let resp = client.chat(&req).await.unwrap();
        handle.await.unwrap();
        assert_eq!(resp.text.as_deref(), Some("recovered"));
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // 2. 401 does NOT retry, redacts api_key, and truncates long body to 300 chars
        let secret = "super-secret-llm-key";
        let long_tail = "x".repeat(400);
        let (auth_url, _captured, auth_hits, auth_handle) = spawn_sequence_server(vec![
            MockResponse {
                status_line: "HTTP/1.1 401 Unauthorized".to_string(),
                body: format!("bad key {secret} {long_tail}"),
                delay: Duration::ZERO,
            },
            MockResponse {
                status_line: "HTTP/1.1 200 OK".to_string(),
                body: "should not be reached".to_string(),
                delay: Duration::ZERO,
            },
        ])
        .await;

        let auth_client = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::GoogleAiStudio,
            base_url: None,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some(secret.to_string()),
            timeout: Duration::from_secs(5),
        })
        .unwrap()
        .with_retry_policy(fast_retry_policy())
        .with_base_url_for_test(auth_url);

        let err = auth_client.chat(&req).await.unwrap_err();
        auth_handle.abort();
        let msg = err.to_string();
        assert!(msg.contains("401"));
        assert!(!msg.contains(secret));
        assert!(msg.contains("[REDACTED]"));
        assert!(msg.ends_with("..."));
        assert_eq!(auth_hits.load(Ordering::SeqCst), 1);

        // 3. Timeout error
        let (slow_url, _captured, _slow_hits, slow_handle) = spawn_sequence_server(vec![MockResponse {
            status_line: "HTTP/1.1 200 OK".to_string(),
            body: json!({"choices":[{"message":{"content":"late"}}]}).to_string(),
            delay: Duration::from_millis(250),
        }])
        .await;

        let fast_client = LlmClient::new(&LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(slow_url),
            model: "m".to_string(),
            api_key: None,
            timeout: Duration::from_millis(50),
        })
        .unwrap()
        .with_retry_policy(RetryPolicy {
            max_retries: 0,
            initial_backoff: Duration::ZERO,
            max_backoff: Duration::ZERO,
        });

        let err = fast_client.chat(&req).await.unwrap_err();
        let _ = slow_handle.await;
        assert!(err.to_string().contains("LLM HTTP request failed"));
    }

    #[test]
    fn gemini_function_id_roundtrip_blank_text_omission_and_user_coalescing() {
        let req = ChatRequest {
            messages: vec![
                ChatMessage::User {
                    parts: vec![UserContentPart::Text("first".to_string())],
                },
                ChatMessage::User {
                    parts: vec![UserContentPart::Text("second".to_string())],
                },
                ChatMessage::Assistant {
                    text: Some("   ".to_string()),
                    tool_calls: vec![AssistantToolCall {
                        id: Some("fc-99".to_string()),
                        name: "click".to_string(),
                        args: json!({"x": 1}),
                        thought_signature: None,
                    }],
                },
                ChatMessage::ToolResults {
                    results: vec![ToolResultMessage {
                        call_id: Some("fc-99".to_string()),
                        name: "click".to_string(),
                        response: json!({"ok": true}),
                    }],
                },
                ChatMessage::User {
                    parts: vec![UserContentPart::Text("follow-up".to_string())],
                },
            ],
            ..Default::default()
        };

        let body = build_gemini_request_body(&req).unwrap();
        let contents = body["contents"].as_array().unwrap();
        assert_eq!(contents.len(), 4);
        assert_eq!(contents[0]["role"], "user");
        assert_eq!(contents[0]["parts"].as_array().unwrap().len(), 2);
        assert_eq!(contents[1]["role"], "model");
        // Blank text omitted when tool_calls are present.
        assert_eq!(contents[1]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(contents[1]["parts"][0]["functionCall"]["id"], "fc-99");
        // Keep functionResponse isolated from follow-up User text/image parts (Vertex AI v1 rejects mixed turns).
        assert_eq!(contents[2]["role"], "user");
        let tool_parts = contents[2]["parts"].as_array().unwrap();
        assert_eq!(tool_parts.len(), 1);
        assert_eq!(tool_parts[0]["functionResponse"]["id"], "fc-99");
        assert_eq!(contents[3]["role"], "user");
        let user_parts = contents[3]["parts"].as_array().unwrap();
        assert_eq!(user_parts.len(), 1);
        assert_eq!(user_parts[0]["text"], "follow-up");
    }

    #[test]
    fn openai_multiturn_fallback_id_correlation_and_user_coalescing() {
        let req = ChatRequest {
            messages: vec![
                ChatMessage::User {
                    parts: vec![UserContentPart::Text("a".to_string())],
                },
                ChatMessage::User {
                    parts: vec![UserContentPart::Text("b".to_string())],
                },
                ChatMessage::Assistant {
                    text: None,
                    tool_calls: vec![AssistantToolCall {
                        id: None,
                        name: "t1".to_string(),
                        args: json!({}),
                        thought_signature: None,
                    }],
                },
                ChatMessage::ToolResults {
                    results: vec![ToolResultMessage {
                        call_id: None,
                        name: "t1".to_string(),
                        response: json!({"r": 1}),
                    }],
                },
                ChatMessage::Assistant {
                    text: None,
                    tool_calls: vec![AssistantToolCall {
                        id: Some("   ".to_string()),
                        name: "t2".to_string(),
                        args: json!({}),
                        thought_signature: None,
                    }],
                },
                ChatMessage::ToolResults {
                    results: vec![
                        ToolResultMessage {
                            call_id: None,
                            name: "t2".to_string(),
                            response: json!({"r": 2}),
                        },
                        ToolResultMessage {
                            call_id: None,
                            name: "extra".to_string(),
                            response: json!({"r": 3}),
                        },
                    ],
                },
            ],
            ..Default::default()
        };

        let body = build_openai_request_body("m", &req).unwrap();
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[0]["content"].as_array().unwrap().len(), 2);
        assert_eq!(msgs[1]["tool_calls"][0]["id"], "call_0_0");
        assert_eq!(msgs[2]["tool_call_id"], "call_0_0");
        assert_eq!(msgs[3]["tool_calls"][0]["id"], "call_1_0");
        assert_eq!(msgs[4]["tool_call_id"], "call_1_0");
        assert_eq!(msgs[5]["tool_call_id"], "call_orphan_2_1");
    }

    #[test]
    fn validate_chat_request_rejects_empty_messages() {
        assert!(
            validate_chat_request(&ChatRequest {
                messages: vec![ChatMessage::User { parts: vec![] }],
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate_chat_request(&ChatRequest {
                messages: vec![ChatMessage::User {
                    parts: vec![UserContentPart::Text("   ".to_string())],
                }],
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate_chat_request(&ChatRequest {
                messages: vec![ChatMessage::Assistant {
                    text: Some("  ".to_string()),
                    tool_calls: vec![],
                }],
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            validate_chat_request(&ChatRequest {
                messages: vec![ChatMessage::ToolResults { results: vec![] }],
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn is_response_format_error_classifies_format_vs_other_errors() {
        assert!(crate::types::is_response_format_error(
            &parse_openai_response(&json!({})).unwrap_err()
        ));
        assert!(crate::types::is_response_format_error(
            &parse_openai_response(&json!({"choices":[{"message":{"content":""}}]})).unwrap_err()
        ));
        assert!(crate::types::is_response_format_error(
            &parse_gemini_response(&json!({}), "google-ai-studio").unwrap_err()
        ));
        assert!(crate::types::is_response_format_error(
            &parse_openai_response(&json!({
                "choices": [{"message": {"tool_calls": [{"function": {"name": "x", "arguments": "{"}}]}}]
            }))
            .unwrap_err()
        ));
        assert!(!crate::types::is_response_format_error(&anyhow::anyhow!(
            "LLM request failed with HTTP status 401 Unauthorized"
        )));
    }

    #[test]
    fn openai_json_mode_emits_response_format_only_without_tools() {
        let req_no_tools = ChatRequest {
            messages: vec![ChatMessage::User {
                parts: vec![UserContentPart::Text("return json".to_string())],
            }],
            json_mode: true,
            ..Default::default()
        };
        let body = build_openai_request_body("gpt-4o-mini", &req_no_tools).unwrap();
        assert_eq!(body["response_format"], json!({ "type": "json_object" }));

        let req_with_tools = ChatRequest {
            tools: vec![sample_tool()],
            ..req_no_tools
        };
        let body_tools = build_openai_request_body("gpt-4o-mini", &req_with_tools).unwrap();
        assert!(body_tools.get("response_format").is_none());
    }
}
