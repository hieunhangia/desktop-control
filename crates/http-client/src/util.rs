use std::net::Ipv6Addr;

use anyhow::{Result, bail};

/// Validate and normalize an `http://` or `https://` base URL (trimming whitespace and trailing `/`).
pub fn validate_http_base_url(raw: &str, label: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = if let Some(after) = trimmed.strip_prefix("https://") {
        after
    } else if let Some(after) = trimmed.strip_prefix("http://") {
        after
    } else {
        bail!("{label} base_url must start with http:// or https://");
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            bail!("{label} base_url has an unclosed IPv6 bracket");
        };
        let host = &authority[1..end];
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            bail!("{label} base_url must contain a non-empty IPv6 host");
        }
        if host.parse::<Ipv6Addr>().is_err() {
            bail!("{label} base_url contains an invalid IPv6 host");
        }
        let after = &authority[end + 1..];
        if !after.is_empty() {
            let Some(port_str) = after.strip_prefix(':') else {
                bail!("{label} base_url contains unexpected characters after IPv6 host");
            };
            validate_port(port_str, label)?;
        }
    } else {
        if authority.contains('[') || authority.contains(']') {
            bail!("{label} base_url contains malformed brackets");
        }
        let host = match authority.split_once(':') {
            Some((h, port_str)) => {
                validate_port(port_str, label)?;
                h
            }
            None => authority,
        };
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            bail!("{label} base_url must contain a non-empty host");
        }
    }

    Ok(trimmed.to_string())
}

fn validate_port(port_str: &str, label: &str) -> Result<u16> {
    let port: u16 = port_str
        .parse()
        .map_err(|_| anyhow::anyhow!("{label} base_url contains an invalid port: '{port_str}'"))?;
    if port == 0 {
        bail!("{label} base_url port must be greater than zero");
    }
    Ok(port)
}

/// Truncate `input` to at most `max_chars` Unicode scalar values, appending `...` if truncated.
pub fn truncate_at_char_boundary(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        None => input.to_string(),
        Some((cutoff_byte, _)) => format!("{}...", input[..cutoff_byte].trim_end()),
    }
}

/// Redact `secret` (if non-empty), trim whitespace, and truncate `body` to `max_chars` characters.
pub fn format_redacted_error_body(body: &str, secret: Option<&str>, max_chars: usize) -> String {
    let sanitized = match secret {
        Some(key) if !key.is_empty() => body.replace(key, "[REDACTED]"),
        _ => body.to_string(),
    };
    truncate_at_char_boundary(sanitized.trim(), max_chars)
}

/// Strip case-insensitive `<think>...</think>` and `<thought>...</thought>` blocks,
/// dropping the trailing remainder for any unclosed tag, and trim surrounding whitespace.
pub fn strip_thinking_tags(raw: &str) -> String {
    let without_think = strip_tag_block(raw, "think");
    let without_thought = strip_tag_block(&without_think, "thought");
    without_thought.trim().to_string()
}

fn strip_tag_block(input: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let lower = input.to_ascii_lowercase();

    let mut out = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_open) = lower[cursor..].find(&open) {
        let start = cursor + rel_open;
        out.push_str(&input[cursor..start]);

        let mut scan = start + open.len();
        let mut depth = 1usize;
        while depth > 0 {
            let next_open = lower[scan..].find(&open).map(|r| scan + r);
            let next_close = lower[scan..].find(&close).map(|r| scan + r);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    scan = o + open.len();
                }
                (_, Some(c)) => {
                    depth -= 1;
                    scan = c + close.len();
                }
                (_, None) => {
                    // Unclosed tag: drop remaining text inside tag.
                    return out;
                }
            }
        }
        cursor = scan;
    }

    out.push_str(&input[cursor..]);
    out
}

/// Strip an outer triple-backtick markdown code fence (e.g. ```` ``` ```` or ```` ```json ````).
pub fn strip_markdown_fences(input: &str) -> &str {
    let trimmed = input.trim();
    let Some(after_open) = trimmed.strip_prefix("```") else {
        return trimmed;
    };

    let after_lang = if let Some(newline_pos) = after_open.find('\n') {
        let lang = after_open[..newline_pos].trim();
        if lang.is_empty() || lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            &after_open[newline_pos + 1..]
        } else {
            return trimmed;
        }
    } else {
        after_open
    };

    if let Some(inner) = after_lang.trim_end().strip_suffix("```") {
        return inner.trim();
    }
    trimmed
}

/// Find the first balanced JSON object `{...}` or array `[...]`, respecting JSON strings
/// and escapes.
pub fn extract_first_json_value(input: &str) -> Option<&str> {
    let mut in_string = false;
    let mut escape = false;
    let mut stack: Vec<char> = Vec::new();
    let mut start = None;

    for (idx, ch) in input.char_indices() {
        if in_string {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        if stack.is_empty() {
            if ch == '{' || ch == '[' {
                start = Some(idx);
                stack.push(if ch == '{' { '}' } else { ']' });
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' => {
                if stack.last() == Some(&ch) {
                    stack.pop();
                    if stack.is_empty()
                        && let Some(s) = start
                    {
                        return Some(&input[s..=idx]);
                    }
                } else {
                    stack.clear();
                    start = None;
                }
            }
            _ => {}
        }
    }

    None
}

/// Find the first balanced JSON object `{...}`, respecting JSON strings and escapes.
pub fn extract_first_json_object(input: &str) -> Option<&str> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_http_base_url_accepts_valid_urls() {
        assert_eq!(
            validate_http_base_url("  https://api.example.com/v1/  ", "LLM").unwrap(),
            "https://api.example.com/v1"
        );
        assert_eq!(
            validate_http_base_url("http://127.0.0.1:8080/v1", "VLM").unwrap(),
            "http://127.0.0.1:8080/v1"
        );
        assert_eq!(
            validate_http_base_url("http://[::1]:8080/v1/", "VLM").unwrap(),
            "http://[::1]:8080/v1"
        );
        assert_eq!(
            validate_http_base_url("https://[2001:db8::1]/api", "LLM").unwrap(),
            "https://[2001:db8::1]/api"
        );
        assert_eq!(
            validate_http_base_url("http://localhost:65535", "LLM").unwrap(),
            "http://localhost:65535"
        );
    }

    #[test]
    fn validate_http_base_url_rejects_invalid_urls() {
        for bad in [
            "ftp://example.com",
            "http://",
            "https:///v1",
            "http://bad host:8080/v1",
            "http://[:8080",
            "http://[]",
            "http://[::1]:0",
            "http://[::1]:abc",
            "http://[::1]extra",
            "http://127.0.0.1:0/v1",
            "http://127.0.0.1:70000/v1",
            "http://127.0.0.1:80:90/v1",
            "http://127.0.0.1]/v1",
        ] {
            assert!(
                validate_http_base_url(bad, "TEST").is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn truncate_at_char_boundary_handles_edge_cases_and_utf8() {
        assert_eq!(truncate_at_char_boundary("", 5), "");
        assert_eq!(truncate_at_char_boundary("abc", 5), "abc");
        assert_eq!(truncate_at_char_boundary("abcde", 5), "abcde");
        assert_eq!(truncate_at_char_boundary("abcdef", 5), "abcde...");
        assert_eq!(truncate_at_char_boundary("abc  def", 5), "abc...");
        assert_eq!(truncate_at_char_boundary("Tiếng Việt", 10), "Tiếng Việt");
        assert_eq!(
            truncate_at_char_boundary("Tiếng Việt ơi", 10),
            "Tiếng Việt..."
        );
        assert_eq!(truncate_at_char_boundary("á à ả ã ạ", 9), "á à ả ã ạ");
        assert_eq!(truncate_at_char_boundary("á à ả ã ạ", 5), "á à ả...");
        assert_eq!(truncate_at_char_boundary("á à ả ã ạ", 6), "á à ả...");
    }

    #[test]
    fn format_redacted_error_body_redacts_and_truncates() {
        assert_eq!(
            format_redacted_error_body("  bad key sk-123  ", Some("sk-123"), 100),
            "bad key [REDACTED]"
        );
        assert_eq!(
            format_redacted_error_body("  plain error  ", None, 100),
            "plain error"
        );
        assert_eq!(
            format_redacted_error_body("abcdefghij", None, 5),
            "abcde..."
        );
        assert_eq!(
            format_redacted_error_body("keep sk-123", Some(""), 100),
            "keep sk-123"
        );
    }

    #[test]
    fn strip_thinking_tags_handles_case_nested_multiple_and_unclosed() {
        assert_eq!(
            strip_thinking_tags("<THINK>reasoning</think>\n<Thought>more</THOUGHT>\nanswer"),
            "answer"
        );
        assert_eq!(
            strip_thinking_tags("pre <think>outer <think>inner</think> tail</think> post"),
            "pre  post"
        );
        assert_eq!(strip_thinking_tags("<think>{\"x\":1}"), "");
        assert_eq!(strip_thinking_tags("ok <think>dropped"), "ok");
        assert_eq!(strip_thinking_tags("ok <thought>dropped"), "ok");
        assert_eq!(
            strip_thinking_tags("<think>a <think>b</think> still unclosed"),
            ""
        );
    }

    #[test]
    fn strip_markdown_fences_handles_lang_and_plain() {
        assert_eq!(
            strip_markdown_fences("```json\n{\"x\":1}\n```"),
            "{\"x\":1}"
        );
        assert_eq!(strip_markdown_fences("```\n[1, 2]\n```"), "[1, 2]");
        assert_eq!(strip_markdown_fences("```{\"x\":1}```"), "{\"x\":1}");
        assert_eq!(strip_markdown_fences("  {\"x\":1}  "), "{\"x\":1}");
        assert_eq!(
            strip_markdown_fences("```json\n{\"x\":1}"),
            "```json\n{\"x\":1}"
        );
    }

    #[test]
    fn extract_first_json_helpers_respect_strings_and_escapes() {
        assert_eq!(
            extract_first_json_value("prefix [{\"a\": \"}\\\"x\"}] suffix"),
            Some("[{\"a\": \"}\\\"x\"}]")
        );
        assert_eq!(
            extract_first_json_value("prefix {\"a\": [1, 2]} suffix"),
            Some("{\"a\": [1, 2]}")
        );
        assert_eq!(extract_first_json_value("no json here"), None);
        assert_eq!(
            extract_first_json_object("prefix [1,2] {\"a\": \"{\\\"b\\\":1}\"} suffix"),
            Some("{\"a\": \"{\\\"b\\\":1}\"}")
        );
        assert_eq!(extract_first_json_object("[1, 2, 3]"), None);
    }
}
