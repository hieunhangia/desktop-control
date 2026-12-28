use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use agent_core::{
    PolicyDecision, PreCallDecision, SessionGuard, ToolDeclaration, ToolPolicy, ToolRegistry,
    ToolVisualFrame, inject_guardrail_warning,
};
use chrono::Local;
use llm_client::{
    ChatMessage, ChatRequest, ChatResponse, ImageAttachment, LlmClient, ToolResultMessage,
    UserContentPart,
};
use platform_ports::ScreenSnapshotPort;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::warn;

use crate::config::{ContextProvider, PromptAgentConfig, PromptAgentEvent, PromptTaskOutcome};
use crate::memory::{
    FAIL_TASK_TOOL_NAME, FINISH_TASK_TOOL_NAME, SAVE_NOTE_TOOL_NAME, WorkingMemory,
    meta_tool_declarations,
};
use crate::prompt::{
    build_reflection_system_prompt, build_step_user_prompt, build_worker_system_prompt,
    strip_thinking_tags,
};
use crate::trajectory::TrajectoryHistory;

const EVENT_CHANNEL_CAPACITY: usize = 64;
const MAX_SUMMARY_CHARS: usize = 240;
const FORMAT_RETRY_PROMPT: &str = "Your previous response could not be parsed or was empty. Reply with either valid tool call(s) or a concise final text answer.";

#[derive(Clone)]
pub struct PromptAgentDeps {
    pub worker_client: LlmClient,
    pub reflection_client: Option<LlmClient>,
    pub tools: Arc<ToolRegistry>,
    pub snapshot_port: Option<Arc<dyn ScreenSnapshotPort>>,
    pub tool_policy: Option<Arc<dyn ToolPolicy>>,
    pub context_provider: Option<Arc<dyn ContextProvider>>,
}

#[derive(Clone)]
pub struct PromptAgentHandle {
    cancel_tx: watch::Sender<bool>,
}

impl PromptAgentHandle {
    pub fn cancel(&self) {
        let _ = self.cancel_tx.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancel_tx.borrow()
    }
}

pub fn spawn_prompt_task(
    instruction: String,
    deps: PromptAgentDeps,
    config: PromptAgentConfig,
) -> (
    PromptAgentHandle,
    mpsc::Receiver<PromptAgentEvent>,
    JoinHandle<PromptTaskOutcome>,
) {
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let (event_tx, event_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
    let handle = PromptAgentHandle { cancel_tx };
    let join = tokio::spawn(async move {
        run_prompt_task(instruction, deps, config, event_tx, cancel_rx).await
    });
    (handle, event_rx, join)
}

pub async fn run_prompt_task(
    instruction: String,
    deps: PromptAgentDeps,
    config: PromptAgentConfig,
    event_tx: mpsc::Sender<PromptAgentEvent>,
    cancel_rx: watch::Receiver<bool>,
) -> PromptTaskOutcome {
    let outcome = run_prompt_task_inner(instruction, deps, config, &event_tx, &cancel_rx).await;
    emit(&event_tx, PromptAgentEvent::TaskFinished(outcome.clone())).await;
    outcome
}

async fn run_prompt_task_inner(
    instruction: String,
    deps: PromptAgentDeps,
    config: PromptAgentConfig,
    event_tx: &mpsc::Sender<PromptAgentEvent>,
    cancel_rx: &watch::Receiver<bool>,
) -> PromptTaskOutcome {
    let instruction = instruction.trim().to_string();
    if instruction.is_empty() {
        return PromptTaskOutcome::Error {
            message: "Task instruction must not be empty.".to_string(),
            steps_used: 0,
        };
    }

    let cfg = config.sanitized();
    let all_tool_decls = combine_tool_declarations(&deps.tools);
    let worker_system_prompt = build_worker_system_prompt(cfg.platform, Local::now(), &deps.tools);
    let reflection_system_prompt = build_reflection_system_prompt(&instruction, cfg.platform);
    let reflection_client = cfg
        .enable_reflection
        .then(|| deps.reflection_client.clone().unwrap_or_else(|| deps.worker_client.clone()));

    let mut worker_history = TrajectoryHistory::new(cfg.max_trajectory_images);
    let mut reflection_history = TrajectoryHistory::new(cfg.max_trajectory_images);
    let mut memory = WorkingMemory::new();
    let mut guard = SessionGuard::new(cfg.guard_config);
    let mut last_post_action_frame: Option<ToolVisualFrame> = None;
    let mut last_step_summary: Option<String> = None;
    let mut last_assistant_text: Option<String> = None;
    let mut steps_used = 0usize;

    emit(
        event_tx,
        PromptAgentEvent::TaskStarted {
            instruction: instruction.clone(),
        },
    )
    .await;

    for step in 0..cfg.max_steps {
        if *cancel_rx.borrow() {
            return PromptTaskOutcome::Cancelled { steps_used };
        }

        emit(
            event_tx,
            PromptAgentEvent::StepStarted {
                step: step + 1,
                max_steps: cfg.max_steps,
            },
        )
        .await;
        steps_used = step + 1;

        let screenshot = match capture_step_screenshot(
            step,
            &mut last_post_action_frame,
            &deps.snapshot_port,
            cfg.screenshot_max_dimension,
            cfg.screenshot_jpeg_quality,
            cancel_rx,
        )
        .await
        {
            Ok(img) => img,
            Err(()) => return PromptTaskOutcome::Cancelled { steps_used },
        };

        let context_block = match &deps.context_provider {
            Some(provider) => match run_cancellable(cancel_rx, provider.current_context()).await {
                Some(ctx) => ctx.filter(|s| !s.trim().is_empty()),
                None => return PromptTaskOutcome::Cancelled { steps_used },
            },
            None => None,
        };

        let reflection_text = if let Some(refl_client) = &reflection_client {
            if step == 0 {
                reflection_history.push(build_user_message(
                    "Initial screen before any action.".to_string(),
                    screenshot.clone(),
                ));
                reflection_history.push(ChatMessage::Assistant {
                    text: Some("Observed initial screen.".to_string()),
                    tool_calls: Vec::new(),
                });
                None
            } else {
                let refl_user_text = last_step_summary
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| format!("Previous step result:\n{s}\n\nReflect on progress using the latest screenshot."))
                    .unwrap_or_else(|| "Reflect on progress using the latest screenshot.".to_string());
                reflection_history.push(build_user_message(refl_user_text, screenshot.clone()));

                let req = ChatRequest {
                    system_instruction: Some(reflection_system_prompt.clone()),
                    messages: reflection_history.messages().to_vec(),
                    tools: Vec::new(),
                    temperature: Some(0.0),
                    max_tokens: cfg.reflection_max_tokens,
                    json_mode: false,
                };
                match run_cancellable(cancel_rx, refl_client.chat(&req)).await {
                    None => return PromptTaskOutcome::Cancelled { steps_used },
                    Some(Ok(resp)) => {
                        let cleaned = resp
                            .text
                            .as_deref()
                            .map(strip_thinking_tags)
                            .filter(|s| !s.is_empty());
                        if let Some(text) = cleaned {
                            reflection_history.push(ChatMessage::Assistant {
                                text: Some(text.clone()),
                                tool_calls: Vec::new(),
                            });
                            emit(
                                event_tx,
                                PromptAgentEvent::Reflection {
                                    step: steps_used,
                                    text: text.clone(),
                                },
                            )
                            .await;
                            Some(text)
                        } else {
                            let _ = reflection_history.pop();
                            None
                        }
                    }
                    Some(Err(err)) => {
                        let _ = reflection_history.pop();
                        warn!(
                            step = steps_used,
                            error = %err,
                            "reflection LLM request failed; continuing without reflection"
                        );
                        None
                    }
                }
            }
        } else {
            None
        };

        let notes_block = memory.format_for_prompt();
        let worker_user_prompt = build_step_user_prompt(
            step,
            &instruction,
            reflection_text.as_deref(),
            notes_block.as_deref(),
            context_block.as_deref(),
        );
        worker_history.push(build_user_message(worker_user_prompt, screenshot));

        let resp = match call_worker_with_retries(
            &deps.worker_client,
            &worker_system_prompt,
            worker_history.messages(),
            &all_tool_decls,
            cfg.worker_temperature,
            cfg.worker_max_tokens,
            cfg.max_format_retries,
            cancel_rx,
        )
        .await
        {
            WorkerCallResult::Ok(r) => r,
            WorkerCallResult::Cancelled => {
                return PromptTaskOutcome::Cancelled { steps_used };
            }
            WorkerCallResult::Err(message) => {
                return PromptTaskOutcome::Error {
                    message,
                    steps_used,
                };
            }
        };

        worker_history.push(ChatMessage::Assistant {
            text: resp.text.clone(),
            tool_calls: resp.tool_calls.clone(),
        });

        if let Some(text) = resp.text.clone() {
            last_assistant_text = Some(text.clone());
            emit(
                event_tx,
                PromptAgentEvent::AssistantMessage {
                    step: steps_used,
                    text,
                },
            )
            .await;
        }

        if resp.tool_calls.is_empty() {
            if resp.finish_reason.as_deref().is_some_and(|r| {
                r.eq_ignore_ascii_case("length") || r.eq_ignore_ascii_case("max_tokens")
            }) {
                return PromptTaskOutcome::Error {
                    message: "Worker LLM response was truncated (max tokens reached).".to_string(),
                    steps_used,
                };
            }
            return PromptTaskOutcome::Completed {
                summary: resp.text.unwrap_or_default(),
                steps_used,
            };
        }

        let mut tool_results = Vec::with_capacity(resp.tool_calls.len());
        let mut step_summaries = Vec::with_capacity(resp.tool_calls.len());
        let mut any_call_failed_or_blocked = false;

        for call in resp.tool_calls {
            if *cancel_rx.borrow() {
                return PromptTaskOutcome::Cancelled { steps_used };
            }

            if !deps.tools.contains(call.name.as_str()) {
                match call.name.as_str() {
                    FINISH_TASK_TOOL_NAME => {
                        if any_call_failed_or_blocked {
                            let err_msg = "Cannot finish_task in the same turn as a failed or blocked action; inspect the latest state first.";
                            step_summaries.push(format!("- {FINISH_TASK_TOOL_NAME}: error ({err_msg})"));
                            tool_results.push(ToolResultMessage {
                                call_id: call.id,
                                name: call.name,
                                response: json!({ "error": err_msg }),
                            });
                            continue;
                        }
                        let summary = call
                            .args
                            .get("summary")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .or_else(|| last_assistant_text.clone())
                            .unwrap_or_else(|| "Task completed.".to_string());
                        return PromptTaskOutcome::Completed {
                            summary,
                            steps_used,
                        };
                    }
                    FAIL_TASK_TOOL_NAME => {
                        let reason = call
                            .args
                            .get("reason")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| "Task failed.".to_string());
                        return PromptTaskOutcome::Failed { reason, steps_used };
                    }
                    SAVE_NOTE_TOOL_NAME => {
                        let raw_note = call
                            .args
                            .get("note")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        match memory.push(raw_note) {
                            Ok(count) => {
                                let saved = raw_note.trim().to_string();
                                emit(
                                    event_tx,
                                    PromptAgentEvent::NoteSaved {
                                        step: steps_used,
                                        note: saved,
                                    },
                                )
                                .await;
                                step_summaries
                                    .push(format!("- {SAVE_NOTE_TOOL_NAME}: saved ({count})"));
                                tool_results.push(ToolResultMessage {
                                    call_id: call.id,
                                    name: call.name,
                                    response: json!({ "ok": true, "notes_count": count }),
                                });
                            }
                            Err(msg) => {
                                any_call_failed_or_blocked = true;
                                step_summaries
                                    .push(format!("- {SAVE_NOTE_TOOL_NAME}: error ({msg})"));
                                tool_results.push(ToolResultMessage {
                                    call_id: call.id,
                                    name: call.name,
                                    response: json!({ "error": msg }),
                                });
                            }
                        }
                        continue;
                    }
                    _ => {}
                }
            }

            let signature = if deps.tools.counts_toward_budget(&call.name) {
                match guard.before_call(&call.name, &call.args) {
                    PreCallDecision::Allow { signature } => Some(signature),
                    PreCallDecision::Block(block) => {
                        last_post_action_frame = None;
                        any_call_failed_or_blocked = true;
                        emit(
                            event_tx,
                            PromptAgentEvent::GuardrailBlocked {
                                step: steps_used,
                                tool: call.name.clone(),
                                reason: block.reason,
                                hard_stop: block.hard_stop,
                                message: block.message.clone(),
                            },
                        )
                        .await;
                        if block.hard_stop {
                            return PromptTaskOutcome::StoppedByGuardrail {
                                reason: block.reason,
                                message: block.message,
                                steps_used,
                            };
                        }
                        step_summaries.push(format!(
                            "- {}: blocked ({})",
                            call.name,
                            truncate_chars(&block.message, MAX_SUMMARY_CHARS)
                        ));
                        tool_results.push(ToolResultMessage {
                            call_id: call.id,
                            name: call.name,
                            response: block.to_response_value(),
                        });
                        continue;
                    }
                }
            } else {
                None
            };

            if let Some(policy) = &deps.tool_policy
                && let PolicyDecision::Deny(denial) = policy.evaluate(&call.name, &call.args)
            {
                last_post_action_frame = None;
                any_call_failed_or_blocked = true;
                if let Some(sig) = signature {
                    let _ = guard.after_call(sig, true, None);
                }
                let summary = format!("denied ({})", denial.code);
                emit(
                    event_tx,
                    PromptAgentEvent::ToolFinished {
                        step: steps_used,
                        tool: call.name.clone(),
                        failed: true,
                        verified: None,
                        summary: summary.clone(),
                    },
                )
                .await;
                step_summaries.push(format!("- {}: {summary}", call.name));
                tool_results.push(ToolResultMessage {
                    call_id: call.id,
                    name: call.name,
                    response: denial.to_response_value(),
                });
                continue;
            }

            emit(
                event_tx,
                PromptAgentEvent::ToolStarted {
                    step: steps_used,
                    tool: call.name.clone(),
                    status_text: deps.tools.busy_status_text(&call.name).to_string(),
                },
            )
            .await;

            let Some(outcome) = run_cancellable(
                cancel_rx,
                deps.tools
                    .execute_with_timeout(&call.name, &call.args, cfg.tool_execution_timeout),
            )
            .await
            else {
                return PromptTaskOutcome::Cancelled { steps_used };
            };

            if outcome.failed {
                any_call_failed_or_blocked = true;
            }
            let verified = outcome.response.get("verified").and_then(Value::as_bool);
            let mut response = outcome.response;
            if let Some(sig) = signature
                && let Some(warning) = guard.after_call(sig, outcome.failed, outcome.observation)
            {
                inject_guardrail_warning(&mut response, warning);
            }
            last_post_action_frame = outcome.post_action_frame;

            let summary = summarize_tool_outcome(outcome.failed, verified, &response);
            emit(
                event_tx,
                PromptAgentEvent::ToolFinished {
                    step: steps_used,
                    tool: call.name.clone(),
                    failed: outcome.failed,
                    verified,
                    summary: summary.clone(),
                },
            )
            .await;
            step_summaries.push(format!("- {}: {summary}", call.name));
            tool_results.push(ToolResultMessage {
                call_id: call.id,
                name: call.name,
                response,
            });
        }

        worker_history.push(ChatMessage::ToolResults {
            results: tool_results,
        });
        last_step_summary = Some(step_summaries.join("\n"));
    }

    PromptTaskOutcome::MaxStepsReached {
        steps_used,
        last_message: last_assistant_text,
    }
}

fn combine_tool_declarations(registry: &ToolRegistry) -> Vec<ToolDeclaration> {
    let mut decls = registry.declarations();
    for meta in meta_tool_declarations() {
        if !registry.contains(&meta.name) {
            decls.push(meta);
        }
    }
    decls
}

fn build_user_message(text: String, screenshot: Option<ImageAttachment>) -> ChatMessage {
    let mut parts = vec![UserContentPart::Text(text)];
    if let Some(img) = screenshot {
        parts.push(UserContentPart::Image(img));
    }
    ChatMessage::User { parts }
}

async fn capture_step_screenshot(
    step: usize,
    last_post_action_frame: &mut Option<ToolVisualFrame>,
    snapshot_port: &Option<Arc<dyn ScreenSnapshotPort>>,
    max_dimension: u32,
    jpeg_quality: u8,
    cancel_rx: &watch::Receiver<bool>,
) -> Result<Option<ImageAttachment>, ()> {
    if step > 0
        && let Some(frame) = last_post_action_frame.take()
    {
        return Ok(Some(ImageAttachment {
            mime_type: frame.mime_type.to_string(),
            data: frame.data,
        }));
    }

    let Some(port) = snapshot_port.as_ref().map(Arc::clone) else {
        return Ok(None);
    };

    let task = tokio::task::spawn_blocking(move || port.capture_snapshot(max_dimension, jpeg_quality));
    let Some(join_res) = run_cancellable(cancel_rx, task).await else {
        return Err(());
    };
    match join_res {
        Ok(Ok(snapshot)) => Ok(Some(ImageAttachment {
            mime_type: snapshot.mime_type.to_string(),
            data: snapshot.data,
        })),
        Ok(Err(err)) => {
            warn!(step = step + 1, error = %err, "screen snapshot capture failed; continuing without screenshot");
            Ok(None)
        }
        Err(err) => {
            warn!(step = step + 1, error = %err, "screen snapshot task panicked; continuing without screenshot");
            Ok(None)
        }
    }
}

enum WorkerCallResult {
    Ok(ChatResponse),
    Cancelled,
    Err(String),
}

#[allow(clippy::too_many_arguments)]
async fn call_worker_with_retries(
    client: &LlmClient,
    system_instruction: &str,
    history_messages: &[ChatMessage],
    tools: &[ToolDeclaration],
    temperature: Option<f32>,
    max_tokens: Option<u32>,
    max_format_retries: usize,
    cancel_rx: &watch::Receiver<bool>,
) -> WorkerCallResult {
    let mut attempt = 0usize;
    loop {
        let mut messages = history_messages.to_vec();
        if attempt > 0 {
            if let Some(ChatMessage::User { parts }) = messages.last_mut() {
                parts.push(UserContentPart::Text(FORMAT_RETRY_PROMPT.to_string()));
            } else {
                messages.push(ChatMessage::User {
                    parts: vec![UserContentPart::Text(FORMAT_RETRY_PROMPT.to_string())],
                });
            }
        }
        let req = ChatRequest {
            system_instruction: Some(system_instruction.to_string()),
            messages,
            tools: tools.to_vec(),
            temperature,
            max_tokens,
            json_mode: false,
        };
        let Some(res) = run_cancellable(cancel_rx, client.chat(&req)).await else {
            return WorkerCallResult::Cancelled;
        };
        match res {
            Ok(resp) => return WorkerCallResult::Ok(resp),
            Err(err) => {
                if attempt < max_format_retries && llm_client::is_response_format_error(&err) {
                    warn!(
                        attempt = attempt + 1,
                        max_format_retries,
                        error = %err,
                        "retrying worker LLM call after format/empty response error"
                    );
                    attempt += 1;
                    continue;
                }
                return WorkerCallResult::Err(format!("{err:#}"));
            }
        }
    }
}

fn summarize_tool_outcome(failed: bool, verified: Option<bool>, response: &Value) -> String {
    if failed {
        let msg = response
            .get("error")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| response.to_string());
        return format!("failed: {}", truncate_chars(&msg, MAX_SUMMARY_CHARS));
    }
    let ok_false = response.get("ok") == Some(&Value::Bool(false));
    let status = response
        .pointer("/verification/status")
        .and_then(Value::as_str);
    if verified == Some(false) || ok_false {
        return match status {
            Some(s) => format!("unchanged (ok=false, verified=false, verification={s})"),
            None => "unchanged (ok=false, verified=false)".to_string(),
        };
    }
    if let Some(status) = status {
        if status == "unchanged" {
            return "unchanged (verification=unchanged)".to_string();
        }
        return format!("ok (verification={status})");
    }
    match verified {
        Some(true) => "ok (verified=true)".to_string(),
        Some(false) => "unchanged (ok=false, verified=false)".to_string(),
        None => truncate_chars(&response.to_string(), MAX_SUMMARY_CHARS),
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    match input.char_indices().nth(max_chars) {
        None => input.to_string(),
        Some((cutoff, _)) => format!("{}...", input[..cutoff].trim_end()),
    }
}

async fn emit(event_tx: &mpsc::Sender<PromptAgentEvent>, event: PromptAgentEvent) {
    let _ = event_tx.send(event).await;
}

async fn run_cancellable<F>(cancel_rx: &watch::Receiver<bool>, fut: F) -> Option<F::Output>
where
    F: Future,
{
    let mut rx = cancel_rx.clone();
    if *rx.borrow_and_update() {
        return None;
    }
    let mut fut = pin!(fut);
    loop {
        let outcome = {
            let mut changed = pin!(rx.changed());
            std::future::poll_fn(|cx| {
                if let Poll::Ready(out) = fut.as_mut().poll(cx) {
                    return Poll::Ready(Ok(out));
                }
                if let Poll::Ready(res) = changed.as_mut().poll(cx) {
                    return Poll::Ready(Err(res.is_ok()));
                }
                Poll::Pending
            })
            .await
        };
        match outcome {
            Ok(out) => return Some(out),
            Err(true) => {
                if *rx.borrow_and_update() {
                    return None;
                }
            }
            Err(false) => return Some(fut.await),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use agent_core::{
        BoxFuture, GuardBlockReason, PolicyDenial, SessionGuardConfig, Tool, ToolDeclaration,
        ToolObservation, ToolOutcome,
    };
    use bytes::Bytes;
    use llm_client::{LlmClientConfig, LlmProvider};
    use platform_ports::ScreenSnapshot;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;
    use crate::config::PromptAgentPlatform;

    struct MockResponse {
        status_line: &'static str,
        body: String,
    }

    async fn spawn_mock_llm(
        responses: Vec<MockResponse>,
    ) -> (String, Arc<Mutex<Vec<Value>>>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured);

        let handle = tokio::spawn(async move {
            loop {
                let next = queue.lock().await.pop_front();
                let Some(resp) = next else {
                    break;
                };
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let Ok(n) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let header_str = std::str::from_utf8(&buf[..header_end]).unwrap();
                let mut content_length = 0usize;
                for line in header_str.lines() {
                    if let Some((name, val)) = line.split_once(':')
                        && name.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_length = val.trim().parse().unwrap_or(0);
                    }
                }
                while buf.len() < header_end + content_length {
                    let Ok(n) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let json_body: Value =
                    serde_json::from_slice(&buf[header_end..header_end + content_length]).unwrap();
                captured_clone.lock().await.push(json_body);

                let raw = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.status_line,
                    resp.body.len(),
                    resp.body
                );
                let _ = socket.write_all(raw.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        (format!("http://{addr}"), captured, handle)
    }

    fn make_client(base_url: String) -> LlmClient {
        let cfg = LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some(base_url),
            model: "test-model".to_string(),
            api_key: None,
            timeout: Duration::from_secs(5),
        };
        LlmClient::new(&cfg).unwrap()
    }

    fn openai_text_resp(text: &str) -> MockResponse {
        MockResponse {
            status_line: "HTTP/1.1 200 OK",
            body: json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": text }
                }]
            })
            .to_string(),
        }
    }

    fn openai_tool_calls_resp(text: Option<&str>, calls: Value) -> MockResponse {
        MockResponse {
            status_line: "HTTP/1.1 200 OK",
            body: json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": text,
                        "tool_calls": calls
                    }
                }]
            })
            .to_string(),
        }
    }

    fn tool_call_json(id: &str, name: &str, args: Value) -> Value {
        json!({
            "id": id,
            "type": "function",
            "function": {
                "name": name,
                "arguments": args.to_string()
            }
        })
    }

    struct FakeSnapshotPort {
        calls: AtomicUsize,
    }

    impl ScreenSnapshotPort for FakeSnapshotPort {
        fn capture_snapshot(&self, _max_dimension: u32, _jpeg_quality: u8) -> anyhow::Result<ScreenSnapshot> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ScreenSnapshot {
                mime_type: "image/jpeg",
                data: Bytes::from_static(b"initial-frame"),
                width: 100,
                height: 100,
                source_width: 100,
                source_height: 100,
            })
        }
    }

    struct ClickTool {
        calls: Arc<AtomicUsize>,
        with_frame: bool,
        delay: Duration,
        fail: bool,
    }

    impl Tool for ClickTool {
        fn name(&self) -> &'static str {
            "click_target"
        }

        fn declaration(&self) -> ToolDeclaration {
            ToolDeclaration {
                name: "click_target".to_string(),
                description: "Click a UI element".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": { "target": { "type": "string" } },
                    "required": ["target"]
                }),
            }
        }

        fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let with_frame = self.with_frame;
            let delay = self.delay;
            let fail = self.fail;
            let target = args
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string();
            Box::pin(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                if fail {
                    return ToolOutcome::err("click failed").with_observation(ToolObservation {
                        mutates_ui: true,
                        screen_changed: Some(false),
                        screen_fingerprint: Some(1),
                    });
                }
                let mut outcome = ToolOutcome::ok(json!({
                    "verified": true,
                    "target": target,
                    "verification": { "status": "changed" }
                }))
                .with_observation(ToolObservation {
                    mutates_ui: true,
                    screen_changed: Some(true),
                    screen_fingerprint: Some(2),
                });
                if with_frame {
                    outcome = outcome.with_post_action_frame(
                        "image/png",
                        Bytes::from_static(b"post-action-frame"),
                    );
                }
                outcome
            })
        }
    }

    struct DenyClickPolicy;

    impl ToolPolicy for DenyClickPolicy {
        fn evaluate(&self, tool_name: &str, _args: &Value) -> PolicyDecision {
            if tool_name == "click_target" {
                PolicyDecision::Deny(PolicyDenial::new("forbidden", "click denied by policy"))
            } else {
                PolicyDecision::Allow
            }
        }
    }

    async fn drain_events(mut rx: mpsc::Receiver<PromptAgentEvent>) -> Vec<PromptAgentEvent> {
        let mut events = Vec::new();
        while let Some(ev) = rx.recv().await {
            events.push(ev);
        }
        events
    }

    #[tokio::test]
    async fn empty_instruction_returns_error_and_emits_finished() {
        let (url, _, _) = spawn_mock_llm(vec![]).await;
        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let (_handle, rx, join) =
            spawn_prompt_task("   ".to_string(), deps, PromptAgentConfig::default());
        let outcome = join.await.unwrap();
        let events = drain_events(rx).await;

        assert!(matches!(
            outcome,
            PromptTaskOutcome::Error { steps_used: 0, .. }
        ));
        assert_eq!(events, vec![PromptAgentEvent::TaskFinished(outcome)]);
    }

    #[tokio::test]
    async fn multi_step_happy_path_with_reflection_note_and_finish() {
        let (url, captured, _srv) = spawn_mock_llm(vec![
            // Step 0 worker: click_target
            openai_tool_calls_resp(
                Some("Opening app"),
                json!([tool_call_json("c1", "click_target", json!({"target": "OK"}))]),
            ),
            // Step 1 reflection
            openai_text_resp("<think>hidden</think>Good progress, now save note and finish."),
            // Step 1 worker: save_note + finish_task
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c2", "save_note", json!({"note": "code=42"})),
                    tool_call_json("c3", "finish_task", json!({"summary": "Done!"}))
                ]),
            ),
        ])
        .await;

        let tool_calls = Arc::new(AtomicUsize::new(0));
        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::clone(&tool_calls),
            with_frame: true,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();
        let snapshots = Arc::new(FakeSnapshotPort {
            calls: AtomicUsize::new(0),
        });

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: Some(Arc::clone(&snapshots) as Arc<dyn ScreenSnapshotPort>),
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            platform: PromptAgentPlatform::LinuxWayland,
            enable_reflection: true,
            ..Default::default()
        };

        let (_handle, rx, join) =
            spawn_prompt_task("Press OK and finish".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        let events = drain_events(rx).await;

        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Done!".to_string(),
                steps_used: 2
            }
        );
        assert_eq!(tool_calls.load(Ordering::SeqCst), 1);
        // Step 0 captured from snapshot port; step 1 reused post_action_frame.
        assert_eq!(snapshots.calls.load(Ordering::SeqCst), 1);

        assert!(events.iter().any(|e| matches!(
            e,
            PromptAgentEvent::Reflection { step: 2, text }
                if text == "Good progress, now save note and finish."
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            PromptAgentEvent::NoteSaved { step: 2, note } if note == "code=42"
        )));

        // Verify reflection text was included in step 1 worker request.
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3);
        let refl_body = reqs[1].to_string();
        assert!(refl_body.contains("click_target"));
        let worker_step1_body = reqs[2].to_string();
        assert!(worker_step1_body.contains("Good progress, now save note and finish."));
    }

    #[tokio::test]
    async fn plain_text_final_response_completes_without_tool_calls() {
        let (url, _, _) = spawn_mock_llm(vec![openai_text_resp("Already done.")]).await;
        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let (_handle, _rx, join) =
            spawn_prompt_task("Check status".to_string(), deps, PromptAgentConfig::default());
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Already done.".to_string(),
                steps_used: 1
            }
        );
    }

    #[tokio::test]
    async fn fail_task_meta_tool_returns_failed() {
        let (url, _, _) = spawn_mock_llm(vec![openai_tool_calls_resp(
            None,
            json!([tool_call_json("c1", "fail_task", json!({"reason": "Login required"}))]),
        )])
        .await;
        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let (_handle, _rx, join) =
            spawn_prompt_task("Export report".to_string(), deps, PromptAgentConfig::default());
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Failed {
                reason: "Login required".to_string(),
                steps_used: 1
            }
        );
    }

    #[tokio::test]
    async fn reflection_http_error_falls_back_gracefully() {
        let (worker_url, _, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "click_target", json!({"target": "Go"}))]),
            ),
            // Worker still completes after reflection fails
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "finish_task", json!({"summary": "Recovered"}))]),
            ),
        ])
        .await;
        // Separate reflection server returns HTTP 400 (non-retryable) so test runs fast.
        let (refl_url, _, _) = spawn_mock_llm(vec![MockResponse {
            status_line: "HTTP/1.1 400 Bad Request",
            body: json!({"error": "reflection rejected"}).to_string(),
        }])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: false,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(worker_url),
            reflection_client: Some(make_client(refl_url)),
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: true,
            ..Default::default()
        };
        let (_handle, _rx, join) =
            spawn_prompt_task("Do task".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Recovered".to_string(),
                steps_used: 2
            }
        );
    }

    #[tokio::test]
    async fn tool_policy_deny_skips_execution_and_guardrail_hard_stop_terminates() {
        let (url, captured, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "click_target", json!({"target": "A"}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "click_target", json!({"target": "B"}))]),
            ),
        ])
        .await;

        let tool_calls = Arc::new(AtomicUsize::new(0));
        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::clone(&tool_calls),
            with_frame: false,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: Some(Arc::new(DenyClickPolicy)),
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            guard_config: SessionGuardConfig {
                max_tool_calls_per_turn: 1,
                ..Default::default()
            },
            ..Default::default()
        };

        let (_handle, rx, join) =
            spawn_prompt_task("Click A then B".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        let events = drain_events(rx).await;

        assert_eq!(tool_calls.load(Ordering::SeqCst), 0);
        assert!(matches!(
            outcome,
            PromptTaskOutcome::StoppedByGuardrail {
                reason: GuardBlockReason::BudgetExhausted,
                steps_used: 2,
                ..
            }
        ));
        assert!(events.iter().any(|e| matches!(
            e,
            PromptAgentEvent::GuardrailBlocked { hard_stop: true, .. }
        )));

        // Policy denial envelope was sent back to worker on step 2.
        let reqs = captured.lock().await;
        assert!(reqs[1].to_string().contains("click denied by policy"));
    }

    #[tokio::test]
    async fn max_steps_cap_returns_max_steps_reached() {
        let (url, _, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                Some("Step 1 thought"),
                json!([tool_call_json("c1", "click_target", json!({"target": "1"}))]),
            ),
            openai_tool_calls_resp(
                Some("Step 2 thought"),
                json!([tool_call_json("c2", "click_target", json!({"target": "2"}))]),
            ),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: false,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            max_steps: 2,
            enable_reflection: false,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Loop".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::MaxStepsReached {
                steps_used: 2,
                last_message: Some("Step 2 thought".to_string())
            }
        );
    }

    #[tokio::test]
    async fn cancel_during_slow_tool_returns_cancelled_promptly() {
        let (url, _, _) = spawn_mock_llm(vec![openai_tool_calls_resp(
            None,
            json!([tool_call_json("c1", "click_target", json!({"target": "Slow"}))]),
        )])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: false,
            delay: Duration::from_secs(5),
            fail: false,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            ..Default::default()
        };

        let (handle, mut rx, join) =
            spawn_prompt_task("Wait".to_string(), deps, cfg);
        while let Some(ev) = rx.recv().await {
            if matches!(ev, PromptAgentEvent::ToolStarted { .. }) {
                handle.cancel();
                break;
            }
        }
        assert!(handle.is_cancelled());

        let outcome = tokio::time::timeout(Duration::from_secs(2), join)
            .await
            .expect("task should cancel promptly")
            .unwrap();
        assert_eq!(outcome, PromptTaskOutcome::Cancelled { steps_used: 1 });
    }

    #[tokio::test]
    async fn click_then_wait_clears_post_action_frame_and_forces_fresh_snapshot() {
        struct WaitTool;
        impl Tool for WaitTool {
            fn name(&self) -> &'static str {
                "wait"
            }
            fn declaration(&self) -> ToolDeclaration {
                ToolDeclaration {
                    name: "wait".to_string(),
                    description: "Wait".to_string(),
                    parameters: json!({ "type": "object", "properties": {} }),
                }
            }
            fn execute<'a>(&'a self, _args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
                Box::pin(async { ToolOutcome::ok(json!({ "ok": true })) })
            }
        }

        let (url, _, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c1", "click_target", json!({"target": "Go"})),
                    tool_call_json("c2", "wait", json!({})),
                ]),
            ),
            openai_text_resp("Done"),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: true,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();
        reg.register(WaitTool).unwrap();
        let snapshots = Arc::new(FakeSnapshotPort {
            calls: AtomicUsize::new(0),
        });

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: Some(Arc::clone(&snapshots) as Arc<dyn ScreenSnapshotPort>),
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Click then wait".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Done".to_string(),
                steps_used: 2
            }
        );
        // Step 0 captured fresh, step 1 must ALSO capture fresh because wait had no post_action_frame.
        assert_eq!(snapshots.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn summarize_tool_outcome_never_reports_unchanged_as_ok() {
        let s1 = summarize_tool_outcome(
            false,
            Some(false),
            &json!({ "ok": false, "verified": false, "verification": { "status": "unchanged" } }),
        );
        assert!(!s1.starts_with("ok"));
        assert!(s1.contains("unchanged"));

        let s2 = summarize_tool_outcome(false, None, &json!({ "ok": false }));
        assert!(!s2.starts_with("ok"));
        assert!(s2.contains("unchanged"));

        let s3 = summarize_tool_outcome(
            false,
            None,
            &json!({ "verification": { "status": "unchanged" } }),
        );
        assert!(!s3.starts_with("ok"));
        assert!(s3.contains("unchanged"));

        let s4 = summarize_tool_outcome(true, None, &json!({ "error": "boom" }));
        assert!(s4.starts_with("failed: boom"));
    }

    #[tokio::test]
    async fn finish_task_after_failed_tool_in_same_turn_is_rejected() {
        let (url, captured, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c1", "click_target", json!({"target": "Bad"})),
                    tool_call_json("c2", "finish_task", json!({"summary": "Premature"})),
                ]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Verified"}))]),
            ),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: false,
            delay: Duration::ZERO,
            fail: true,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Do thing".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Verified".to_string(),
                steps_used: 2
            }
        );

        let reqs = captured.lock().await;
        assert!(
            reqs[1]
                .to_string()
                .contains("Cannot finish_task in the same turn as a failed or blocked action")
        );
    }

    #[tokio::test]
    async fn finish_reason_length_returns_error() {
        let (url, _, _) = spawn_mock_llm(vec![MockResponse {
            status_line: "HTTP/1.1 200 OK",
            body: json!({
                "choices": [{
                    "finish_reason": "length",
                    "message": { "role": "assistant", "content": "partial output" }
                }]
            })
            .to_string(),
        }])
        .await;

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let (_handle, _rx, join) =
            spawn_prompt_task("Summarize".to_string(), deps, PromptAgentConfig::default());
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Error {
                message: "Worker LLM response was truncated (max tokens reached).".to_string(),
                steps_used: 1
            }
        );
    }

    #[tokio::test]
    async fn format_retry_appends_to_trailing_user_message() {
        let (url, captured, _) = spawn_mock_llm(vec![
            MockResponse {
                status_line: "HTTP/1.1 200 OK",
                body: "not valid json".to_string(),
            },
            openai_text_resp("Recovered"),
        ])
        .await;

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            max_format_retries: 1,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Test retry".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Recovered".to_string(),
                steps_used: 1
            }
        );

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 2);
        let msgs = reqs[1]["messages"].as_array().unwrap();
        let user_msgs: Vec<&Value> = msgs
            .iter()
            .filter(|m| m["role"] == "user")
            .collect();
        assert_eq!(user_msgs.len(), 1);
        let parts = user_msgs[0]["content"].as_array().unwrap();
        assert!(parts.len() >= 2);
        assert!(parts.last().unwrap()["text"].as_str().unwrap().contains("could not be parsed"));
    }

    #[tokio::test]
    async fn reflection_failure_keeps_strictly_alternating_roles() {
        let (worker_url, _, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "click_target", json!({"target": "1"}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "click_target", json!({"target": "2"}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "All good"}))]),
            ),
        ])
        .await;

        let (refl_url, refl_captured, _) = spawn_mock_llm(vec![
            MockResponse {
                status_line: "HTTP/1.1 400 Bad Request",
                body: json!({"error": "bad"}).to_string(),
            },
            openai_text_resp("Looks good now"),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(ClickTool {
            calls: Arc::new(AtomicUsize::new(0)),
            with_frame: false,
            delay: Duration::ZERO,
            fail: false,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(worker_url),
            reflection_client: Some(make_client(refl_url)),
            tools: Arc::new(reg),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: true,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Alternating test".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "All good".to_string(),
                steps_used: 3
            }
        );

        let refl_reqs = refl_captured.lock().await;
        assert_eq!(refl_reqs.len(), 2);
        // Step 2 reflection request must strictly alternate user -> assistant -> user (no consecutive user messages).
        let msgs = refl_reqs[1]["messages"].as_array().unwrap();
        let non_sys: Vec<&str> = msgs
            .iter()
            .filter_map(|m| m["role"].as_str())
            .filter(|r| *r != "system")
            .collect();
        assert_eq!(non_sys, vec!["user", "assistant", "user"]);
    }
}
