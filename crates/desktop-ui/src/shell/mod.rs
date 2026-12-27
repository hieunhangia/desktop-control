use std::sync::Arc;
use std::time::{Duration, Instant};

use desktop_core::platform::{DisplayServer, detect_display_server};

use crate::hud::{HudAction, HudOutput};
use crate::renderer::NativeRenderer;

#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "windows")]
pub mod win32;
pub mod winit;

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayCorner {
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}

impl OverlayCorner {
    pub fn next(self) -> Self {
        match self {
            Self::TopRight => Self::BottomRight,
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ShellConfig {
    pub window_title: &'static str,
    pub min_window_size: (u32, u32),
    #[cfg(target_os = "linux")]
    pub wayland_layer_namespace: &'static str,
}

pub trait DesktopShellHost {
    fn drain_runtime_events(&mut self);
    fn tick(&mut self, _now: Instant) {}
    fn target_frame_interval(&self) -> Duration;
    fn is_text_input_open(&self) -> bool;
    fn window_size_logical(&self) -> (u32, u32);
    fn set_display_scale(&mut self, _scale_factor: f32) {}
    fn on_local_cursor_moved(&mut self, _x: f32, _y: f32) {}
    fn on_corner_changed(&mut self, _corner: OverlayCorner) {}
    fn on_renderer_initialized(&mut self, _renderer: &NativeRenderer) {}
    fn on_renderer_dropped(&mut self) {}
    fn draw_hud(
        &mut self,
        ctx: &egui::Context,
        corner: Option<OverlayCorner>,
        ime_preedit_active: bool,
    ) -> HudOutput;
    fn handle_hud_action(&mut self, action: HudAction) -> bool;
    fn render_frame(
        &mut self,
        renderer: &mut NativeRenderer,
        egui_ctx: &egui::Context,
        full_output: egui::FullOutput,
        pixels_per_point: f32,
    ) -> std::result::Result<(), wgpu::SurfaceError>;
    fn request_stop_if_active(&mut self);
    fn shutdown_runtime(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowShellMode {
    WaylandLayerShell,
    StandardWindow,
}

/// Select the window shell mode for the current environment.
///
/// Uses Wayland `wlr-layer-shell` automatically when running on Wayland and the compositor
/// advertises `zwlr_layer_shell_v1`; otherwise falls back to a standard `winit` window.
/// `probe_layer_shell` is only invoked when `display_server == DisplayServer::Wayland`.
pub fn select_shell_mode_with<P>(
    display_server: DisplayServer,
    probe_layer_shell: P,
) -> WindowShellMode
where
    P: FnOnce() -> bool,
{
    if display_server == DisplayServer::Wayland && probe_layer_shell() {
        WindowShellMode::WaylandLayerShell
    } else {
        WindowShellMode::StandardWindow
    }
}

pub fn select_shell_mode() -> WindowShellMode {
    #[cfg(target_os = "linux")]
    {
        select_shell_mode_with(detect_display_server(), wayland::probe_wlr_layer_shell)
    }

    #[cfg(not(target_os = "linux"))]
    {
        select_shell_mode_with(detect_display_server(), || false)
    }
}

pub fn run_adaptive_desktop<F>(config: ShellConfig, build_host: F) -> anyhow::Result<()>
where
    F: FnOnce(WakeCallback) -> anyhow::Result<Box<dyn DesktopShellHost>>,
{
    let mode = select_shell_mode();
    tracing::info!(?mode, "Starting desktop UI shell");

    match mode {
        WindowShellMode::WaylandLayerShell => {
            #[cfg(target_os = "linux")]
            {
                wayland::run_wayland_layer_shell(config, build_host)
                    .map_err(|err| anyhow::anyhow!("Wayland layer-shell error: {err}"))
            }
            #[cfg(not(target_os = "linux"))]
            {
                winit::run_winit_window(config, build_host)
                    .map_err(|err| anyhow::anyhow!("Standard window error: {err}"))
            }
        }
        WindowShellMode::StandardWindow => winit::run_winit_window(config, build_host)
            .map_err(|err| anyhow::anyhow!("Standard window error: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn wayland_with_layer_shell_selects_wayland_layer_shell() {
        let mode = select_shell_mode_with(DisplayServer::Wayland, || true);
        assert_eq!(mode, WindowShellMode::WaylandLayerShell);
    }

    #[test]
    fn wayland_without_layer_shell_falls_back_to_standard_window() {
        let mode = select_shell_mode_with(DisplayServer::Wayland, || false);
        assert_eq!(mode, WindowShellMode::StandardWindow);
    }

    #[test]
    fn windows_and_unknown_always_select_standard_window_without_probing() {
        for server in [DisplayServer::Windows, DisplayServer::Unknown] {
            let probed = Cell::new(false);
            let mode = select_shell_mode_with(server, || {
                probed.set(true);
                true
            });
            assert_eq!(mode, WindowShellMode::StandardWindow);
            assert!(!probed.get(), "probe must not be called on {server:?}");
        }
    }
}
