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
}
