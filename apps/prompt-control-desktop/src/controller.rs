use std::sync::Arc;
use std::time::Duration;

use agent_core::ToolRegistry;
use desktop_platform::notice::{NoticeBanner, NoticeKind, WakeCallback};
use desktop_platform::tools::DesktopToolPolicy;
use llm_client::LlmClient;
use platform_ports::ScreenSnapshotPort;
use prompt_agent::{
    PromptAgentDeps, PromptAgentEvent, PromptAgentHandle, PromptTaskOutcome, spawn_prompt_task,
};
use tokio::runtime::{Builder, Runtime};
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinHandle};

use crate::config::AppConfig;

const TASK_CANCEL_JOIN_TIMEOUT: Duration = Duration::from_secs(2);
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub enum PromptControllerCommand {
    RunTask { run_id: u64, instruction: String },
    CancelTask { run_id: u64 },
}

#[derive(Debug, Clone)]
pub enum PromptUiEvent {
    Agent {
        run_id: u64,
        event: PromptAgentEvent,
    },
    Notice {
        run_id: Option<u64>,
        notice: NoticeBanner,
    },
}

#[derive(Clone)]
pub struct PromptRuntimeConfig {
    pub app_config: Option<AppConfig>,
    pub worker_client: Option<LlmClient>,
    pub reflection_client: Option<LlmClient>,
    pub startup_error: Option<String>,
    pub startup_warning: Option<String>,
    pub tools: Arc<ToolRegistry>,
    pub snapshot_port: Option<Arc<dyn ScreenSnapshotPort>>,
}

struct ActiveTask {
    run_id: u64,
    handle: PromptAgentHandle,
    task_abort: AbortHandle,
    forwarder: JoinHandle<()>,
}

pub struct PromptRuntimeBridge {
    runtime: Option<Runtime>,
    cmd_tx: Option<mpsc::UnboundedSender<PromptControllerCommand>>,
    shutdown_tx: watch::Sender<bool>,
    event_rx: mpsc::UnboundedReceiver<PromptUiEvent>,
    controller_task: Option<JoinHandle<()>>,
}

impl PromptRuntimeBridge {
    pub fn start(config: PromptRuntimeConfig, wake: Option<WakeCallback>) -> anyhow::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("prompt-desktop-runtime")
            .enable_all()
            .build()?;

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let controller_task =
            runtime.spawn(run_controller_loop(config, cmd_rx, shutdown_rx, event_tx, wake));

        Ok(Self {
            runtime: Some(runtime),
            cmd_tx: Some(cmd_tx),
            shutdown_tx,
            event_rx,
            controller_task: Some(controller_task),
        })
    }

    pub fn command_sender(&self) -> Option<mpsc::UnboundedSender<PromptControllerCommand>> {
        self.cmd_tx.clone()
    }

    pub fn drain_events(&mut self) -> Vec<PromptUiEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }

    pub fn shutdown(&mut self) {
        let _ = self.shutdown_tx.send_replace(true);
        self.cmd_tx.take();
        if let (Some(runtime), Some(handle)) = (self.runtime.as_ref(), self.controller_task.take())
        {
            runtime.block_on(async {
                let _ = tokio::time::timeout(RUNTIME_SHUTDOWN_TIMEOUT, handle).await;
            });
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
        }
    }
}

impl Drop for PromptRuntimeBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn emit_ui_event(
    event_tx: &mpsc::UnboundedSender<PromptUiEvent>,
    wake: Option<&WakeCallback>,
    event: PromptUiEvent,
) {
    if event_tx.send(event).is_ok()
        && let Some(cb) = wake
    {
        cb();
    }
}

fn emit_task_error(
    event_tx: &mpsc::UnboundedSender<PromptUiEvent>,
    wake: Option<&WakeCallback>,
    run_id: u64,
    message: String,
) {
    emit_ui_event(
        event_tx,
        wake,
        PromptUiEvent::Notice {
            run_id: Some(run_id),
            notice: NoticeBanner {
                kind: NoticeKind::Error,
                message: message.clone(),
            },
        },
    );
    emit_ui_event(
        event_tx,
        wake,
        PromptUiEvent::Agent {
            run_id,
            event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Error {
                message,
                steps_used: 0,
            }),
        },
    );
}

async fn stop_active_task(active: &mut Option<ActiveTask>) {
    let Some(task) = active.take() else {
        return;
    };
    task.handle.cancel();
    let forwarder_abort = task.forwarder.abort_handle();
    if tokio::time::timeout(TASK_CANCEL_JOIN_TIMEOUT, task.forwarder)
        .await
        .is_err()
    {
        tracing::warn!(
            run_id = task.run_id,
            timeout_ms = TASK_CANCEL_JOIN_TIMEOUT.as_millis(),
            "Timed out waiting for active prompt task to cancel; aborting task handles"
        );
        task.task_abort.abort();
        forwarder_abort.abort();
    }
}

async fn recv_cmd_or_shutdown(
    cmd_rx: &mut mpsc::UnboundedReceiver<PromptControllerCommand>,
    shutdown_rx: &mut watch::Receiver<bool>,
) -> Option<PromptControllerCommand> {
    use std::pin::pin;
    use std::task::Poll;

    if *shutdown_rx.borrow_and_update() {
        return None;
    }
    let mut recv_fut = pin!(cmd_rx.recv());
    loop {
        let step = {
            let mut changed_fut = pin!(shutdown_rx.changed());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(cmd) = recv_fut.as_mut().poll(cx) {
                    return Poll::Ready(Ok(cmd));
                }
                if let Poll::Ready(res) = changed_fut.as_mut().poll(cx) {
                    return Poll::Ready(Err(res.is_ok()));
                }
                Poll::Pending
            })
            .await
        };
        match step {
            Ok(cmd) => return cmd,
            Err(true) => {
                if *shutdown_rx.borrow_and_update() {
                    return None;
                }
            }
            Err(false) => return recv_fut.await,
        }
    }
}

async fn run_controller_loop(
    config: PromptRuntimeConfig,
    mut cmd_rx: mpsc::UnboundedReceiver<PromptControllerCommand>,
    mut shutdown_rx: watch::Receiver<bool>,
    event_tx: mpsc::UnboundedSender<PromptUiEvent>,
    wake: Option<WakeCallback>,
) {
    let mut active: Option<ActiveTask> = None;

    while let Some(cmd) = recv_cmd_or_shutdown(&mut cmd_rx, &mut shutdown_rx).await {
        match cmd {
            PromptControllerCommand::CancelTask { run_id } => {
                if let Some(task) = active.as_ref()
                    && task.run_id == run_id
                {
                    task.handle.cancel();
                }
            }
            PromptControllerCommand::RunTask {
                run_id,
                instruction,
            } => {
                if active.as_ref().is_some_and(|t| t.forwarder.is_finished())
                    && let Some(finished) = active.take()
                {
                    let _ = finished.forwarder.await;
                }
                stop_active_task(&mut active).await;

                if let Some(message) = config.startup_error.clone() {
                    emit_task_error(&event_tx, wake.as_ref(), run_id, message);
                    continue;
                }

                let (Some(app_cfg), Some(worker_client)) =
                    (config.app_config.as_ref(), config.worker_client.as_ref())
                else {
                    emit_task_error(
                        &event_tx,
                        wake.as_ref(),
                        run_id,
                        "Chưa cấu hình LLM (kiểm tra tệp .env).".to_string(),
                    );
                    continue;
                };

                let deps = PromptAgentDeps {
                    worker_client: worker_client.clone(),
                    reflection_client: config.reflection_client.clone(),
                    tools: Arc::clone(&config.tools),
                    snapshot_port: config.snapshot_port.clone(),
                    tool_policy: Some(Arc::new(DesktopToolPolicy::new())),
                    context_provider: None,
                };

                let (handle, mut agent_rx, join) =
                    spawn_prompt_task(instruction, deps, app_cfg.agent.clone());
                let task_abort = join.abort_handle();

                let event_tx_fwd = event_tx.clone();
                let wake_fwd = wake.clone();
                let forwarder = tokio::spawn(async move {
                    let mut saw_finished = false;
                    while let Some(event) = agent_rx.recv().await {
                        if matches!(event, PromptAgentEvent::TaskFinished(_)) {
                            saw_finished = true;
                        }
                        emit_ui_event(
                            &event_tx_fwd,
                            wake_fwd.as_ref(),
                            PromptUiEvent::Agent { run_id, event },
                        );
                    }
                    let synthetic_error = match join.await {
                        Ok(_) if saw_finished => None,
                        Ok(_) => Some(
                            "Tác vụ kết thúc bất thường trước khi gửi trạng thái hoàn tất."
                                .to_string(),
                        ),
                        Err(join_err) if join_err.is_panic() => {
                            Some("Tác vụ bị dừng đột ngột (panic).".to_string())
                        }
                        Err(join_err) if !saw_finished => {
                            Some(format!("Tác vụ bị lỗi nội bộ: {join_err}"))
                        }
                        Err(_) => None,
                    };
                    if let Some(message) = synthetic_error {
                        emit_ui_event(
                            &event_tx_fwd,
                            wake_fwd.as_ref(),
                            PromptUiEvent::Agent {
                                run_id,
                                event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Error {
                                    message,
                                    steps_used: 0,
                                }),
                            },
                        );
                    }
                });

                active = Some(ActiveTask {
                    run_id,
                    handle,
                    task_abort,
                    forwarder,
                });
            }
        }
    }

    stop_active_task(&mut active).await;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn missing_config_emits_error_notice_and_task_finished_and_wakes_ui() {
        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_cb: WakeCallback = {
            let wake_count = Arc::clone(&wake_count);
            Arc::new(move || {
                wake_count.fetch_add(1, Ordering::SeqCst);
            })
        };

        let mut bridge = PromptRuntimeBridge::start(
            PromptRuntimeConfig {
                app_config: None,
                worker_client: None,
                reflection_client: None,
                startup_error: Some("Thiếu cấu hình PROMPT_LLM_PROVIDER".to_string()),
                startup_warning: None,
                tools: Arc::new(ToolRegistry::new()),
                snapshot_port: None,
            },
            Some(wake_cb),
        )
        .unwrap();

        let tx = bridge.command_sender().expect("command sender");
        tx.send(PromptControllerCommand::RunTask {
            run_id: 7,
            instruction: "mở terminal".to_string(),
        })
        .unwrap();

        let mut events = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while events.len() < 2 && std::time::Instant::now() < deadline {
            events.extend(bridge.drain_events());
            if events.len() < 2 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        assert_eq!(events.len(), 2);
        assert!(matches!(
            &events[0],
            PromptUiEvent::Notice {
                run_id: Some(7),
                notice,
            } if notice.kind == NoticeKind::Error
                && notice.message.contains("PROMPT_LLM_PROVIDER")
        ));
        assert!(matches!(
            &events[1],
            PromptUiEvent::Agent {
                run_id: 7,
                event: PromptAgentEvent::TaskFinished(PromptTaskOutcome::Error {
                    message,
                    steps_used: 0,
                }),
            } if message.contains("PROMPT_LLM_PROVIDER")
        ));
        assert!(wake_count.load(Ordering::SeqCst) >= 2);

        bridge.shutdown();
    }

    #[test]
    fn closed_event_receiver_does_not_invoke_wake() {
        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_cb: WakeCallback = {
            let wake_count = Arc::clone(&wake_count);
            Arc::new(move || {
                wake_count.fetch_add(1, Ordering::SeqCst);
            })
        };

        let (event_tx, event_rx) = mpsc::unbounded_channel();
        drop(event_rx);

        emit_ui_event(
            &event_tx,
            Some(&wake_cb),
            PromptUiEvent::Notice {
                run_id: Some(1),
                notice: NoticeBanner {
                    kind: NoticeKind::Error,
                    message: "receiver closed".to_string(),
                },
            },
        );

        assert_eq!(wake_count.load(Ordering::SeqCst), 0);
    }
}
