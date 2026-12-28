use std::time::Duration;

use desktop_platform::notice::{NoticeBanner, NoticeKind};
use desktop_ui::hud::HudStatusTone;
use prompt_agent::{PromptAgentEvent, PromptTaskOutcome};
use tokio::sync::mpsc;

use crate::controller::{PromptControllerCommand, PromptRuntimeConfig, PromptUiEvent};
use crate::ui::theme::WindowScalePreset;

pub const MAX_LOG_ENTRIES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogEntryKind {
    User,
    Step,
    Reflection,
    Tool,
    Note,
    Result,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub kind: LogEntryKind,
    pub text: String,
}

pub struct PromptAppState {
    cmd_tx: Option<mpsc::UnboundedSender<PromptControllerCommand>>,
    pub current_run_id: u64,
    pub running: bool,
    pub cancelling: bool,
    pub status_label: String,
    pub status_tone: HudStatusTone,
    pub notice: Option<NoticeBanner>,
    pub text_input_open: bool,
    pub text_draft: String,
    pub focus_text_input_requested: bool,
    pub logs: Vec<LogEntry>,
    pub window_scale: WindowScalePreset,
}

impl PromptAppState {
    pub fn new(runtime_cfg: &PromptRuntimeConfig) -> Self {
        let notice = if let Some(msg) = &runtime_cfg.startup_error {
            Some(NoticeBanner {
                kind: NoticeKind::Error,
                message: msg.clone(),
            })
        } else {
            runtime_cfg.startup_warning.as_ref().map(|msg| NoticeBanner {
                kind: NoticeKind::Warning,
                message: msg.clone(),
            })
        };

        Self {
            cmd_tx: None,
            current_run_id: 0,
            running: false,
            cancelling: false,
            status_label: "Sẵn sàng".to_string(),
            status_tone: HudStatusTone::Idle,
            notice,
            text_input_open: true,
            text_draft: String::new(),
            focus_text_input_requested: true,
            logs: Vec::new(),
            window_scale: WindowScalePreset::Normal,
        }
    }

    pub fn set_controller_sender(&mut self, tx: mpsc::UnboundedSender<PromptControllerCommand>) {
        self.cmd_tx = Some(tx);
    }

    pub fn has_visible_log(&self) -> bool {
        !self.window_scale.is_compact() && !self.logs.is_empty()
    }

    pub fn window_size_px(&self) -> (u32, u32) {
        self.window_scale.window_size_px(
            self.notice.is_some(),
            self.text_input_open,
            self.has_visible_log(),
        )
    }

    pub fn target_frame_interval(&self) -> Duration {
        if self.running || self.cancelling || self.text_input_open {
            Duration::from_millis(33)
        } else {
            Duration::from_millis(100)
        }
    }

    pub fn take_focus_text_input_request(&mut self) -> bool {
        std::mem::take(&mut self.focus_text_input_requested)
    }

    pub fn push_log(&mut self, kind: LogEntryKind, text: impl Into<String>) {
        self.logs.push(LogEntry {
            kind,
            text: text.into(),
        });
        if self.logs.len() > MAX_LOG_ENTRIES {
            let overflow = self.logs.len() - MAX_LOG_ENTRIES;
            self.logs.drain(0..overflow);
        }
    }

    pub fn submit_text_draft(&mut self) {
        if self.running || self.cancelling {
            return;
        }
        let instruction = self.text_draft.trim().to_string();
        if instruction.is_empty() {
            return;
        }

        self.text_draft.clear();
        self.current_run_id = self.current_run_id.wrapping_add(1).max(1);
        let run_id = self.current_run_id;

        self.running = true;
        self.cancelling = false;
        self.status_label = "Đang khởi chạy...".to_string();
        self.status_tone = HudStatusTone::Connecting;
        self.push_log(LogEntryKind::User, instruction.clone());

        let sent = self.cmd_tx.as_ref().is_some_and(|tx| {
            tx.send(PromptControllerCommand::RunTask {
                run_id,
                instruction,
            })
            .is_ok()
        });
        if !sent {
            let message = "Không thể gửi lệnh tới bộ điều khiển nền.".to_string();
            self.running = false;
            self.cancelling = false;
            self.status_label = "Lỗi".to_string();
            self.status_tone = HudStatusTone::Error;
            self.notice = Some(NoticeBanner {
                kind: NoticeKind::Error,
                message: message.clone(),
            });
            self.push_log(LogEntryKind::Error, message);
        }
    }

    pub fn cancel_active_task(&mut self) {
        if !self.running || self.cancelling {
            return;
        }
        self.cancelling = true;
        self.status_label = "Đang dừng".to_string();
        self.status_tone = HudStatusTone::Stopping;
        let sent = self.cmd_tx.as_ref().is_some_and(|tx| {
            tx.send(PromptControllerCommand::CancelTask {
                run_id: self.current_run_id,
            })
            .is_ok()
        });
        if !sent {
            let message = "Không thể gửi lệnh dừng tới bộ điều khiển nền.".to_string();
            self.running = false;
            self.cancelling = false;
            self.status_label = "Lỗi".to_string();
            self.status_tone = HudStatusTone::Error;
            self.notice = Some(NoticeBanner {
                kind: NoticeKind::Error,
                message: message.clone(),
            });
            self.push_log(LogEntryKind::Error, message);
        }
    }

    pub fn toggle_text_input(&mut self) {
        self.text_input_open = !self.text_input_open;
        self.focus_text_input_requested = self.text_input_open;
    }

    pub fn close_text_input(&mut self) {
        self.text_input_open = false;
        self.focus_text_input_requested = false;
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    pub fn cycle_window_scale(&mut self) -> WindowScalePreset {
        self.window_scale = self.window_scale.next();
        self.window_scale
    }

    pub fn request_stop_if_active(&mut self) {
        if self.running {
            self.cancel_active_task();
        }
    }

    pub fn handle_event(&mut self, event: PromptUiEvent) {
        match event {
            PromptUiEvent::Notice { run_id, notice } => {
                if run_id.is_none() || run_id == Some(self.current_run_id) {
                    self.notice = Some(notice);
                }
            }
            PromptUiEvent::Agent { run_id, event } => {
                if run_id != self.current_run_id {
                    return;
                }
                self.handle_agent_event(event);
            }
        }
    }

    fn handle_agent_event(&mut self, event: PromptAgentEvent) {
        match event {
            PromptAgentEvent::TaskStarted { .. } => {
                self.running = true;
                self.cancelling = false;
                self.status_label = "Đang phân tích...".to_string();
                self.status_tone = HudStatusTone::Busy;
            }
            PromptAgentEvent::StepStarted { step, max_steps } => {
                if !self.cancelling {
                    self.status_label = format!("Bước {step}/{max_steps}");
                    self.status_tone = HudStatusTone::Busy;
                }
                self.push_log(LogEntryKind::Step, format!("Bước {step}/{max_steps}"));
            }
            PromptAgentEvent::Reflection { step, text } => {
                self.push_log(LogEntryKind::Reflection, format!("[B{step}] {text}"));
            }
            PromptAgentEvent::AssistantMessage { step, text } => {
                self.push_log(LogEntryKind::Step, format!("[B{step}] {text}"));
            }
            PromptAgentEvent::ToolStarted {
                tool, status_text, ..
            } => {
                if !self.cancelling {
                    self.status_label = status_text.clone();
                    self.status_tone = HudStatusTone::Busy;
                }
                self.push_log(LogEntryKind::Tool, format!("→ {tool}: {status_text}"));
            }
            PromptAgentEvent::ToolFinished {
                tool,
                failed,
                verified,
                summary,
                ..
            } => {
                let prefix = if failed {
                    "✗"
                } else if verified == Some(true) {
                    "✓"
                } else {
                    "•"
                };
                self.push_log(LogEntryKind::Tool, format!("{prefix} {tool}: {summary}"));
            }
            PromptAgentEvent::NoteSaved { step, note } => {
                self.push_log(LogEntryKind::Note, format!("[Ghi chú B{step}] {note}"));
            }
            PromptAgentEvent::GuardrailBlocked {
                tool,
                message,
                hard_stop,
                ..
            } => {
                let kind = if hard_stop {
                    LogEntryKind::Error
                } else {
                    LogEntryKind::Note
                };
                self.push_log(kind, format!("Chặn {tool}: {message}"));
            }
            PromptAgentEvent::TaskFinished(outcome) => {
                self.running = false;
                self.cancelling = false;
                match outcome {
                    PromptTaskOutcome::Completed {
                        summary,
                        steps_used,
                    } => {
                        self.status_label = "Hoàn tất".to_string();
                        self.status_tone = HudStatusTone::Active;
                        let text = if summary.trim().is_empty() {
                            format!("Hoàn tất sau {steps_used} bước.")
                        } else {
                            format!("{summary} ({steps_used} bước)")
                        };
                        self.push_log(LogEntryKind::Result, text);
                    }
                    PromptTaskOutcome::Failed { reason, steps_used } => {
                        self.status_label = "Thất bại".to_string();
                        self.status_tone = HudStatusTone::Error;
                        self.push_log(
                            LogEntryKind::Error,
                            format!("{reason} ({steps_used} bước)"),
                        );
                        self.notice = Some(NoticeBanner {
                            kind: NoticeKind::Error,
                            message: reason,
                        });
                    }
                    PromptTaskOutcome::Cancelled { steps_used } => {
                        self.status_label = "Đã dừng".to_string();
                        self.status_tone = HudStatusTone::Muted;
                        self.push_log(
                            LogEntryKind::Note,
                            format!("Đã dừng sau {steps_used} bước."),
                        );
                    }
                    PromptTaskOutcome::MaxStepsReached {
                        steps_used,
                        last_message,
                    } => {
                        self.status_label = "Hết bước".to_string();
                        self.status_tone = HudStatusTone::Idle;
                        let msg = match last_message.filter(|s| !s.trim().is_empty()) {
                            Some(last) => format!("Đạt giới hạn {steps_used} bước: {last}"),
                            None => format!("Đạt giới hạn {steps_used} bước."),
                        };
                        self.push_log(LogEntryKind::Note, msg);
                    }
                    PromptTaskOutcome::StoppedByGuardrail {
                        message,
                        steps_used,
                        ..
                    } => {
                        self.status_label = "Dừng an toàn".to_string();
                        self.status_tone = HudStatusTone::Idle;
                        self.push_log(
                            LogEntryKind::Error,
                            format!("{message} ({steps_used} bước)"),
                        );
                        self.notice = Some(NoticeBanner {
                            kind: NoticeKind::Warning,
                            message,
                        });
                    }
                    PromptTaskOutcome::Error { message, .. } => {
                        self.status_label = "Lỗi".to_string();
                        self.status_tone = HudStatusTone::Error;
                        self.push_log(LogEntryKind::Error, message.clone());
                        let already_shown = self
                            .notice
                            .as_ref()
                            .is_some_and(|n| n.kind == NoticeKind::Error && n.message == message);
                        if !already_shown {
                            self.notice = Some(NoticeBanner {
                                kind: NoticeKind::Error,
                                message,
                            });
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use agent_core::ToolRegistry;

    use super::*;

    fn empty_runtime_cfg(
        startup_error: Option<&str>,
        startup_warning: Option<&str>,
    ) -> PromptRuntimeConfig {
        PromptRuntimeConfig {
            app_config: None,
            worker_client: None,
            reflection_client: None,
            startup_error: startup_error.map(str::to_string),
            startup_warning: startup_warning.map(str::to_string),
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
        }
    }

    #[test]
    fn initial_state_opens_composer_and_uses_active_frame_interval() {
        let mut state = PromptAppState::new(&empty_runtime_cfg(Some("Thiếu key"), None));
        assert!(state.text_input_open);
        assert!(state.take_focus_text_input_request());
        assert!(!state.take_focus_text_input_request());
        assert!(!state.running);
        assert_eq!(state.target_frame_interval(), Duration::from_millis(33));
        assert_eq!(state.notice.as_ref().map(|n| n.kind), Some(NoticeKind::Error));

        state.close_text_input();
        assert!(!state.text_input_open);
        assert_eq!(state.target_frame_interval(), Duration::from_millis(100));

        state.dismiss_notice();
        assert!(state.notice.is_none());

        let warn_state = PromptAppState::new(&empty_runtime_cfg(None, Some("Grounding tắt")));
        assert_eq!(
            warn_state.notice.as_ref().map(|n| (n.kind, n.message.as_str())),
            Some((NoticeKind::Warning, "Grounding tắt"))
        );
    }

    #[test]
    fn submit_step_reflection_tool_and_finished_transitions() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut state = PromptAppState::new(&empty_runtime_cfg(None, None));
        state.set_controller_sender(tx);

        state.text_draft = "Mở cài đặt".to_string();
        state.submit_text_draft();
        assert!(state.running);
        assert!(!state.cancelling);
        assert!(state.text_draft.is_empty());
        assert_eq!(state.current_run_id, 1);
        assert_eq!(state.logs.last().map(|l| l.kind), Some(LogEntryKind::User));

        let cmd = rx.try_recv().expect("RunTask command");
        assert!(matches!(
            cmd,
            PromptControllerCommand::RunTask { run_id: 1, instruction }
                if instruction == "Mở cài đặt"
        ));

        // Submitting while running is ignored
        state.text_draft = "Lệnh khác".to_string();
        state.submit_text_draft();
        assert!(rx.try_recv().is_err());

        // Stale event is ignored
        state.handle_event(PromptUiEvent::Agent {
            run_id: 99,
            event: PromptAgentEvent::StepStarted {
                step: 1,
                max_steps: 5,
            },
        });
        assert_eq!(state.status_label, "Đang khởi chạy...");

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::StepStarted {
                step: 2,
                max_steps: 10,
            },
        });
        assert_eq!(state.status_label, "Bước 2/10");

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::Reflection {
                step: 2,
                text: "Đang thấy màn hình chính".to_string(),
            },
        });
        assert_eq!(
            state.logs.last().map(|l| l.kind),
            Some(LogEntryKind::Reflection)
        );

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::ToolStarted {
                step: 2,
                tool: "click_screen".to_string(),
                status_text: "Đang nhấn...".to_string(),
            },
        });
        assert_eq!(state.status_label, "Đang nhấn...");

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::ToolFinished {
                step: 2,
                tool: "click_screen".to_string(),
                failed: false,
                verified: Some(true),
                summary: "ok".to_string(),
            },
        });
        assert_eq!(state.logs.last().map(|l| l.kind), Some(LogEntryKind::Tool));

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Completed {
                summary: "Đã xong".to_string(),
                steps_used: 2,
            }),
        });
        assert!(!state.running);
        assert!(!state.cancelling);
        assert_eq!(state.status_label, "Hoàn tất");
        assert_eq!(state.status_tone, HudStatusTone::Active);
        assert_eq!(state.logs.last().map(|l| l.kind), Some(LogEntryKind::Result));
    }

    #[test]
    fn cancel_transitions_and_sends_cancel_command() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut state = PromptAppState::new(&empty_runtime_cfg(None, None));
        state.set_controller_sender(tx);

        state.text_draft = "test".to_string();
        state.submit_text_draft();
        let _ = rx.try_recv().unwrap();

        state.cancel_active_task();
        assert!(state.running);
        assert!(state.cancelling);
        assert_eq!(state.status_label, "Đang dừng");
        assert_eq!(state.status_tone, HudStatusTone::Stopping);

        assert!(matches!(
            rx.try_recv().unwrap(),
            PromptControllerCommand::CancelTask { run_id: 1 }
        ));

        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Cancelled { steps_used: 1 }),
        });
        assert!(!state.running);
        assert!(!state.cancelling);
        assert_eq!(state.status_label, "Đã dừng");
    }

    #[test]
    fn cancel_active_task_when_disconnected_resets_state_with_error_tone() {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut state = PromptAppState::new(&empty_runtime_cfg(None, None));
        state.set_controller_sender(tx);

        state.text_draft = "test".to_string();
        state.submit_text_draft();
        assert!(state.running);

        drop(rx);
        state.cancel_active_task();
        assert!(!state.running);
        assert!(!state.cancelling);
        assert_eq!(state.status_label, "Lỗi");
        assert_eq!(state.status_tone, HudStatusTone::Error);
        assert_eq!(state.notice.as_ref().map(|n| n.kind), Some(NoticeKind::Error));
        assert_eq!(state.logs.last().map(|l| l.kind), Some(LogEntryKind::Error));
    }

    #[test]
    fn log_entries_are_capped_at_max_log_entries() {
        let mut state = PromptAppState::new(&empty_runtime_cfg(None, None));
        for i in 0..(MAX_LOG_ENTRIES + 15) {
            state.push_log(LogEntryKind::Note, format!("entry {i}"));
        }
        assert_eq!(state.logs.len(), MAX_LOG_ENTRIES);
        assert_eq!(state.logs[0].text, "entry 15");
        assert_eq!(
            state.logs.last().map(|l| l.text.as_str()),
            Some("entry 74")
        );
    }

    #[test]
    fn failed_and_error_outcomes_set_error_tone_and_dedupe_notice() {
        let mut state = PromptAppState::new(&empty_runtime_cfg(None, None));
        state.current_run_id = 1;
        state.running = true;
        state.handle_event(PromptUiEvent::Agent {
            run_id: 1,
            event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Failed {
                reason: "boom".to_string(),
                steps_used: 3,
            }),
        });
        assert_eq!(state.status_tone, HudStatusTone::Error);
        assert_eq!(state.status_label, "Thất bại");

        state.current_run_id = 2;
        state.running = true;
        let msg = "Lỗi cấu hình".to_string();
        state.handle_event(PromptUiEvent::Notice {
            run_id: Some(2),
            notice: NoticeBanner {
                kind: NoticeKind::Error,
                message: msg.clone(),
            },
        });
        state.handle_event(PromptUiEvent::Agent {
            run_id: 2,
            event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Error {
                message: msg.clone(),
                steps_used: 0,
            }),
        });
        assert_eq!(state.status_tone, HudStatusTone::Error);
        assert_eq!(state.status_label, "Lỗi");
        assert_eq!(
            state.notice.as_ref().map(|n| (n.kind, n.message.as_str())),
            Some((NoticeKind::Error, msg.as_str()))
        );
    }
}
