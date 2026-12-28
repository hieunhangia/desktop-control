//! Shared UniFFI 0.32 DTOs, callback interface, and adapter included via `#[path]`
//! by each variant's `android-bridge-*` crate.

use std::sync::Arc;

use android_bridge_core::host::{
    AndroidDeviceHost, AndroidHostBridge, CoreBridgeEvent, CoreSnapshotData, CoreUiStatus,
};
use platform_ports::{
    BrightnessInfo, ClickNodeResult, InstalledAppInfo, LaunchedAppInfo, SystemStatus,
    UiTreeSnapshot, VolumeInfo,
};

#[path = "../../android-device-core/src/ffi_device_types.rs"]
pub mod ffi_device_types;
pub use ffi_device_types::*;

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

impl AndroidDeviceHost for HostCallbackAdapter {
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
}

impl AndroidHostBridge for HostCallbackAdapter {
    fn on_event(&self, event: CoreBridgeEvent) {
        self.0.on_event(event.into());
    }
}
