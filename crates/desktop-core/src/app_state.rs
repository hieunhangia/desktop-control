use tokio::sync::mpsc;

use crate::controller::{ControllerCommand, CoreUiEvent, NoticeBanner, NoticeKind};
use live_session::ui_state::{ConnectionPhase, SessionUiState, UiStatusKind, UiStatusTone};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreEventOutcome {
    Ignored,
    SessionReady,
    Activity,
    Interrupted,
    TurnComplete,
    PlaybackChanged(bool),
    BargeInChanged(bool),
    ScreenStateChanged(bool),
    Notice,
    Stopped,
}

pub struct CoreAppState {
    controller_tx: Option<mpsc::UnboundedSender<ControllerCommand>>,
    current_run_id: u64,
    ui_state: SessionUiState,
    notice: Option<NoticeBanner>,
    text_input_open: bool,
    text_draft: String,
    focus_text_input_requested: bool,
}

pub struct CoreHudSnapshot<'a> {
    pub status_kind: UiStatusKind,
    pub status_tone: UiStatusTone,
    pub tool_status_label: Option<&'a str>,
    pub connection: ConnectionPhase,
    pub mic_muted: bool,
    pub notice: Option<&'a NoticeBanner>,
    pub text_input_open: bool,
}

pub fn status_pill_label(kind: UiStatusKind, tool_status_label: Option<&str>) -> &str {
    if kind == UiStatusKind::ToolRunning
        && let Some(label) = tool_status_label.map(str::trim).filter(|s| !s.is_empty())
    {
        return label;
    }
    compact_status_label(kind)
}

pub fn compact_status_label(kind: UiStatusKind) -> &'static str {
    match kind {
        UiStatusKind::Idle => "Sẵn sàng",
        UiStatusKind::Connecting => "Kết nối...",
        UiStatusKind::Stopping => "Đang dừng",
        UiStatusKind::Reconnecting => "Kết nối lại",
        UiStatusKind::Listening => "Đang nghe",
        UiStatusKind::Muted => "Tắt mic",
        UiStatusKind::Speaking => "Đang nói",
        UiStatusKind::ToolRunning => "Đang xử lý",
        UiStatusKind::Thinking => "Suy nghĩ...",
    }
}

impl CoreAppState {
    pub fn new(has_app_config: bool, startup_error: Option<&str>) -> Self {
        let notice_kind = if !has_app_config {
            NoticeKind::Error
        } else {
            NoticeKind::Warning
        };
        let notice = startup_error.map(|message| NoticeBanner {
            kind: notice_kind,
            message: message.to_string(),
        });

        Self {
            controller_tx: None,
            current_run_id: 0,
            ui_state: SessionUiState::default(),
            notice,
            text_input_open: false,
            text_draft: String::new(),
            focus_text_input_requested: false,
        }
    }

    pub fn set_controller_sender(&mut self, tx: mpsc::UnboundedSender<ControllerCommand>) {
        self.controller_tx = Some(tx);
    }

    pub fn current_run_id(&self) -> u64 {
        self.current_run_id
    }

    pub fn ui_state(&self) -> &SessionUiState {
        &self.ui_state
    }

    pub fn notice(&self) -> Option<&NoticeBanner> {
        self.notice.as_ref()
    }

    pub fn set_notice(&mut self, notice: Option<NoticeBanner>) {
        self.notice = notice;
    }

    pub fn set_notice_if_none(&mut self, notice: NoticeBanner) {
        if self.notice.is_none() {
            self.notice = Some(notice);
        }
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    pub fn toggle_session(&mut self) {
        match self.ui_state.connection {
            ConnectionPhase::Idle => {
                let Some(tx) = self.controller_tx.as_ref() else {
                    self.notice = Some(NoticeBanner {
                        kind: NoticeKind::Info,
                        message: "Đang khởi động dịch vụ, vui lòng bấm lại sau giây lát."
                            .to_string(),
                    });
                    return;
                };

                self.current_run_id = self.current_run_id.wrapping_add(1);
                let run_id = self.current_run_id;
                self.notice = None;
                self.ui_state.on_connect_started();

                if tx
                    .send(ControllerCommand::Start {
                        run_id,
                        mic_muted: self.ui_state.mic_muted,
                    })
                    .is_err()
                {
                    self.ui_state.on_stopped();
                    self.notice = Some(NoticeBanner {
                        kind: NoticeKind::Error,
                        message: "Không thể kết nối tới bộ điều khiển nền. Vui lòng mở lại ứng dụng."
                            .to_string(),
                    });
                }
            }
            ConnectionPhase::Connecting | ConnectionPhase::Active => {
                self.ui_state.on_stopping();
                if let Some(tx) = self.controller_tx.as_ref() {
                    let _ = tx.send(ControllerCommand::Stop {
                        run_id: self.current_run_id,
                    });
                }
            }
            ConnectionPhase::Stopping => {}
        }
    }

    pub fn toggle_mic(&mut self) {
        if self.ui_state.connection == ConnectionPhase::Stopping {
            return;
        }
        let next_muted = !self.ui_state.mic_muted;
        self.ui_state.on_mic_muted_changed(next_muted);
        if let Some(tx) = self.controller_tx.as_ref() {
            let _ = tx.send(ControllerCommand::SetMicMuted(next_muted));
        }
    }

    pub fn cancel_active_tools(&mut self) {
        if let Some(tx) = self.controller_tx.as_ref() {
            let _ = tx.send(ControllerCommand::CancelActiveTools {
                run_id: self.current_run_id,
            });
        }
    }

    pub fn is_text_input_open(&self) -> bool {
        self.text_input_open
    }

    pub fn toggle_text_input(&mut self) {
        self.text_input_open = !self.text_input_open;
        self.focus_text_input_requested = self.text_input_open;
    }

    pub fn close_text_input(&mut self) {
        self.text_input_open = false;
        self.focus_text_input_requested = false;
    }

    pub fn take_focus_text_input_request(&mut self) -> bool {
        std::mem::take(&mut self.focus_text_input_requested)
    }

    pub fn text_draft(&self) -> &str {
        &self.text_draft
    }

    pub fn text_draft_mut(&mut self) -> &mut String {
        &mut self.text_draft
    }

    pub fn submit_text_draft(&mut self) {
        let trimmed = self.text_draft.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        match self.ui_state.connection {
            ConnectionPhase::Idle => {
                self.notice = Some(NoticeBanner {
                    kind: NoticeKind::Info,
                    message: "Hãy bấm Bắt đầu để kết nối trước khi gửi tin nhắn.".to_string(),
                });
            }
            ConnectionPhase::Connecting => {
                self.notice = Some(NoticeBanner {
                    kind: NoticeKind::Info,
                    message: "Đang kết nối tới trợ lý, vui lòng chờ giây lát...".to_string(),
                });
            }
            ConnectionPhase::Stopping => {}
            ConnectionPhase::Active => {
                let Some(tx) = self.controller_tx.as_ref() else {
                    self.notice = Some(NoticeBanner {
                        kind: NoticeKind::Error,
                        message: "Không thể gửi tin nhắn tới bộ điều khiển nền.".to_string(),
                    });
                    return;
                };
                if tx
                    .send(ControllerCommand::SendText {
                        run_id: self.current_run_id,
                        text: trimmed,
                    })
                    .is_ok()
                {
                    self.text_draft.clear();
                    if self
                        .notice
                        .as_ref()
                        .is_some_and(|n| n.kind == NoticeKind::Info)
                    {
                        self.notice = None;
                    }
                    self.focus_text_input_requested = true;
                } else {
                    self.notice = Some(NoticeBanner {
                        kind: NoticeKind::Error,
                        message: "Không thể gửi tin nhắn tới bộ điều khiển nền.".to_string(),
                    });
                }
            }
        }
    }

    pub fn request_stop_if_active(&mut self) {
        if matches!(
            self.ui_state.connection,
            ConnectionPhase::Connecting | ConnectionPhase::Active
        ) {
            self.toggle_session();
        }
    }

    pub fn is_session_or_input_active(&self) -> bool {
        self.ui_state.connection != ConnectionPhase::Idle || self.text_input_open
    }

    pub fn handle_core_event(&mut self, event: CoreUiEvent) -> CoreEventOutcome {
        match event {
            CoreUiEvent::SessionReady { run_id } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_ready();
                CoreEventOutcome::SessionReady
            }
            CoreUiEvent::Activity { run_id, activity } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_server_activity(activity);
                CoreEventOutcome::Activity
            }
            CoreUiEvent::Interrupted { run_id } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_interrupted();
                CoreEventOutcome::Interrupted
            }
            CoreUiEvent::TurnComplete { run_id } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_turn_complete();
                CoreEventOutcome::TurnComplete
            }
            CoreUiEvent::PlaybackChanged { run_id, playing } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_playback_changed(playing);
                CoreEventOutcome::PlaybackChanged(playing)
            }
            CoreUiEvent::BargeInChanged { run_id, active } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_barge_in_changed(active);
                CoreEventOutcome::BargeInChanged(active)
            }
            CoreUiEvent::ScreenStateChanged { run_id, active } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_screen_active_changed(active);
                CoreEventOutcome::ScreenStateChanged(active)
            }
            CoreUiEvent::Notice { run_id, notice } => {
                if let Some(id) = run_id
                    && id != self.current_run_id
                {
                    return CoreEventOutcome::Ignored;
                }
                self.notice = Some(notice);
                CoreEventOutcome::Notice
            }
            CoreUiEvent::Stopped { run_id } => {
                if run_id != self.current_run_id {
                    return CoreEventOutcome::Ignored;
                }
                self.ui_state.on_stopped();
                CoreEventOutcome::Stopped
            }
        }
    }

    pub fn hud_status_snapshot(&self) -> (UiStatusKind, UiStatusTone, Option<&str>) {
        let status = self.ui_state.derive_status();
        let tool_label = (status.kind == UiStatusKind::ToolRunning).then_some(status.status_text);
        (status.kind, status.tone, tool_label)
    }

    pub fn hud_snapshot_and_draft_mut(&mut self) -> (CoreHudSnapshot<'_>, &mut String) {
        let status = self.ui_state.derive_status();
        let tool_status_label =
            (status.kind == UiStatusKind::ToolRunning).then_some(status.status_text);
        let snapshot = CoreHudSnapshot {
            status_kind: status.kind,
            status_tone: status.tone,
            tool_status_label,
            connection: self.ui_state.connection,
            mic_muted: self.ui_state.mic_muted,
            notice: self.notice.as_ref(),
            text_input_open: self.text_input_open,
        };
        (snapshot, &mut self.text_draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use live_session::state::ServerActivity;

    #[test]
    fn startup_error_sets_error_notice_and_dismiss_clears_it() {
        let mut app = CoreAppState::new(false, Some("missing config"));
        assert_eq!(app.notice().unwrap().kind, NoticeKind::Error);
        app.dismiss_notice();
        assert!(app.notice().is_none());

        let warn_app = CoreAppState::new(true, Some("minor warning"));
        assert_eq!(warn_app.notice().unwrap().kind, NoticeKind::Warning);
    }

    #[test]
    fn set_notice_if_none_preserves_existing_notice() {
        let mut app = CoreAppState::new(false, Some("first"));
        app.set_notice_if_none(NoticeBanner {
            kind: NoticeKind::Warning,
            message: "second".to_string(),
        });
        assert_eq!(app.notice().unwrap().message, "first");
        app.dismiss_notice();
        app.set_notice_if_none(NoticeBanner {
            kind: NoticeKind::Warning,
            message: "second".to_string(),
        });
        assert_eq!(app.notice().unwrap().message, "second");
    }

    #[test]
    fn session_lifecycle_and_mic_and_cancel_send_expected_commands() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut app = CoreAppState::new(false, None);
        app.set_controller_sender(tx);

        assert_eq!(app.ui_state().connection, ConnectionPhase::Idle);
        app.toggle_session();
        assert_eq!(app.current_run_id(), 1);
        assert_eq!(app.ui_state().connection, ConnectionPhase::Connecting);
        match rx.try_recv().unwrap() {
            ControllerCommand::Start {
                run_id: 1,
                mic_muted: false,
            } => {}
            other => panic!("unexpected command: {other:?}"),
        }

        // Stale run_id events are ignored.
        assert_eq!(
            app.handle_core_event(CoreUiEvent::SessionReady { run_id: 99 }),
            CoreEventOutcome::Ignored
        );
        assert_eq!(app.ui_state().connection, ConnectionPhase::Connecting);

        assert_eq!(
            app.handle_core_event(CoreUiEvent::SessionReady { run_id: 1 }),
            CoreEventOutcome::SessionReady
        );
        assert_eq!(app.ui_state().connection, ConnectionPhase::Active);

        assert_eq!(
            app.handle_core_event(CoreUiEvent::Stopped { run_id: 99 }),
            CoreEventOutcome::Ignored
        );
        assert_eq!(app.ui_state().connection, ConnectionPhase::Active);

        app.toggle_mic();
        assert!(app.ui_state().mic_muted);
        assert!(matches!(
            rx.try_recv().unwrap(),
            ControllerCommand::SetMicMuted(true)
        ));

        app.cancel_active_tools();
        assert!(matches!(
            rx.try_recv().unwrap(),
            ControllerCommand::CancelActiveTools { run_id: 1 }
        ));

        assert_eq!(
            app.handle_core_event(CoreUiEvent::Activity {
                run_id: 1,
                activity: ServerActivity::tool_running("web_search", "Đang tra cứu..."),
            }),
            CoreEventOutcome::Activity
        );
        let (kind, _, detail) = app.hud_status_snapshot();
        assert_eq!(kind, UiStatusKind::ToolRunning);
        assert_eq!(detail, Some("Đang tra cứu..."));

        app.request_stop_if_active();
        assert_eq!(app.ui_state().connection, ConnectionPhase::Stopping);
        assert!(matches!(
            rx.try_recv().unwrap(),
            ControllerCommand::Stop { run_id: 1 }
        ));

        assert_eq!(
            app.handle_core_event(CoreUiEvent::Stopped { run_id: 1 }),
            CoreEventOutcome::Stopped
        );
        assert_eq!(app.ui_state().connection, ConnectionPhase::Idle);
    }

    #[test]
    fn text_input_toggle_focus_and_submit_validate_phase() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut app = CoreAppState::new(false, None);
        app.set_controller_sender(tx);

        assert!(!app.is_text_input_open());
        assert!(!app.is_session_or_input_active());
        assert!(!app.take_focus_text_input_request());

        app.toggle_text_input();
        assert!(app.is_text_input_open());
        assert!(app.is_session_or_input_active());
        assert!(app.take_focus_text_input_request());
        assert!(!app.take_focus_text_input_request());

        // Blank draft is ignored.
        *app.text_draft_mut() = "   \n\t  ".to_string();
        app.submit_text_draft();
        assert!(app.notice().is_none());
        assert!(rx.try_recv().is_err());

        // Idle preserves draft and sets Info notice.
        *app.text_draft_mut() = "  Mở cài đặt  ".to_string();
        app.submit_text_draft();
        assert_eq!(app.text_draft(), "  Mở cài đặt  ");
        assert_eq!(app.notice().map(|n| n.kind), Some(NoticeKind::Info));
        assert!(rx.try_recv().is_err());

        // Connecting preserves draft and sets Info notice.
        app.toggle_session();
        let _ = rx.try_recv().unwrap();
        app.submit_text_draft();
        assert_eq!(app.text_draft(), "  Mở cài đặt  ");
        assert_eq!(app.notice().map(|n| n.kind), Some(NoticeKind::Info));
        assert!(rx.try_recv().is_err());

        // Active sends trimmed text, clears draft, clears Info notice, requests focus.
        app.handle_core_event(CoreUiEvent::SessionReady { run_id: 1 });
        app.submit_text_draft();
        assert!(app.text_draft().is_empty());
        assert!(app.notice().is_none());
        assert!(app.take_focus_text_input_request());
        match rx.try_recv().unwrap() {
            ControllerCommand::SendText { run_id: 1, text } => {
                assert_eq!(text, "Mở cài đặt");
            }
            other => panic!("unexpected command: {other:?}"),
        }

        app.close_text_input();
        assert!(!app.is_text_input_open());
        assert!(!app.take_focus_text_input_request());
    }

    #[test]
    fn compact_status_label_covers_all_variants_concisely() {
        let variants = [
            UiStatusKind::Idle,
            UiStatusKind::Connecting,
            UiStatusKind::Stopping,
            UiStatusKind::Reconnecting,
            UiStatusKind::Listening,
            UiStatusKind::Muted,
            UiStatusKind::Speaking,
            UiStatusKind::ToolRunning,
            UiStatusKind::Thinking,
        ];

        for kind in variants {
            let label = compact_status_label(kind);
            assert!(!label.is_empty(), "label for {kind:?} must not be empty");
            assert!(
                label.chars().count() <= 12,
                "label '{label}' for {kind:?} exceeds 12 chars"
            );
        }
    }

    #[test]
    fn status_pill_label_uses_tool_detail_only_for_tool_running() {
        assert_eq!(
            status_pill_label(
                UiStatusKind::ToolRunning,
                Some("  Đang tra cứu thông tin...  ")
            ),
            "Đang tra cứu thông tin..."
        );
        assert_eq!(
            status_pill_label(UiStatusKind::ToolRunning, None),
            "Đang xử lý"
        );
        assert_eq!(
            status_pill_label(UiStatusKind::ToolRunning, Some("   ")),
            "Đang xử lý"
        );
        assert_eq!(
            status_pill_label(UiStatusKind::Listening, Some("Đang tra cứu thông tin...")),
            "Đang nghe"
        );
    }
}
