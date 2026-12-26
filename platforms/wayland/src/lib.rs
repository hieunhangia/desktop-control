//! Native Linux Wayland platform adapter (Portal, PipeWire, EIS, wlr-virtual-input, ext-capture, system controls).

#[cfg(target_os = "linux")]
mod cursor;
#[cfg(target_os = "linux")]
mod eis;
#[cfg(target_os = "linux")]
pub(crate) mod ext_capture;
#[cfg(target_os = "linux")]
pub(crate) mod pipewire_common;
#[cfg(target_os = "linux")]
pub(crate) mod pipewire_snapshot;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod screen;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
pub(crate) mod token_store;
#[cfg(target_os = "linux")]
mod wlr;

#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use platform_desktop_common::control::DesktopControlPorts;
#[cfg(target_os = "linux")]
use platform_ports::{ClipboardPort, KeyboardPort, PointerPort, ScreenSnapshotPort, TextTyper};

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaylandAppIdentity {
    pub eis_client_name: &'static str,
    pub state_dir: &'static str,
}

#[cfg(target_os = "linux")]
pub use cursor::PlatformPointerProbe;
#[cfg(all(target_os = "linux", feature = "cursor-tracking"))]
pub use cursor::{
    HyprlandLayerGeometry, HyprlandMonitor, parse_hyprland_cursorpos_json,
    parse_hyprland_monitors_json, start_native_poller,
};
#[cfg(target_os = "linux")]
pub use portal::{LazyWaylandControl, is_native_wayland};
#[cfg(target_os = "linux")]
pub use screen::WaylandCaptureHandle;
#[cfg(target_os = "linux")]
pub use system::create_system_control;

#[cfg(target_os = "linux")]
pub fn create_control_ports(identity: WaylandAppIdentity) -> DesktopControlPorts {
    let ctrl = Arc::new(LazyWaylandControl::new(identity));
    DesktopControlPorts {
        typer: Arc::clone(&ctrl) as Arc<dyn TextTyper>,
        keyboard: Arc::clone(&ctrl) as Arc<dyn KeyboardPort>,
        clipboard: Arc::clone(&ctrl) as Arc<dyn ClipboardPort>,
        pointer: Arc::clone(&ctrl) as Arc<dyn PointerPort>,
        snapshot: ctrl as Arc<dyn ScreenSnapshotPort>,
    }
}
