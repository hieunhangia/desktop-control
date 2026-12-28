use anyhow::{Context, Result, bail};
use bytes::Bytes;
use serde_json::Value;

use crate::types::{
    ChatMessage, ChatRequest, ImageAttachment, LlmProvider, UserContentPart,
    validate_image_bytes_and_mime,
};

const MOBILE_SYSTEM_PROMPT: &str = r#"You are a precise mobile UI visual grounding assistant. Locate the requested UI element in the screenshot and return its center point in normalized coordinates on a 0 to 1000 scale, where (0, 0) is the top-left corner and (1000, 1000) is the bottom-right corner. Respond with ONLY a single JSON object and no other text: if found -> {"found": true, "x": <integer 0..1000>, "y": <integer 0..1000>}; if not visible -> {"found": false, "reason": "<brief reason>"}. Always return x first (horizontal), then y (vertical). Aim for the clickable center of the element."#;

const DESKTOP_SYSTEM_PROMPT: &str = r#"You are a precise desktop UI visual grounding assistant. Locate the requested UI element in the screenshot and return its center point in normalized coordinates on a 0 to 1000 scale, where (0, 0) is the top-left corner and (1000, 1000) is the bottom-right corner. Respond with ONLY a single JSON object and no other text: if found -> {"found": true, "x": <integer 0..1000>, "y": <integer 0..1000>}; if not visible -> {"found": false, "reason": "<brief reason>"}. Always return x first (horizontal), then y (vertical). Aim for the clickable center of the element."#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundingPlatformHint {
    Desktop,
    Mobile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmGroundingOutput {
    pub found: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub reason: Option<String>,
}

pub fn build_grounding_system_prompt(platform: GroundingPlatformHint) -> &'static str {
    match platform {
        GroundingPlatformHint::Mobile => MOBILE_SYSTEM_PROMPT,
        GroundingPlatformHint::Desktop => DESKTOP_SYSTEM_PROMPT,
    }
}

pub fn build_grounding_chat_request(
    target: &str,
    context: Option<&str>,
    image_bytes: &[u8],
    mime_type: &str,
    platform: GroundingPlatformHint,
    provider: LlmProvider,
) -> Result<ChatRequest> {
    let trimmed_target = target.trim();
    if trimmed_target.is_empty() {
        bail!("grounding target must not be empty");
    }
    let normalized_mime = validate_image_bytes_and_mime(image_bytes, mime_type)?;
    let user_prompt = build_user_prompt(trimmed_target, context);

    Ok(ChatRequest {
        system_instruction: Some(build_grounding_system_prompt(platform).to_string()),
        messages: vec![ChatMessage::User {
            parts: vec![
                UserContentPart::Image(ImageAttachment {
                    mime_type: normalized_mime.to_string(),
                    data: Bytes::copy_from_slice(image_bytes),
                }),
                UserContentPart::Text(user_prompt),
            ],
        }],
        tools: Vec::new(),
        temperature: Some(0.0),
        max_tokens: Some(if provider == LlmProvider::OpenAiCompatible {
            512
        } else {
            1024
        }),
        json_mode: true,
    })
}

/// Strip case-insensitive `<think>...</think>` and `<thought>...</thought>` blocks,
/// dropping the trailing remainder for any unclosed tag, and trim surrounding whitespace.
pub fn strip_thinking_tags(raw: &str) -> String {
    let without_think = strip_tag_block(raw, "think");
    let without_thought = strip_tag_block(&without_think, "thought");
    without_thought.trim().to_string()
}

pub fn parse_grounding_response(raw: &str) -> Result<LlmGroundingOutput> {
    let without_thinking = strip_thinking_tags(raw);
    let stripped = strip_markdown_fences(&without_thinking);
    let json_slice = extract_first_json_object(stripped)
        .context("grounding response did not contain a JSON object")?;

    let value: Value =
        serde_json::from_str(json_slice).context("failed to parse grounding JSON object")?;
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
            Ok(LlmGroundingOutput {
                found: false,
                x: None,
                y: None,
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

            Ok(LlmGroundingOutput {
                found: true,
                x: Some(x / 1000.0),
                y: Some(y / 1000.0),
                reason: None,
            })
        }
        Some(other) => {
            bail!("grounding response field 'found' must be a boolean, got {other}")
        }
    }
}

fn build_user_prompt(target: &str, context: Option<&str>) -> String {
    match context.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ctx) => format!("Locate the UI element: {target}\nAdditional context: {ctx}"),
        None => format!("Locate the UI element: {target}"),
    }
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
