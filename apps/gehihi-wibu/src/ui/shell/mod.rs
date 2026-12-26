use crate::platform::{DisplayServer, detect_display_server};
use crate::ui::controller::RuntimeConfig;
#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "windows")]
pub mod win32;
pub mod winit;

use crate::ui::shell::winit::run_winit_window;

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
        select_shell_mode_with(
            detect_display_server(),
            crate::ui::shell::wayland::probe_wlr_layer_shell,
        )
    }

    #[cfg(not(target_os = "linux"))]
    {
        select_shell_mode_with(detect_display_server(), || false)
    }
}

pub fn run_adaptive_desktop(runtime_cfg: RuntimeConfig) -> anyhow::Result<()> {
    let mode = select_shell_mode();
    tracing::info!(?mode, "Starting desktop UI shell");

    match mode {
        WindowShellMode::WaylandLayerShell => {
            #[cfg(target_os = "linux")]
            {
                crate::ui::shell::wayland::run_wayland_layer_shell(runtime_cfg)
                    .map_err(|err| anyhow::anyhow!("Wayland layer-shell error: {err}"))
            }
            #[cfg(not(target_os = "linux"))]
            {
                run_winit_window(runtime_cfg)
                    .map_err(|err| anyhow::anyhow!("Standard window error: {err}"))
            }
        }
        WindowShellMode::StandardWindow => run_winit_window(runtime_cfg)
            .map_err(|err| anyhow::anyhow!("Standard window error: {err}")),
    }
}

/// Compute a normalized overlay exclusion rectangle for an anchored layer-shell window.
pub fn compute_anchored_overlay_rect(
    anchor: crate::platform::AvatarAnchor,
    window_width: f32,
    window_height: f32,
    margin: f32,
    screen_width: f32,
    screen_height: f32,
) -> Option<live_session::NormalizedRect> {
    if !window_width.is_finite()
        || !window_height.is_finite()
        || !margin.is_finite()
        || !screen_width.is_finite()
        || !screen_height.is_finite()
        || window_width <= 0.0
        || window_height <= 0.0
        || screen_width <= 0.0
        || screen_height <= 0.0
        || margin < 0.0
    {
        return None;
    }

    let (x_px, y_px) = match anchor {
        crate::platform::AvatarAnchor::TopRight => (screen_width - margin - window_width, margin),
        crate::platform::AvatarAnchor::BottomRight => (
            screen_width - margin - window_width,
            screen_height - margin - window_height,
        ),
        crate::platform::AvatarAnchor::BottomLeft => {
            (margin, screen_height - margin - window_height)
        }
        crate::platform::AvatarAnchor::TopLeft => (margin, margin),
    };

    Some(live_session::NormalizedRect {
        x: x_px / screen_width,
        y: y_px / screen_height,
        width: window_width / screen_width,
        height: window_height / screen_height,
    })
}

/// Compute a normalized overlay exclusion rectangle from physical window and monitor bounds.
#[allow(clippy::too_many_arguments)]
pub fn compute_window_overlay_rect(
    win_x: i32,
    win_y: i32,
    win_w: u32,
    win_h: u32,
    mon_x: i32,
    mon_y: i32,
    mon_w: u32,
    mon_h: u32,
) -> Option<live_session::NormalizedRect> {
    if win_w == 0 || win_h == 0 || mon_w == 0 || mon_h == 0 {
        return None;
    }
    let mw = f64::from(mon_w);
    let mh = f64::from(mon_h);
    Some(live_session::NormalizedRect {
        x: ((i64::from(win_x) - i64::from(mon_x)) as f64 / mw) as f32,
        y: ((i64::from(win_y) - i64::from(mon_y)) as f64 / mh) as f32,
        width: (f64::from(win_w) / mw) as f32,
        height: (f64::from(win_h) / mh) as f32,
    })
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

    #[test]
    fn compute_anchored_overlay_rect_handles_all_four_corners_and_invalid_inputs() {
        let tr = compute_anchored_overlay_rect(
            crate::platform::AvatarAnchor::TopRight,
            260.0,
            320.0,
            10.0,
            1920.0,
            1080.0,
        )
        .unwrap();
        assert!((tr.x - (1650.0 / 1920.0)).abs() < 1e-5);
        assert!((tr.y - (10.0 / 1080.0)).abs() < 1e-5);
        assert!((tr.width - (260.0 / 1920.0)).abs() < 1e-5);
        assert!((tr.height - (320.0 / 1080.0)).abs() < 1e-5);

        let br = compute_anchored_overlay_rect(
            crate::platform::AvatarAnchor::BottomRight,
            260.0,
            320.0,
            10.0,
            1920.0,
            1080.0,
        )
        .unwrap();
        assert!((br.x - (1650.0 / 1920.0)).abs() < 1e-5);
        assert!((br.y - (750.0 / 1080.0)).abs() < 1e-5);

        let bl = compute_anchored_overlay_rect(
            crate::platform::AvatarAnchor::BottomLeft,
            260.0,
            320.0,
            10.0,
            1920.0,
            1080.0,
        )
        .unwrap();
        assert!((bl.x - (10.0 / 1920.0)).abs() < 1e-5);
        assert!((bl.y - (750.0 / 1080.0)).abs() < 1e-5);

        let tl = compute_anchored_overlay_rect(
            crate::platform::AvatarAnchor::TopLeft,
            260.0,
            320.0,
            10.0,
            1920.0,
            1080.0,
        )
        .unwrap();
        assert!((tl.x - (10.0 / 1920.0)).abs() < 1e-5);
        assert!((tl.y - (10.0 / 1080.0)).abs() < 1e-5);

        assert_eq!(
            compute_anchored_overlay_rect(
                crate::platform::AvatarAnchor::TopRight,
                0.0,
                320.0,
                10.0,
                1920.0,
                1080.0,
            ),
            None
        );
        assert_eq!(
            compute_anchored_overlay_rect(
                crate::platform::AvatarAnchor::TopRight,
                260.0,
                320.0,
                f32::NAN,
                1920.0,
                1080.0,
            ),
            None
        );
    }

    #[test]
    fn compute_window_overlay_rect_handles_negative_monitor_origins_and_zero_sizes() {
        let r = compute_window_overlay_rect(-500, 100, 300, 400, -1920, 0, 1920, 1080).unwrap();
        assert!((r.x - (1420.0 / 1920.0)).abs() < 1e-5);
        assert!((r.y - (100.0 / 1080.0)).abs() < 1e-5);
        assert!((r.width - (300.0 / 1920.0)).abs() < 1e-5);
        assert!((r.height - (400.0 / 1080.0)).abs() < 1e-5);

        assert_eq!(compute_window_overlay_rect(0, 0, 0, 400, 0, 0, 1920, 1080), None);
        assert_eq!(compute_window_overlay_rect(0, 0, 300, 400, 0, 0, 0, 1080), None);
    }
}
