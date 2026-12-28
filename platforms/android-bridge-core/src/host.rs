//! Pure-Rust Android host boundary types and callback trait (no UniFFI dependency).

pub use android_device_core::host::{AndroidDeviceHost, CoreSnapshotData};
use live_session::{ConnectionPhase, ServerActivityState, SessionUiSnapshot};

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

pub trait AndroidHostBridge: AndroidDeviceHost {
    fn on_event(&self, event: CoreBridgeEvent);
}
