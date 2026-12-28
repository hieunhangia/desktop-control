//! Shared UniFFI 0.32 device DTOs included via `#[path]` by Android bridge crates.
//! Intentionally NOT declared in `android-device-core/src/lib.rs` so `android-device-core`
//! keeps zero `uniffi` dependency.

use std::fmt;
use std::time::Duration;

use android_device_core::host::CoreSnapshotData;
use llm_client::{LlmClientConfig, LlmProvider};
use platform_ports::{
    BatteryInfo, BrightnessInfo, ClickNodeResult, ConnectivityInfo, InstalledAppInfo,
    LaunchedAppInfo, SystemStatus, UiBounds, UiNodeInfo, UiTreeSnapshot, VolumeInfo,
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    #[error("{detail}")]
    Message { detail: String },
}

impl BridgeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::Message {
            detail: message.into(),
        }
    }
}

impl From<anyhow::Error> for BridgeError {
    fn from(err: anyhow::Error) -> Self {
        Self::new(format!("{err:#}"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidToolsEnableConfig {
    pub web_search: bool,
    pub type_text: bool,
    pub clipboard: bool,
    pub click_screen: bool,
    pub scroll_screen: bool,
    pub drag_screen: bool,
    pub system_control: bool,
    pub device_control: bool,
}

impl Default for AndroidToolsEnableConfig {
    fn default() -> Self {
        Self {
            web_search: true,
            type_text: true,
            clipboard: true,
            click_screen: true,
            scroll_screen: true,
            drag_screen: true,
            system_control: true,
            device_control: true,
        }
    }
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidLlmConfig {
    pub provider: String,
    pub base_url: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_ms: Option<u64>,
}

impl fmt::Debug for AndroidLlmConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AndroidLlmConfig")
            .field("provider", &self.provider)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_deref().map(|_| "[REDACTED]"))
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

impl AndroidLlmConfig {
    /// Convert and eagerly validate this UniFFI LLM config into [`LlmClientConfig`].
    pub fn to_llm_client_config(
        &self,
        default_timeout: Duration,
    ) -> anyhow::Result<LlmClientConfig> {
        let provider_raw = self.provider.trim();
        if provider_raw.is_empty() {
            anyhow::bail!("LLM provider must not be empty");
        }
        let provider = LlmProvider::parse(provider_raw).ok_or_else(|| {
            anyhow::anyhow!(
                "invalid LLM provider '{provider_raw}': expected openai-compatible, google-ai-studio, or gemini-platform-express"
            )
        })?;

        let base_url = self
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let model = self.model.trim().to_string();

        let api_key = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let timeout = match self.timeout_ms {
            Some(0) => anyhow::bail!("LLM timeout_ms must be greater than zero"),
            Some(ms) => Duration::from_millis(ms),
            None => default_timeout,
        };

        let cfg = LlmClientConfig {
            provider,
            base_url,
            model,
            api_key,
            timeout,
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidSnapshotData {
    pub mime_type: String,
    pub jpeg_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
}

impl From<AndroidSnapshotData> for CoreSnapshotData {
    fn from(v: AndroidSnapshotData) -> Self {
        Self {
            mime_type: v.mime_type,
            jpeg_bytes: v.jpeg_bytes,
            width: v.width,
            height: v.height,
            source_width: v.source_width,
            source_height: v.source_height,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidBrightnessInfo {
    pub percent: u8,
    pub backend: String,
}

impl From<AndroidBrightnessInfo> for BrightnessInfo {
    fn from(v: AndroidBrightnessInfo) -> Self {
        Self {
            percent: v.percent,
            backend: v.backend,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidVolumeInfo {
    pub percent: u8,
    pub muted: bool,
    pub backend: String,
}

impl From<AndroidVolumeInfo> for VolumeInfo {
    fn from(v: AndroidVolumeInfo) -> Self {
        Self {
            percent: v.percent,
            muted: v.muted,
            backend: v.backend,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidBatteryInfo {
    pub percent: u8,
    pub status: String,
}

impl From<AndroidBatteryInfo> for BatteryInfo {
    fn from(v: AndroidBatteryInfo) -> Self {
        Self {
            percent: v.percent,
            status: v.status,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidConnectivityInfo {
    pub wifi_enabled: Option<bool>,
    pub wifi_ssid: Option<String>,
    pub bluetooth_enabled: Option<bool>,
    pub mobile_data_enabled: Option<bool>,
    pub airplane_mode: Option<bool>,
}

impl From<AndroidConnectivityInfo> for ConnectivityInfo {
    fn from(v: AndroidConnectivityInfo) -> Self {
        Self {
            wifi_enabled: v.wifi_enabled,
            wifi_ssid: v.wifi_ssid,
            bluetooth_enabled: v.bluetooth_enabled,
            mobile_data_enabled: v.mobile_data_enabled,
            airplane_mode: v.airplane_mode,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidSystemStatus {
    pub os: String,
    pub desktop: Option<String>,
    pub brightness: Option<AndroidBrightnessInfo>,
    pub volume: Option<AndroidVolumeInfo>,
    pub battery: Option<AndroidBatteryInfo>,
    pub connectivity: Option<AndroidConnectivityInfo>,
}

impl From<AndroidSystemStatus> for SystemStatus {
    fn from(v: AndroidSystemStatus) -> Self {
        Self {
            os: v.os,
            desktop: v.desktop,
            brightness: v.brightness.map(Into::into),
            volume: v.volume.map(Into::into),
            battery: v.battery.map(Into::into),
            connectivity: v.connectivity.map(Into::into),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidInstalledAppInfo {
    pub package_name: String,
    pub label: String,
}

impl From<AndroidInstalledAppInfo> for InstalledAppInfo {
    fn from(v: AndroidInstalledAppInfo) -> Self {
        Self {
            package_name: v.package_name,
            label: v.label,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidLaunchedAppInfo {
    pub package_name: String,
    pub label: String,
}

impl From<AndroidLaunchedAppInfo> for LaunchedAppInfo {
    fn from(v: AndroidLaunchedAppInfo) -> Self {
        Self {
            package_name: v.package_name,
            label: v.label,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AndroidUiBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<AndroidUiBounds> for UiBounds {
    fn from(v: AndroidUiBounds) -> Self {
        Self {
            x: v.x,
            y: v.y,
            width: v.width,
            height: v.height,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AndroidUiNodeInfo {
    pub id: u32,
    pub role: String,
    pub text: Option<String>,
    pub desc: Option<String>,
    pub resource_id: Option<String>,
    pub clickable: bool,
    pub long_clickable: bool,
    pub editable: bool,
    pub scrollable: bool,
    pub checkable: bool,
    pub checked: Option<bool>,
    pub enabled: bool,
    pub bounds: AndroidUiBounds,
}

impl From<AndroidUiNodeInfo> for UiNodeInfo {
    fn from(v: AndroidUiNodeInfo) -> Self {
        Self {
            id: v.id,
            role: v.role,
            text: v.text,
            desc: v.desc,
            resource_id: v.resource_id,
            clickable: v.clickable,
            long_clickable: v.long_clickable,
            editable: v.editable,
            scrollable: v.scrollable,
            checkable: v.checkable,
            checked: v.checked,
            enabled: v.enabled,
            bounds: v.bounds.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AndroidUiTreeSnapshot {
    pub snapshot_id: u64,
    pub package_name: Option<String>,
    pub window_count: u32,
    pub total_nodes: u32,
    pub truncated: bool,
    pub nodes: Vec<AndroidUiNodeInfo>,
}

impl From<AndroidUiTreeSnapshot> for UiTreeSnapshot {
    fn from(v: AndroidUiTreeSnapshot) -> Self {
        Self {
            snapshot_id: v.snapshot_id,
            package_name: v.package_name,
            window_count: v.window_count as usize,
            total_nodes: v.total_nodes as usize,
            truncated: v.truncated,
            nodes: v.nodes.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AndroidClickNodeResult {
    pub method: String,
    pub node_id: Option<u32>,
    pub label: Option<String>,
    pub center_x: f64,
    pub center_y: f64,
}

impl From<AndroidClickNodeResult> for ClickNodeResult {
    fn from(v: AndroidClickNodeResult) -> Self {
        Self {
            method: v.method,
            node_id: v.node_id,
            label: v.label,
            center_x: v.center_x,
            center_y: v.center_y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_llm_config_openai_defaults_and_whitespace_normalization() {
        let cfg = AndroidLlmConfig {
            provider: "  openai-compatible  ".to_string(),
            base_url: Some("  http://127.0.0.1:8080/v1  ".to_string()),
            model: "  gpt-4o-mini  ".to_string(),
            api_key: Some("\t\n".to_string()),
            timeout_ms: None,
        };
        let converted = cfg
            .to_llm_client_config(llm_client::DEFAULT_GROUNDING_TIMEOUT)
            .unwrap();
        assert_eq!(converted.provider, LlmProvider::OpenAiCompatible);
        assert_eq!(
            converted.base_url.as_deref(),
            Some("http://127.0.0.1:8080/v1")
        );
        assert_eq!(converted.model, "gpt-4o-mini");
        assert_eq!(converted.api_key, None);
        assert_eq!(converted.timeout, llm_client::DEFAULT_GROUNDING_TIMEOUT);
    }

    #[test]
    fn android_llm_config_google_ai_studio_and_express_custom_fields() {
        let google = AndroidLlmConfig {
            provider: "google-ai-studio".to_string(),
            base_url: Some("   ".to_string()),
            model: "  gemini-2.5-flash  ".to_string(),
            api_key: Some("  secret-key  ".to_string()),
            timeout_ms: Some(2500),
        };
        let converted = google
            .to_llm_client_config(llm_client::DEFAULT_GROUNDING_TIMEOUT)
            .unwrap();
        assert_eq!(converted.provider, LlmProvider::GoogleAiStudio);
        assert_eq!(converted.base_url, None);
        assert_eq!(converted.model, "gemini-2.5-flash");
        assert_eq!(converted.api_key.as_deref(), Some("secret-key"));
        assert_eq!(converted.timeout, Duration::from_millis(2500));

        let express = AndroidLlmConfig {
            provider: "  Gemini-Platform-Express  ".to_string(),
            base_url: Some("   ".to_string()),
            model: "  publishers/google/models/gemini-2.5-flash  ".to_string(),
            api_key: Some("  secret-express-key  ".to_string()),
            timeout_ms: Some(3000),
        };
        let converted = express
            .to_llm_client_config(llm_client::DEFAULT_GROUNDING_TIMEOUT)
            .unwrap();
        assert_eq!(converted.provider, LlmProvider::GeminiPlatformExpress);
        assert_eq!(converted.base_url, None);
        assert_eq!(converted.model, "publishers/google/models/gemini-2.5-flash");
        assert_eq!(converted.api_key.as_deref(), Some("secret-express-key"));
        assert_eq!(converted.timeout, Duration::from_millis(3000));
    }

    #[test]
    fn android_llm_config_rejects_invalid_inputs() {
        let default_timeout = llm_client::DEFAULT_GROUNDING_TIMEOUT;
        let empty_provider = AndroidLlmConfig {
            provider: "   ".to_string(),
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "m".to_string(),
            api_key: None,
            timeout_ms: None,
        };
        assert!(
            empty_provider
                .to_llm_client_config(default_timeout)
                .unwrap_err()
                .to_string()
                .contains("LLM provider")
        );

        let bad_provider = AndroidLlmConfig {
            provider: "lfm3-vl".to_string(),
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "m".to_string(),
            api_key: None,
            timeout_ms: None,
        };
        let msg = bad_provider
            .to_llm_client_config(default_timeout)
            .unwrap_err()
            .to_string();
        assert!(msg.contains("openai-compatible"));
        assert!(msg.contains("google-ai-studio"));
        assert!(msg.contains("gemini-platform-express"));

        let missing_openai_url = AndroidLlmConfig {
            provider: "openai-compatible".to_string(),
            base_url: None,
            model: "m".to_string(),
            api_key: None,
            timeout_ms: None,
        };
        assert!(missing_openai_url.to_llm_client_config(default_timeout).is_err());

        for provider in ["google-ai-studio", "gemini-platform-express"] {
            let missing_key = AndroidLlmConfig {
                provider: provider.to_string(),
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: None,
                timeout_ms: None,
            };
            assert!(missing_key.to_llm_client_config(default_timeout).is_err());

            let custom_url = AndroidLlmConfig {
                provider: provider.to_string(),
                base_url: Some("https://proxy.example.com".to_string()),
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("secret-key".to_string()),
                timeout_ms: None,
            };
            assert!(
                custom_url
                    .to_llm_client_config(default_timeout)
                    .unwrap_err()
                    .to_string()
                    .contains("does not accept a custom base_url")
            );
        }

        let zero_timeout = AndroidLlmConfig {
            provider: "openai-compatible".to_string(),
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "m".to_string(),
            api_key: None,
            timeout_ms: Some(0),
        };
        assert!(
            zero_timeout
                .to_llm_client_config(default_timeout)
                .unwrap_err()
                .to_string()
                .contains("must be greater than zero")
        );
    }

    #[test]
    fn android_llm_config_debug_redacts_api_key() {
        let with_key = AndroidLlmConfig {
            provider: "google-ai-studio".to_string(),
            base_url: None,
            model: "gemini-2.5-flash".to_string(),
            api_key: Some("super-secret-android-llm-key".to_string()),
            timeout_ms: None,
        };
        let dbg = format!("{with_key:?}");
        assert!(!dbg.contains("super-secret-android-llm-key"));
        assert!(dbg.contains("Some(\"[REDACTED]\")"));

        let without_key = AndroidLlmConfig {
            api_key: None,
            ..with_key
        };
        assert!(format!("{without_key:?}").contains("api_key: None"));
    }
}
