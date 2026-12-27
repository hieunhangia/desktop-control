//! Thin wrapper binding `gehihi-voice-control-desktop` identity to `desktop_core::platform`.

use anyhow::Result;
use tokio::sync::{mpsc, watch};

pub use desktop_core::platform::{
    DesktopControlPorts, DesktopPlatformIdentity, DisplayServer, GlobalPointerProbe,
    MAX_VIDEO_FRAME_BYTES, ScreenCaptureConfig, ScreenEvent, create_screen_off_sentinel_jpeg,
    create_system_control, detect_display_server, format_screen_error_vietnamese, init_dpi_awareness,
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
