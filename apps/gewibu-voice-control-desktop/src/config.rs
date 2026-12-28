use std::ops::Deref;

use anyhow::Result;
use desktop_core::config::{CoreDesktopConfig, lookup_trimmed, parse_bool_var};
use gemini_live::client::GeminiSessionConfig;

use crate::tools::DesktopToolsConfig;

pub use desktop_core::config::{
    DEFAULT_GEMINI_WS_URL, parse_bool_env_or_default, parse_bool_str,
};

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub core: CoreDesktopConfig,
    pub set_avatar_state_enabled: bool,
}

impl Deref for AppConfig {
    type Target = CoreDesktopConfig;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl AppConfig {
    /// Load configuration from process environment variables.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Load configuration using a custom key-lookup function.
    pub fn from_lookup<F>(lookup: F) -> Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let set_avatar_state_enabled = parse_bool_var(
            "TOOL_SET_AVATAR_STATE_ENABLED",
            lookup_trimmed(&lookup, "TOOL_SET_AVATAR_STATE_ENABLED"),
            true,
        )?;
        let core =
            CoreDesktopConfig::from_lookup(variant_gewibu_voice_control::DEFAULT_VOICE, lookup)?;
        Ok(Self {
            core,
            set_avatar_state_enabled,
        })
    }

    /// Build a canonical [`session_runtime::CoreSessionConfig`] from this desktop config.
    pub fn to_core_session_config(&self) -> session_runtime::CoreSessionConfig {
        self.core.to_core_session_config()
    }

    /// Build a `DesktopToolsConfig` from this application configuration and discovered animation clips.
    pub fn to_desktop_tools_config(
        &self,
        available_animation_clips: Vec<String>,
    ) -> DesktopToolsConfig {
        let core_tools = self.core.to_core_desktop_tools_config();
        DesktopToolsConfig {
            common: core_tools.common,
            press_hotkey: core_tools.press_hotkey,
            set_avatar_state: self.set_avatar_state_enabled,
            available_animation_clips,
        }
    }
}

impl From<&AppConfig> for GeminiSessionConfig {
    fn from(cfg: &AppConfig) -> Self {
        GeminiSessionConfig::from(&cfg.core)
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
    fn missing_or_blank_voice_defaults_to_variant_default() {
        let missing = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "secret"),
            ("TAVILY_API_KEY", "tvly-1"),
        ]))
        .unwrap();
        assert_eq!(
            missing.gemini_voice,
            variant_gewibu_voice_control::DEFAULT_VOICE
        );

        let blank = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "secret"),
            ("GEMINI_VOICE", "   "),
            ("TAVILY_API_KEY", "tvly-1"),
        ]))
        .unwrap();
        assert_eq!(
            blank.gemini_voice,
            variant_gewibu_voice_control::DEFAULT_VOICE
        );
    }

    #[test]
    fn web_search_requires_tavily_key_when_enabled() {
        let err = AppConfig::from_lookup(map_lookup(&[("GEMINI_API_KEY", "secret")])).unwrap_err();
        assert!(err.to_string().contains("TAVILY_API_KEY"));

        let ok = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "secret"),
            ("TOOL_WEB_SEARCH_ENABLED", "false"),
            ("TAVILY_API_URL", "https://ignored.local/search"),
            ("TOOL_WAIT_ENABLED", "false"),
        ]))
        .unwrap();
        assert!(!ok.enabled_tools.common.web_search);
    }

    #[test]
    fn set_avatar_state_toggle_defaults_parses_and_rejects_invalid() {
        let default_cfg = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "k"),
            ("TAVILY_API_KEY", "tvly-1"),
        ]))
        .unwrap();
        assert!(default_cfg.set_avatar_state_enabled);

        let tools = default_cfg.to_desktop_tools_config(vec!["wave".to_string()]);
        assert!(tools.set_avatar_state);
        assert_eq!(tools.available_animation_clips, vec!["wave"]);

        let off_cfg = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "k"),
            ("TAVILY_API_KEY", "tvly-1"),
            ("TOOL_SET_AVATAR_STATE_ENABLED", "off"),
        ]))
        .unwrap();
        assert!(!off_cfg.set_avatar_state_enabled);
        assert!(!off_cfg.to_desktop_tools_config(Vec::new()).set_avatar_state);

        let err = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "k"),
            ("TAVILY_API_KEY", "tvly-1"),
            ("TOOL_SET_AVATAR_STATE_ENABLED", "maybe"),
        ]))
        .unwrap_err();
        assert!(err.to_string().contains("TOOL_SET_AVATAR_STATE_ENABLED"));
    }
}
