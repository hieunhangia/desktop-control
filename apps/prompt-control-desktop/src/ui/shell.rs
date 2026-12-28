use std::time::Duration;

use desktop_ui::hud::{HudAction, HudOutput};
use desktop_ui::renderer::NativeRenderer;
use desktop_ui::shell::{DesktopShellHost, OverlayCorner, ShellConfig, WakeCallback};

use crate::controller::{PromptRuntimeBridge, PromptRuntimeConfig};
use crate::ui::app_state::PromptAppState;
use crate::ui::hud::{HudAnchor, PromptHudViewState, draw_hud};
use crate::ui::theme;

pub fn overlay_corner_to_hud_anchor(corner: OverlayCorner) -> HudAnchor {
    match corner {
        OverlayCorner::TopRight => HudAnchor::TopRight,
        OverlayCorner::BottomRight => HudAnchor::BottomRight,
        OverlayCorner::BottomLeft => HudAnchor::BottomLeft,
        OverlayCorner::TopLeft => HudAnchor::TopLeft,
    }
}

struct PromptShellHost {
    state: PromptAppState,
    bridge: PromptRuntimeBridge,
}

impl DesktopShellHost for PromptShellHost {
    fn drain_runtime_events(&mut self) {
        for ev in self.bridge.drain_events() {
            self.state.handle_event(ev);
        }
    }

    fn target_frame_interval(&self) -> Duration {
        self.state.target_frame_interval()
    }

    fn is_text_input_open(&self) -> bool {
        self.state.text_input_open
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
        let view = PromptHudViewState {
            status_label: &self.state.status_label,
            status_tone: self.state.status_tone,
            running: self.state.running,
            cancelling: self.state.cancelling,
            notice: self.state.notice.as_ref(),
            logs: &self.state.logs,
            window_scale: self.state.window_scale,
            anchor,
            show_corner_button,
            text_input_open: self.state.text_input_open,
            focus_text_input: focus_requested,
            ime_preedit_active,
        };
        draw_hud(ctx, &view, &mut self.state.text_draft)
    }

    fn handle_hud_action(&mut self, action: HudAction) -> bool {
        match action {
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
                true
            }
            HudAction::CycleWindowScale => {
                self.state.cycle_window_scale();
                true
            }
            HudAction::CancelActiveTools => {
                self.state.cancel_active_task();
                true
            }
            HudAction::ToggleSession
            | HudAction::ToggleMic
            | HudAction::CycleCorner
            | HudAction::CloseWindow => false,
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

pub fn run_adaptive_desktop(runtime_cfg: PromptRuntimeConfig) -> anyhow::Result<()> {
    let config = ShellConfig {
        window_title: crate::config::WINDOW_TITLE,
        min_window_size: (
            theme::WINDOW_MIN_WIDTH as u32,
            theme::WINDOW_MIN_HEIGHT as u32,
        ),
        #[cfg(target_os = "linux")]
        wayland_layer_namespace: crate::config::WAYLAND_LAYER_NAMESPACE,
    };

    desktop_ui::shell::run_adaptive_desktop(config, move |wake: WakeCallback| {
        let mut state = PromptAppState::new(&runtime_cfg);
        let bridge = PromptRuntimeBridge::start(runtime_cfg, Some(wake))?;
        if let Some(tx) = bridge.command_sender() {
            state.set_controller_sender(tx);
        }
        Ok(Box::new(PromptShellHost { state, bridge }))
    })
}
