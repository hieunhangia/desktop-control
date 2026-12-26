//! Shared UniFFI 0.32 DTOs, callback interface, and adapter included via `#[path]`
//! by `android-bridge-wibu` and `android-bridge-voice-device-control`.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use android_bridge_core::host::{
    AndroidHostBridge, CoreBridgeEvent, CoreSnapshotData, CoreUiStatus,
};
use platform_ports::{
    BatteryInfo, BrightnessInfo, ClickNodeResult, ConnectivityInfo, InstalledAppInfo,
    LaunchedAppInfo, SystemStatus, UiBounds, UiNodeInfo, UiTreeSnapshot, VolumeInfo,
};
use vlm_client::{DEFAULT_VLM_TIMEOUT, GroundingProfile, VlmClientConfig};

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
    pub wait: bool,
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
            wait: true,
            click_screen: true,
            scroll_screen: true,
            drag_screen: true,
            system_control: true,
            device_control: true,
        }
    }
}

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidVlmConfig {
    pub profile: String,
    pub base_url: String,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub timeout_ms: Option<u64>,
}

impl fmt::Debug for AndroidVlmConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AndroidVlmConfig")
            .field("profile", &self.profile)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_deref().map(|_| "[REDACTED]"))
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

impl AndroidVlmConfig {
    /// Convert and eagerly validate this UniFFI VLM config into [`VlmClientConfig`].
    pub fn to_vlm_client_config(&self) -> anyhow::Result<VlmClientConfig> {
        let profile_raw = self.profile.trim();
        if profile_raw.is_empty() {
            anyhow::bail!("VLM profile must not be empty");
        }
        let profile = GroundingProfile::parse(profile_raw).ok_or_else(|| {
            anyhow::anyhow!("invalid VLM profile '{profile_raw}': expected lfm3-vl or holo3.1")
        })?;

        let base_url = self.base_url.trim();
        if base_url.is_empty() {
            anyhow::bail!("VLM base_url must not be empty");
        }

        let model = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let api_key = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let timeout = match self.timeout_ms {
            Some(0) => anyhow::bail!("VLM timeout_ms must be greater than zero"),
            Some(ms) => Duration::from_millis(ms),
            None => DEFAULT_VLM_TIMEOUT,
        };

        let cfg = VlmClientConfig {
            profile,
            base_url: base_url.to_string(),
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

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidUiStatus {
    pub phase: String,
    pub kind: String,
    pub tone: String,
    pub status_text: String,
    pub activity_state: String,
    pub active_tool: Option<String>,
    pub playing: bool,
    pub mic_muted: bool,
    pub screen_active: bool,
}

impl From<CoreUiStatus> for AndroidUiStatus {
    fn from(s: CoreUiStatus) -> Self {
        Self {
            phase: s.phase,
            kind: s.kind,
            tone: s.tone,
            status_text: s.status_text,
            activity_state: s.activity_state,
            active_tool: s.active_tool,
            playing: s.playing,
            mic_muted: s.mic_muted,
            screen_active: s.screen_active,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum AndroidBridgeEvent {
    Ready {
        model: String,
        voice: String,
        web_search_enabled: bool,
    },
    UiStateChanged {
        ui: AndroidUiStatus,
    },
    ToolError {
        tool: String,
        message: String,
    },
    GoAway {
        time_left: Option<String>,
    },
    Error {
        message: String,
    },
    Stopped,
}

impl From<CoreBridgeEvent> for AndroidBridgeEvent {
    fn from(event: CoreBridgeEvent) -> Self {
        match event {
            CoreBridgeEvent::Ready {
                model,
                voice,
                web_search_enabled,
            } => Self::Ready {
                model,
                voice,
                web_search_enabled,
            },
            CoreBridgeEvent::UiStateChanged { ui } => Self::UiStateChanged { ui: ui.into() },
            CoreBridgeEvent::ToolError { tool, message } => Self::ToolError { tool, message },
            CoreBridgeEvent::GoAway { time_left } => Self::GoAway { time_left },
            CoreBridgeEvent::Error { message } => Self::Error { message },
            CoreBridgeEvent::Stopped => Self::Stopped,
        }
    }
}

#[uniffi::export(callback_interface)]
pub trait AndroidHostCallback: Send + Sync {
    fn tap(&self, x: f64, y: f64, button: String, double_click: bool) -> Result<(), BridgeError>;
    fn scroll(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        direction: String,
        ticks: u32,
    ) -> Result<(), BridgeError>;
    fn drag(&self, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> Result<(), BridgeError>;
    fn capture_snapshot(
        &self,
        max_dimension: u32,
        jpeg_quality: u8,
    ) -> Result<AndroidSnapshotData, BridgeError>;
    fn type_text(&self, text: String) -> Result<(), BridgeError>;
    fn clipboard_get(&self) -> Result<Option<String>, BridgeError>;
    fn clipboard_set(&self, text: String) -> Result<(), BridgeError>;
    fn clipboard_clear(&self) -> Result<(), BridgeError>;
    fn get_brightness(&self) -> Result<AndroidBrightnessInfo, BridgeError>;
    fn set_brightness(&self, percent: u8) -> Result<AndroidBrightnessInfo, BridgeError>;
    fn get_volume(&self) -> Result<AndroidVolumeInfo, BridgeError>;
    fn set_volume(&self, percent: u8) -> Result<AndroidVolumeInfo, BridgeError>;
    fn set_mute(&self, muted: Option<bool>) -> Result<AndroidVolumeInfo, BridgeError>;
    fn media_action(&self, action: String) -> Result<(), BridgeError>;
    fn get_system_status(&self) -> Result<AndroidSystemStatus, BridgeError>;
    fn device_navigate(&self, action: String) -> Result<(), BridgeError>;
    fn device_open_app(&self, query: String) -> Result<AndroidLaunchedAppInfo, BridgeError>;
    fn device_list_apps(
        &self,
        filter: Option<String>,
        limit: u32,
    ) -> Result<Vec<AndroidInstalledAppInfo>, BridgeError>;
    fn device_open_settings(&self, target: String) -> Result<(), BridgeError>;
    fn device_inspect_ui(
        &self,
        query: Option<String>,
        max_nodes: u32,
    ) -> Result<AndroidUiTreeSnapshot, BridgeError>;
    fn device_click_node(
        &self,
        snapshot_id: Option<u64>,
        node_id: Option<u32>,
        query: Option<String>,
        long_click: bool,
    ) -> Result<AndroidClickNodeResult, BridgeError>;
    fn on_event(&self, event: AndroidBridgeEvent);
}

pub(crate) struct HostCallbackAdapter(pub Arc<dyn AndroidHostCallback>);

impl AndroidHostBridge for HostCallbackAdapter {
    fn tap(&self, x: f64, y: f64, button: String, double_click: bool) -> anyhow::Result<()> {
        self.0
            .tap(x, y, button, double_click)
            .map_err(Into::into)
    }

    fn scroll(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        direction: String,
        ticks: u32,
    ) -> anyhow::Result<()> {
        self.0
            .scroll(x, y, direction, ticks)
            .map_err(Into::into)
    }

    fn drag(&self, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> anyhow::Result<()> {
        self.0.drag(from_x, from_y, to_x, to_y).map_err(Into::into)
    }

    fn capture_snapshot(
        &self,
        max_dimension: u32,
        jpeg_quality: u8,
    ) -> anyhow::Result<CoreSnapshotData> {
        self.0
            .capture_snapshot(max_dimension, jpeg_quality)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn type_text(&self, text: String) -> anyhow::Result<()> {
        self.0.type_text(text).map_err(Into::into)
    }

    fn clipboard_get(&self) -> anyhow::Result<Option<String>> {
        self.0.clipboard_get().map_err(Into::into)
    }

    fn clipboard_set(&self, text: String) -> anyhow::Result<()> {
        self.0.clipboard_set(text).map_err(Into::into)
    }

    fn clipboard_clear(&self) -> anyhow::Result<()> {
        self.0.clipboard_clear().map_err(Into::into)
    }

    fn get_brightness(&self) -> anyhow::Result<BrightnessInfo> {
        self.0
            .get_brightness()
            .map(Into::into)
            .map_err(Into::into)
    }

    fn set_brightness(&self, percent: u8) -> anyhow::Result<BrightnessInfo> {
        self.0
            .set_brightness(percent)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn get_volume(&self) -> anyhow::Result<VolumeInfo> {
        self.0.get_volume().map(Into::into).map_err(Into::into)
    }

    fn set_volume(&self, percent: u8) -> anyhow::Result<VolumeInfo> {
        self.0
            .set_volume(percent)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn set_mute(&self, muted: Option<bool>) -> anyhow::Result<VolumeInfo> {
        self.0.set_mute(muted).map(Into::into).map_err(Into::into)
    }

    fn media_action(&self, action: String) -> anyhow::Result<()> {
        self.0.media_action(action).map_err(Into::into)
    }

    fn get_system_status(&self) -> anyhow::Result<SystemStatus> {
        self.0
            .get_system_status()
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_navigate(&self, action: String) -> anyhow::Result<()> {
        self.0.device_navigate(action).map_err(Into::into)
    }

    fn device_open_app(&self, query: String) -> anyhow::Result<LaunchedAppInfo> {
        self.0
            .device_open_app(query)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_list_apps(
        &self,
        filter: Option<String>,
        limit: u32,
    ) -> anyhow::Result<Vec<InstalledAppInfo>> {
        let apps = self.0.device_list_apps(filter, limit)?;
        Ok(apps.into_iter().map(Into::into).collect())
    }

    fn device_open_settings(&self, target: String) -> anyhow::Result<()> {
        self.0.device_open_settings(target).map_err(Into::into)
    }

    fn device_inspect_ui(
        &self,
        query: Option<String>,
        max_nodes: u32,
    ) -> anyhow::Result<UiTreeSnapshot> {
        self.0
            .device_inspect_ui(query, max_nodes)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_click_node(
        &self,
        snapshot_id: Option<u64>,
        node_id: Option<u32>,
        query: Option<String>,
        long_click: bool,
    ) -> anyhow::Result<ClickNodeResult> {
        self.0
            .device_click_node(snapshot_id, node_id, query, long_click)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn on_event(&self, event: CoreBridgeEvent) {
        self.0.on_event(event.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlm_config_defaults_and_whitespace_normalization() {
        let cfg = AndroidVlmConfig {
            profile: "  lfm3-vl  ".to_string(),
            base_url: "  http://127.0.0.1:8080/v1  ".to_string(),
            model: Some("   ".to_string()),
            api_key: Some("\t\n".to_string()),
            timeout_ms: None,
        };
        let converted = cfg.to_vlm_client_config().unwrap();
        assert_eq!(converted.profile, GroundingProfile::Lfm3Vl);
        assert_eq!(converted.base_url, "http://127.0.0.1:8080/v1");
        assert_eq!(converted.model, None);
        assert_eq!(converted.api_key, None);
        assert_eq!(converted.timeout, DEFAULT_VLM_TIMEOUT);
    }

    #[test]
    fn vlm_config_holo3_1_custom_fields() {
        let cfg = AndroidVlmConfig {
            profile: "holo3.1".to_string(),
            base_url: "https://vlm.example.com/v1".to_string(),
            model: Some("  custom-holo  ".to_string()),
            api_key: Some("  secret-key  ".to_string()),
            timeout_ms: Some(2500),
        };
        let converted = cfg.to_vlm_client_config().unwrap();
        assert_eq!(converted.profile, GroundingProfile::Holo3_1);
        assert_eq!(converted.base_url, "https://vlm.example.com/v1");
        assert_eq!(converted.model.as_deref(), Some("custom-holo"));
        assert_eq!(converted.api_key.as_deref(), Some("secret-key"));
        assert_eq!(converted.timeout, Duration::from_millis(2500));
    }

    #[test]
    fn vlm_config_rejects_invalid_inputs() {
        let empty_profile = AndroidVlmConfig {
            profile: "   ".to_string(),
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model: None,
            api_key: None,
            timeout_ms: None,
        };
        assert!(
            empty_profile
                .to_vlm_client_config()
                .unwrap_err()
                .to_string()
                .contains("VLM profile")
        );

        let bad_profile = AndroidVlmConfig {
            profile: "qwen".to_string(),
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model: None,
            api_key: None,
            timeout_ms: None,
        };
        let bad_profile_msg = bad_profile.to_vlm_client_config().unwrap_err().to_string();
        assert!(bad_profile_msg.contains("lfm3-vl"));
        assert!(bad_profile_msg.contains("holo3.1"));

        let empty_url = AndroidVlmConfig {
            profile: "lfm3-vl".to_string(),
            base_url: "  ".to_string(),
            model: None,
            api_key: None,
            timeout_ms: None,
        };
        assert!(
            empty_url
                .to_vlm_client_config()
                .unwrap_err()
                .to_string()
                .contains("VLM base_url")
        );

        let bad_url = AndroidVlmConfig {
            profile: "lfm3-vl".to_string(),
            base_url: "ftp://example.com/v1".to_string(),
            model: None,
            api_key: None,
            timeout_ms: None,
        };
        assert!(
            bad_url
                .to_vlm_client_config()
                .unwrap_err()
                .to_string()
                .contains("base_url")
        );

        let zero_timeout = AndroidVlmConfig {
            profile: "holo3.1".to_string(),
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model: None,
            api_key: None,
            timeout_ms: Some(0),
        };
        assert!(
            zero_timeout
                .to_vlm_client_config()
                .unwrap_err()
                .to_string()
                .contains("must be greater than zero")
        );
    }

    #[test]
    fn vlm_config_debug_redacts_api_key() {
        let with_key = AndroidVlmConfig {
            profile: "holo3.1".to_string(),
            base_url: "http://127.0.0.1:8080/v1".to_string(),
            model: None,
            api_key: Some("super-secret-android-vlm-key".to_string()),
            timeout_ms: None,
        };
        let dbg = format!("{with_key:?}");
        assert!(!dbg.contains("super-secret-android-vlm-key"));
        assert!(dbg.contains("Some(\"[REDACTED]\")"));

        let without_key = AndroidVlmConfig {
            api_key: None,
            ..with_key
        };
        assert!(format!("{without_key:?}").contains("api_key: None"));
    }
}
