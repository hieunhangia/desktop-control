//! Thin wrapper binding `gewibu-voice-control-desktop` identity to `desktop_core::platform`.

use anyhow::Result;
use tokio::sync::{mpsc, watch};

pub use desktop_core::platform::{
    AvatarAnchor, CursorCoordinateSpace, DEFAULT_EYE_VIEWPORT_UV, DesktopControlPorts,
    DesktopPlatformIdentity, DisplayServer, GlobalCursorSample, GlobalPointerProbe,
    MAX_VIDEO_FRAME_BYTES, NormalizedGaze, ScreenCaptureConfig, ScreenEvent, WindowScreenRect,
    create_screen_off_sentinel_jpeg, create_system_control, cursor_to_gaze_with_eye_uv,
    detect_display_server, format_screen_error_vietnamese, init_dpi_awareness,
};

#[cfg(target_os = "linux")]
pub const IDENTITY: DesktopPlatformIdentity = DesktopPlatformIdentity {
    eis_client_name: crate::WAYLAND_EIS_CLIENT_NAME,
    state_dir: crate::WAYLAND_STATE_DIR,
};
#[cfg(not(target_os = "linux"))]
pub const IDENTITY: DesktopPlatformIdentity = DesktopPlatformIdentity {
    eis_client_name: "",
    state_dir: "",
};

pub fn create_control_ports() -> DesktopControlPorts {
    desktop_core::platform::create_control_ports(IDENTITY)
}

pub struct ScreenCaptureEngine(desktop_core::platform::ScreenCaptureEngine);

impl ScreenCaptureEngine {
    pub fn start(config: ScreenCaptureConfig, event_tx: mpsc::Sender<ScreenEvent>) -> Result<Self> {
        desktop_core::platform::ScreenCaptureEngine::start(IDENTITY, config, event_tx).map(Self)
    }

    pub fn start_cancellable(
        config: ScreenCaptureConfig,
        event_tx: mpsc::Sender<ScreenEvent>,
        cancel_rx: Option<watch::Receiver<bool>>,
    ) -> Result<Self> {
        desktop_core::platform::ScreenCaptureEngine::start_cancellable(
            IDENTITY, config, event_tx, cancel_rx,
        )
        .map(Self)
    }

    pub fn stop(self) {
        self.0.stop();
    }
}

pub struct GlobalCursorTracker(desktop_core::platform::GlobalCursorTracker);

impl GlobalCursorTracker {
    pub fn start() -> Self {
        #[cfg(target_os = "linux")]
        let layer_ns = crate::WAYLAND_LAYER_NAMESPACE;
        #[cfg(not(target_os = "linux"))]
        let layer_ns = "";
        Self(desktop_core::platform::GlobalCursorTracker::start(layer_ns))
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<GlobalCursorSample>> {
        self.0.subscribe()
    }

    pub fn external_sender(&self) -> watch::Sender<Option<GlobalCursorSample>> {
        self.0.external_sender()
    }

    pub fn has_native_global_poller(&self) -> bool {
        self.0.has_native_global_poller()
    }

    pub fn stop(self) {
        self.0.stop();
    }
}
