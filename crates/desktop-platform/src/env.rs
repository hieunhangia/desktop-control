use anyhow::{Context, Result};

/// Parse a case-insensitive boolean string (`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`).
pub fn parse_bool_str(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Parse an optional boolean env var value, returning an error mentioning `name` on invalid values.
pub fn parse_bool_var(name: &str, value: Option<String>, default: bool) -> Result<bool> {
    let Some(raw) = value else {
        return Ok(default);
    };
    parse_bool_str(&raw).with_context(|| format!("invalid boolean value '{raw}' for env var {name}"))
}

/// Parse a boolean env var via `lookup`, logging a warning and returning `default` on invalid values.
pub fn parse_bool_env_or_default<F>(name: &str, default: bool, lookup: F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    let Some(raw) = lookup(name) else {
        return default;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return default;
    }
    match parse_bool_str(trimmed) {
        Some(val) => val,
        None => {
            tracing::warn!(
                env = name,
                value = trimmed,
                default,
                "Unrecognized boolean value for env var; using default"
            );
            default
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bool_env_or_default_returns_default_for_missing_blank_or_invalid() {
        assert!(parse_bool_env_or_default("FLAG", true, |_| None));
        assert!(!parse_bool_env_or_default("FLAG", false, |_| None));
        assert!(parse_bool_env_or_default("FLAG", true, |_| Some(String::new())));
        assert!(!parse_bool_env_or_default("FLAG", false, |_| Some("   \t ".to_string())));
        assert!(parse_bool_env_or_default("FLAG", true, |_| Some("maybe".to_string())));
        assert!(!parse_bool_env_or_default("FLAG", false, |_| Some("invalid".to_string())));
    }

    #[test]
    fn parse_bool_env_or_default_parses_truthy_and_falsy_values() {
        for truthy in ["true", "TRUE", "1", "yes", "On", "  yes  "] {
            assert!(
                parse_bool_env_or_default("FLAG", false, |_| Some(truthy.to_string())),
                "expected true for {truthy:?}"
            );
        }
        for falsy in ["false", "FALSE", "0", "no", "Off", "  0  "] {
            assert!(
                !parse_bool_env_or_default("FLAG", true, |_| Some(falsy.to_string())),
                "expected false for {falsy:?}"
            );
        }
    }
}
