//! Pure-Rust Android host boundary types and callback trait (no UniFFI dependency).

use anyhow::Result;
use live_session::{ConnectionPhase, ServerActivityState, SessionUiSnapshot};
use platform_ports::{
    BrightnessInfo, ClickNodeResult, InstalledAppInfo, LaunchedAppInfo, SystemStatus,
    UiTreeSnapshot, VolumeInfo,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreSnapshotData {
    pub mime_type: String,
    pub jpeg_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreUiStatus {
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

impl From<SessionUiSnapshot> for CoreUiStatus {
    fn from(snap: SessionUiSnapshot) -> Self {
        let phase = match snap.connection {
            ConnectionPhase::Idle => "idle",
            ConnectionPhase::Connecting => "starting",
            ConnectionPhase::Active => "running",
            ConnectionPhase::Stopping => "stopping",
        }
        .to_string();

        let activity_state = match snap.activity_state {
            ServerActivityState::Idle => "idle",
            ServerActivityState::Reconnecting => "reconnecting",
            ServerActivityState::ToolRunning => "tool_running",
            ServerActivityState::Thinking => "thinking",
        }
        .to_string();

        Self {
            phase,
            kind: snap.kind.canonical_name().to_string(),
            tone: snap.tone.canonical_name().to_string(),
            status_text: snap.status_text,
            activity_state,
            active_tool: snap.active_tool,
            playing: snap.is_playing,
            mic_muted: snap.mic_muted,
            screen_active: snap.screen_active,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreBridgeEvent {
    Ready {
        model: String,
        voice: String,
        web_search_enabled: bool,
    },
    UiStateChanged {
        ui: CoreUiStatus,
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

pub trait AndroidHostBridge: Send + Sync {
    fn tap(&self, x: f64, y: f64, button: String, double_click: bool) -> Result<()>;
    fn scroll(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        direction: String,
        ticks: u32,
    ) -> Result<()>;
    fn drag(&self, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> Result<()>;
    fn capture_snapshot(&self, max_dimension: u32, jpeg_quality: u8) -> Result<CoreSnapshotData>;
    fn type_text(&self, text: String) -> Result<()>;
    fn clipboard_get(&self) -> Result<Option<String>>;
    fn clipboard_set(&self, text: String) -> Result<()>;
    fn clipboard_clear(&self) -> Result<()>;
    fn get_brightness(&self) -> Result<BrightnessInfo>;
    fn set_brightness(&self, percent: u8) -> Result<BrightnessInfo>;
    fn get_volume(&self) -> Result<VolumeInfo>;
    fn set_volume(&self, percent: u8) -> Result<VolumeInfo>;
    fn set_mute(&self, muted: Option<bool>) -> Result<VolumeInfo>;
    fn media_action(&self, action: String) -> Result<()>;
    fn get_system_status(&self) -> Result<SystemStatus>;
    fn device_navigate(&self, action: String) -> Result<()>;
    fn device_open_app(&self, query: String) -> Result<LaunchedAppInfo>;
    fn device_list_apps(
        &self,
        filter: Option<String>,
        limit: u32,
    ) -> Result<Vec<InstalledAppInfo>>;
    fn device_open_settings(&self, target: String) -> Result<()>;
    fn device_inspect_ui(
        &self,
        query: Option<String>,
        max_nodes: u32,
    ) -> Result<UiTreeSnapshot>;
    fn device_click_node(
        &self,
        snapshot_id: Option<u64>,
        node_id: Option<u32>,
        query: Option<String>,
        long_click: bool,
    ) -> Result<ClickNodeResult>;
    fn on_event(&self, event: CoreBridgeEvent);
}
