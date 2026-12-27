use std::time::Duration;

use desktop_core::app_state::CoreAppState;
use tokio::sync::mpsc;

use crate::ui::controller::{ControllerCommand, RuntimeConfig, RuntimeEvent, UiRuntimeEvent};
use crate::ui::hud::{HudAnchor, HudViewState};
use crate::ui::theme;

pub struct AppState {
    core: CoreAppState,
    window_scale: theme::WindowScalePreset,
}

impl AppState {
    pub fn new(runtime_cfg: &RuntimeConfig) -> Self {
        Self {
            core: CoreAppState::new(
                runtime_cfg.app_config.is_some(),
                runtime_cfg.startup_error.as_deref(),
            ),
            window_scale: theme::WindowScalePreset::Normal,
        }
    }

    pub fn set_controller_sender(&mut self, tx: mpsc::UnboundedSender<ControllerCommand>) {
        self.core.set_controller_sender(tx);
    }

    pub fn window_scale(&self) -> theme::WindowScalePreset {
        self.window_scale
    }

    pub fn window_size_px(&self) -> (u32, u32) {
        self.window_scale
            .window_size_px(self.core.notice().is_some(), self.core.is_text_input_open())
    }

    pub fn cycle_window_scale(&mut self) -> theme::WindowScalePreset {
        self.window_scale = self.window_scale.next();
        self.window_scale
    }

    pub fn hud_view_state_and_draft_mut(
        &mut self,
        anchor: HudAnchor,
        show_corner_button: bool,
        focus_text_input: bool,
        ime_preedit_active: bool,
    ) -> (HudViewState<'_>, &mut String) {
        let (snap, draft) = self.core.hud_snapshot_and_draft_mut();
        let hud_state = HudViewState {
            status_kind: snap.status_kind,
            status_tone: snap.status_tone,
            tool_status_label: snap.tool_status_label,
            connection: snap.connection,
            mic_muted: snap.mic_muted,
            notice: snap.notice,
            window_scale: self.window_scale,
            anchor,
            show_corner_button,
            text_input_open: snap.text_input_open,
            focus_text_input,
            ime_preedit_active,
        };
        (hud_state, draft)
    }

    /// Adaptive frame interval: 30 FPS when active/open, 10 FPS when completely idle.
    pub fn target_frame_interval(&self) -> Duration {
        if self.core.is_session_or_input_active() {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(100)
        }
    }

    pub fn toggle_session(&mut self) {
        self.core.toggle_session();
    }

    pub fn toggle_mic(&mut self) {
        self.core.toggle_mic();
    }

    pub fn dismiss_notice(&mut self) {
        self.core.dismiss_notice();
    }

    pub fn cancel_active_tools(&mut self) {
        self.core.cancel_active_tools();
    }

    pub fn is_text_input_open(&self) -> bool {
        self.core.is_text_input_open()
    }

    pub fn toggle_text_input(&mut self) {
        self.core.toggle_text_input();
    }

    pub fn close_text_input(&mut self) {
        self.core.close_text_input();
    }

    pub fn take_focus_text_input_request(&mut self) -> bool {
        self.core.take_focus_text_input_request()
    }

    pub fn submit_text_draft(&mut self) {
        self.core.submit_text_draft();
    }

    pub fn request_stop_if_active(&mut self) {
        self.core.request_stop_if_active();
    }

    pub fn handle_runtime_event(&mut self, event: UiRuntimeEvent) {
        match event {
            RuntimeEvent::Core(core_ev) => {
                self.core.handle_core_event(core_ev);
            }
            RuntimeEvent::Extension(()) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::ui::controller::{CoreUiEvent, NoticeKind};
    use live_session::ToolRegistry;

    fn test_runtime_cfg(startup_error: Option<&str>) -> RuntimeConfig {
        RuntimeConfig {
            app_config: None,
            startup_error: startup_error.map(ToString::to_string),
            tools: Arc::new(ToolRegistry::new()),
        }
    }

    #[test]
    fn startup_error_sets_error_notice_and_dismiss_clears_it() {
        let mut app = AppState::new(&test_runtime_cfg(Some("missing config")));
        assert_eq!(app.core.notice().unwrap().kind, NoticeKind::Error);
        assert_eq!(app.window_size_px(), (510, 50 + 78));

        app.dismiss_notice();
        assert!(app.core.notice().is_none());
        assert_eq!(app.window_size_px(), (510, 50));
    }

    #[test]
    fn text_input_toggle_submit_and_dynamic_window_sizing() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut app = AppState::new(&test_runtime_cfg(None));
        app.set_controller_sender(tx);

        assert!(!app.is_text_input_open());
        assert_eq!(app.window_size_px(), (510, 50));

        app.toggle_text_input();
        assert!(app.is_text_input_open());
        assert!(app.take_focus_text_input_request());
        assert!(!app.take_focus_text_input_request());
        assert_eq!(app.window_size_px(), (510, 50 + 130));

        // Blank draft is ignored.
        *app.core.text_draft_mut() = "   ".to_string();
        app.submit_text_draft();
        assert!(app.core.notice().is_none());

        // Sending while idle sets an Info notice and expands height.
        *app.core.text_draft_mut() = "Mở cài đặt".to_string();
        app.submit_text_draft();
        assert_eq!(app.core.notice().unwrap().kind, NoticeKind::Info);
        assert_eq!(app.window_size_px(), (510, 50 + 78 + 130));

        // Sending while active forwards command, clears draft, and clears Info notice.
        app.toggle_session();
        let _ = rx.try_recv().unwrap();
        app.handle_runtime_event(RuntimeEvent::Core(CoreUiEvent::SessionReady { run_id: 1 }));
        *app.core.text_draft_mut() = "Kiểm tra pin".to_string();
        app.submit_text_draft();
        assert!(app.core.text_draft().is_empty());
        assert!(app.core.notice().is_none());
        assert!(app.take_focus_text_input_request());
        match rx.try_recv().unwrap() {
            ControllerCommand::SendText { run_id: 1, text } => {
                assert_eq!(text, "Kiểm tra pin");
            }
            other => panic!("unexpected command: {other:?}"),
        }

        // Switching to Compact updates width and height cleanly.
        assert_eq!(app.cycle_window_scale(), theme::WindowScalePreset::Compact);
        assert_eq!(app.window_size_px(), (280, 40 + 96));

        app.close_text_input();
        assert!(!app.is_text_input_open());
        assert_eq!(app.window_size_px(), (220, 40));
    }
}
