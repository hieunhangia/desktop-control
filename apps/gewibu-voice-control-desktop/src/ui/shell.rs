use std::time::{Duration, Instant};

use avatar_wgpu::AvatarRenderPipeline;
use desktop_ui::renderer::{BackgroundRenderPass, NativeRenderer};
use desktop_ui::shell::{DesktopShellHost, OverlayCorner, ShellConfig, WakeCallback};

use crate::platform::AvatarAnchor;
use crate::ui::app_state::AvatarAppState;
use crate::ui::controller::{RuntimeBridge, RuntimeConfig, start_runtime_bridge};
use crate::ui::hud::{HudAction, HudOutput, draw_hud};
use crate::ui::renderer::{AvatarBackgroundPass, create_avatar_pipeline};
use crate::ui::theme;

pub fn overlay_corner_to_avatar_anchor(corner: OverlayCorner) -> AvatarAnchor {
    match corner {
        OverlayCorner::TopRight => AvatarAnchor::TopRight,
        OverlayCorner::BottomRight => AvatarAnchor::BottomRight,
        OverlayCorner::BottomLeft => AvatarAnchor::BottomLeft,
        OverlayCorner::TopLeft => AvatarAnchor::TopLeft,
    }
}

struct GewibuShellHost {
    state: AvatarAppState,
    bridge: RuntimeBridge,
    avatar_pipeline: Option<AvatarRenderPipeline>,
}

impl DesktopShellHost for GewibuShellHost {
    fn drain_runtime_events(&mut self) {
        for ev in self.bridge.drain_events() {
            self.state.handle_runtime_event(ev);
        }
    }

    fn tick(&mut self, now: Instant) {
        self.state.tick(now);
    }

    fn target_frame_interval(&self) -> Duration {
        self.state.target_frame_interval()
    }

    fn is_text_input_open(&self) -> bool {
        self.state.is_text_input_open()
    }

    fn window_size_logical(&self) -> (u32, u32) {
        self.state.window_scale().window_size_px()
    }

    fn set_display_scale(&mut self, scale_factor: f32) {
        self.state.set_display_scale(scale_factor);
    }

    fn on_local_cursor_moved(&mut self, x: f32, y: f32) {
        self.state.on_local_cursor_moved(x, y);
    }

    fn on_corner_changed(&mut self, corner: OverlayCorner) {
        self.state
            .set_avatar_anchor(overlay_corner_to_avatar_anchor(corner));
    }

    fn on_renderer_initialized(&mut self, renderer: &NativeRenderer) {
        self.avatar_pipeline = Some(create_avatar_pipeline(renderer));
    }

    fn on_renderer_dropped(&mut self) {
        self.avatar_pipeline = None;
    }

    fn draw_hud(
        &mut self,
        ctx: &egui::Context,
        corner: Option<OverlayCorner>,
        ime_preedit_active: bool,
    ) -> HudOutput {
        let focus_requested = self.state.take_focus_text_input_request();
        let show_corner_button = corner.is_some();
        let (hud_state, draft) = self.state.hud_view_state_and_draft_mut(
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
        let res = match (self.avatar_pipeline.as_mut(), self.state.render_input()) {
            (Some(pipeline), Some(input)) => {
                let mut bg = AvatarBackgroundPass { pipeline, input };
                let bg_dyn: &mut dyn BackgroundRenderPass = &mut bg;
                renderer.render_frame_with(Some(bg_dyn), egui_ctx, full_output, pixels_per_point)
            }
            _ => renderer.render_frame(egui_ctx, full_output, pixels_per_point),
        };
        if res.is_ok() {
            let cached_id = self
                .avatar_pipeline
                .as_ref()
                .and_then(|p| p.cached_model_id());
            self.state.release_cpu_assets_if_uploaded(cached_id);
        }
        res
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
        let bridge = start_runtime_bridge(runtime_cfg.clone(), Some(wake))?;
        let mut state = AvatarAppState::new(runtime_cfg);
        if let Some(tx) = bridge.command_sender() {
            state.set_controller_sender(tx);
        }
        Ok(Box::new(GewibuShellHost {
            state,
            bridge,
            avatar_pipeline: None,
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_corner_maps_to_avatar_anchor() {
        assert_eq!(
            overlay_corner_to_avatar_anchor(OverlayCorner::TopRight),
            AvatarAnchor::TopRight
        );
        assert_eq!(
            overlay_corner_to_avatar_anchor(OverlayCorner::BottomRight),
            AvatarAnchor::BottomRight
        );
        assert_eq!(
            overlay_corner_to_avatar_anchor(OverlayCorner::BottomLeft),
            AvatarAnchor::BottomLeft
        );
        assert_eq!(
            overlay_corner_to_avatar_anchor(OverlayCorner::TopLeft),
            AvatarAnchor::TopLeft
        );
    }

    #[test]
    fn avatar_app_state_preserves_window_scale_across_anchor_transitions() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!(
            "gehihi_wl_test_{}_{}",
            std::process::id(),
            unique
        ));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let runtime_cfg = RuntimeConfig {
            app_config: None,
            avatar_config: crate::avatar::AvatarConfig {
                avatar_dir: temp_dir.clone(),
                avatar_model: None,
            },
            voice_fx_config: voice_audio::voice_fx::VoiceFxConfig::default(),
            startup_error: None,
            tools: std::sync::Arc::new(live_session::ToolRegistry::new()),
            avatar_state_tx: None,
            preloaded_vrma: None,
        };

        let mut state = AvatarAppState::new(runtime_cfg);
        assert_eq!(state.window_scale(), theme::WindowScalePreset::OneX);

        let next = state.cycle_window_scale();
        assert_eq!(next, theme::WindowScalePreset::OnePointThreeX);

        let corner = OverlayCorner::TopRight.next();
        state.set_avatar_anchor(overlay_corner_to_avatar_anchor(corner));
        assert_eq!(corner, OverlayCorner::BottomRight);
        assert_eq!(
            state.window_scale(),
            theme::WindowScalePreset::OnePointThreeX
        );

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
