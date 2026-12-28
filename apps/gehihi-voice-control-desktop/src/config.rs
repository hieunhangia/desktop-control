use std::ops::Deref;

use anyhow::Result;
use desktop_core::config::CoreDesktopConfig;
use gemini_live::client::GeminiSessionConfig;

use crate::tools::DesktopToolsConfig;

pub use desktop_core::config::{
    DEFAULT_GEMINI_WS_URL, parse_bool_env_or_default, parse_bool_str,
};

#[derive(Clone, Debug)]
pub struct AppConfig(pub CoreDesktopConfig);

impl Deref for AppConfig {
    type Target = CoreDesktopConfig;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AppConfig {
    /// Load configuration from process environment variables.
    pub fn from_env() -> Result<Self> {
        CoreDesktopConfig::from_env(variant_gehihi_voice_control::DEFAULT_VOICE).map(Self)
    }

    /// Load configuration using a custom key-lookup function.
    pub fn from_lookup<F>(lookup: F) -> Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        CoreDesktopConfig::from_lookup(variant_gehihi_voice_control::DEFAULT_VOICE, lookup)
            .map(Self)
    }

    /// Build a canonical [`session_runtime::CoreSessionConfig`] from this desktop config.
    pub fn to_core_session_config(&self) -> session_runtime::CoreSessionConfig {
        self.0.to_core_session_config()
    }

    /// Build a `DesktopToolsConfig` from this application configuration.
    pub fn to_desktop_tools_config(&self) -> DesktopToolsConfig {
        self.0.to_core_desktop_tools_config()
    }
}

impl From<&AppConfig> for GeminiSessionConfig {
    fn from(cfg: &AppConfig) -> Self {
        GeminiSessionConfig::from(&cfg.0)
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
            variant_gehihi_voice_control::DEFAULT_VOICE
        );

        let blank = AppConfig::from_lookup(map_lookup(&[
            ("GEMINI_API_KEY", "secret"),
            ("GEMINI_VOICE", "   "),
            ("TAVILY_API_KEY", "tvly-1"),
        ]))
        .unwrap();
        assert_eq!(
            blank.gemini_voice,
            variant_gehihi_voice_control::DEFAULT_VOICE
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
}
