use std::time::Duration;

use desktop_ui::renderer::NativeRenderer;
use desktop_ui::shell::{DesktopShellHost, OverlayCorner, ShellConfig, WakeCallback};

use crate::ui::app_state::AppState;
use crate::ui::controller::{RuntimeBridge, RuntimeConfig, start_runtime_bridge};
use crate::ui::hud::{HudAction, HudAnchor, HudOutput, draw_hud};
use crate::ui::theme;

pub fn overlay_corner_to_hud_anchor(corner: OverlayCorner) -> HudAnchor {
    match corner {
        OverlayCorner::TopRight => HudAnchor::TopRight,
        OverlayCorner::BottomRight => HudAnchor::BottomRight,
        OverlayCorner::BottomLeft => HudAnchor::BottomLeft,
        OverlayCorner::TopLeft => HudAnchor::TopLeft,
    }
}

struct GehihiShellHost {
    state: AppState,
    bridge: RuntimeBridge,
}

impl DesktopShellHost for GehihiShellHost {
    fn drain_runtime_events(&mut self) {
        for ev in self.bridge.drain_events() {
            self.state.handle_runtime_event(ev);
        }
    }

    fn target_frame_interval(&self) -> Duration {
        self.state.target_frame_interval()
    }

    fn is_text_input_open(&self) -> bool {
        self.state.is_text_input_open()
    }

    fn window_size_logical(&self) -> (u32, u32) {
        self.state.window_size_px()
    }

    fn draw_hud(
        &mut self,
        ctx: &egui::Context,
        corner: Option<OverlayCorner>,
        ime_preedit_active: bool,
    ) -> HudOutput {
        let focus_requested = self.state.take_focus_text_input_request();
        let (anchor, show_corner_button) = match corner {
            Some(c) => (overlay_corner_to_hud_anchor(c), true),
            None => (HudAnchor::TopCenter, false),
        };
        let (hud_state, draft) = self.state.hud_view_state_and_draft_mut(
            anchor,
            show_corner_button,
            focus_requested,
            ime_preedit_active,
        );
        draw_hud(ctx, &hud_state, draft)
    }

    fn handle_hud_action(&mut self, action: HudAction) -> bool {
        match action {
            HudAction::ToggleSession => {
                self.state.toggle_session();
                false
            }
            HudAction::ToggleMic => {
                self.state.toggle_mic();
                false
            }
            HudAction::ToggleTextInput => {
                self.state.toggle_text_input();
                true
            }
            HudAction::CloseTextInput => {
                self.state.close_text_input();
                true
            }
            HudAction::SendText => {
                self.state.submit_text_draft();
                true
            }
            HudAction::DismissNotice => {
                self.state.dismiss_notice();
                false
            }
            HudAction::CycleWindowScale => {
                self.state.cycle_window_scale();
                true
            }
            HudAction::CancelActiveTools => {
                self.state.cancel_active_tools();
                true
            }
            HudAction::CycleCorner | HudAction::CloseWindow => false,
        }
    }

    fn render_frame(
        &mut self,
        renderer: &mut NativeRenderer,
        egui_ctx: &egui::Context,
        full_output: egui::FullOutput,
        pixels_per_point: f32,
    ) -> std::result::Result<(), wgpu::SurfaceError> {
        renderer.render_frame(egui_ctx, full_output, pixels_per_point)
    }

    fn request_stop_if_active(&mut self) {
        self.state.request_stop_if_active();
    }

    fn shutdown_runtime(&mut self) {
        self.bridge.shutdown();
    }
}

pub fn run_adaptive_desktop(runtime_cfg: RuntimeConfig) -> anyhow::Result<()> {
    let config = ShellConfig {
        window_title: crate::WINDOW_TITLE,
        min_window_size: (
            theme::WINDOW_MIN_WIDTH as u32,
            theme::WINDOW_MIN_HEIGHT as u32,
        ),
        #[cfg(target_os = "linux")]
        wayland_layer_namespace: crate::WAYLAND_LAYER_NAMESPACE,
    };

    desktop_ui::shell::run_adaptive_desktop(config, move |wake: WakeCallback| {
        let mut state = AppState::new(&runtime_cfg);
        let bridge = start_runtime_bridge(runtime_cfg, Some(wake))?;
        if let Some(tx) = bridge.command_sender() {
            state.set_controller_sender(tx);
        }
        Ok(Box::new(GehihiShellHost { state, bridge }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_corner_maps_to_hud_anchor() {
        assert_eq!(
            overlay_corner_to_hud_anchor(OverlayCorner::TopRight),
            HudAnchor::TopRight
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(OverlayCorner::BottomRight),
            HudAnchor::BottomRight
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(OverlayCorner::BottomLeft),
            HudAnchor::BottomLeft
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(OverlayCorner::TopLeft),
            HudAnchor::TopLeft
        );
    }

    #[test]
    fn app_state_preserves_window_scale_across_corner_transitions() {
        let runtime_cfg = RuntimeConfig {
            app_config: None,
            startup_error: None,
            tools: std::sync::Arc::new(live_session::ToolRegistry::new()),
        };

        let mut state = AppState::new(&runtime_cfg);
        assert_eq!(state.window_scale(), theme::WindowScalePreset::Normal);

        let next = state.cycle_window_scale();
        assert_eq!(next, theme::WindowScalePreset::Compact);

        let corner = OverlayCorner::TopRight.next();
        assert_eq!(corner, OverlayCorner::BottomRight);
        assert_eq!(overlay_corner_to_hud_anchor(corner), HudAnchor::BottomRight);
        assert_eq!(state.window_scale(), theme::WindowScalePreset::Compact);
    }
}
