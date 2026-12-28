use std::path::PathBuf;

pub use avatar_core::catalog::{
    AvatarCatalog, AvatarEntry, AvatarSourceKind, format_avatar_load_error_vietnamese,
    format_missing_vrma_idle_error_vietnamese, load_avatar_entry,
};

pub const DEFAULT_AVATAR_DIR: &str = "avatars";

/// Resolves the default `avatars/` directory next to the current executable,
/// falling back to a relative `avatars/` path if the executable path cannot be determined.
pub fn default_avatar_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join(DEFAULT_AVATAR_DIR)))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_AVATAR_DIR))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarConfig {
    pub avatar_dir: PathBuf,
    pub avatar_model: Option<String>,
}

impl Default for AvatarConfig {
    fn default() -> Self {
        Self {
            avatar_dir: default_avatar_dir(),
            avatar_model: None,
        }
    }
}

impl AvatarConfig {
    /// Load avatar configuration from process environment variables.
    pub fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Load avatar configuration using a custom key-lookup function.
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let get_trimmed = |key: &str| -> Option<String> {
            lookup(key).and_then(|v| {
                let trimmed = v.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            })
        };

        let avatar_dir = get_trimmed("GEHIHI_AVATAR_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_avatar_dir);
        let avatar_model = get_trimmed("GEHIHI_AVATAR_MODEL");

        Self {
            avatar_dir,
            avatar_model,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn map_lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn avatar_config_from_lookup_handles_defaults_whitespace_and_overrides() {
        let expected_default = default_avatar_dir();

        let def = AvatarConfig::from_lookup(map_lookup(&[]));
        assert_eq!(def.avatar_dir, expected_default);
        assert_eq!(def.avatar_model, None);

        let blank = AvatarConfig::from_lookup(map_lookup(&[
            ("GEHIHI_AVATAR_DIR", "   \t "),
            ("GEHIHI_AVATAR_MODEL", "  \n "),
        ]));
        assert_eq!(blank.avatar_dir, expected_default);
        assert_eq!(blank.avatar_model, None);

        let custom = AvatarConfig::from_lookup(map_lookup(&[
            ("GEHIHI_AVATAR_DIR", "  ./my_models  "),
            ("GEHIHI_AVATAR_MODEL", "  aria.vrm "),
        ]));
        assert_eq!(custom.avatar_dir, PathBuf::from("./my_models"));
        assert_eq!(custom.avatar_model, Some("aria.vrm".to_string()));
    }
}
