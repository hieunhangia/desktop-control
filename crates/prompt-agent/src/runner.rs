use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use agent_core::{
    PolicyDecision, PreCallDecision, SessionGuard, ToolDeclaration, ToolPolicy, ToolRegistry,
    ToolVisualFrame, inject_guardrail_warning,
};
use chrono::Local;
use http_client::truncate_at_char_boundary;
use llm_client::{
    ChatMessage, ChatRequest, ChatResponse, ImageAttachment, LlmClient, ToolResultMessage,
    UserContentPart,
};
use platform_ports::ScreenSnapshotPort;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::config::{ContextProvider, PromptAgentConfig, PromptAgentEvent, PromptTaskOutcome};
use crate::memory::{
    FAIL_TASK_TOOL_NAME, FINISH_TASK_TOOL_NAME, SAVE_NOTE_TOOL_NAME, WorkingMemory,
    meta_tool_declarations,
};
use crate::prompt::{
    build_reflection_system_prompt, build_step_user_parts, build_worker_system_prompt,
    strip_thinking_tags,
};
use crate::trajectory::TrajectoryHistory;
use crate::visual_marker::{ActionMarker, annotate_image_bytes, extract_action_marker};

const EVENT_CHANNEL_CAPACITY: usize = 64;
const FINAL_EVENT_SEND_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_SUMMARY_CHARS: usize = 240;
const MAX_REFLECTION_THOUGHT_CHARS: usize = 400;
const MAX_REFLECTION_ARGS_CHARS: usize = 300;
const MAX_REJECTED_SUMMARY_CHARS: usize = 200;
const FORMAT_RETRY_PROMPT: &str = "Your previous response could not be parsed or was empty. Reply with a valid tool call (use `finish_task` or `fail_task` to conclude).";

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
    let _ = tokio::time::timeout(
        FINAL_EVENT_SEND_TIMEOUT,
        event_tx.send(PromptAgentEvent::TaskFinished(outcome.clone())),
    )
    .await;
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
    let mut last_action_marker: Option<ActionMarker> = None;
    let mut last_reflection_image_step: Option<usize> = None;
    let mut last_assistant_text: Option<String> = None;
    let mut steps_used = 0usize;

    if !emit_cancellable(
        event_tx,
        cancel_rx,
        PromptAgentEvent::TaskStarted {
            instruction: instruction.clone(),
        },
    )
    .await
    {
        return PromptTaskOutcome::Cancelled { steps_used };
    }

    for step in 0..cfg.max_steps {
        if *cancel_rx.borrow() {
            return PromptTaskOutcome::Cancelled { steps_used };
        }

        if !emit_cancellable(
            event_tx,
            cancel_rx,
            PromptAgentEvent::StepStarted {
                step: step + 1,
                max_steps: cfg.max_steps,
            },
        )
        .await
        {
            return PromptTaskOutcome::Cancelled { steps_used };
        }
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

        let pending_action_marker = last_action_marker.take();

        let reflection_text = if let Some(refl_client) = &reflection_client {
            if step == 0 {
                reflection_history.push(build_user_message(
                    vec![UserContentPart::Text(
                        "Initial screen before any action.".to_string(),
                    )],
                    screenshot.clone(),
                ));
                if screenshot.is_some() {
                    last_reflection_image_step = Some(0);
                }
                reflection_history.push(ChatMessage::Assistant {
                    text: Some("Observed initial screen.".to_string()),
                    tool_calls: Vec::new(),
                });
                None
            } else {
                let mut marker_legend: Option<&'static str> = None;
                let mut prev_unannotated_img: Option<ImageAttachment> = None;
                if cfg.max_trajectory_images >= 2
                    && last_reflection_image_step == Some(step - 1)
                    && let Some(marker) = pending_action_marker
                    && let Some(prev_img) = reflection_history.last_user_image()
                {
                    let orig_img = prev_img.clone();
                    let quality = cfg.screenshot_jpeg_quality;
                    let task = tokio::task::spawn_blocking(move || {
                        annotate_image_bytes(&prev_img.data, marker, quality)
                    });
                    let Some(join_res) = run_cancellable(cancel_rx, task).await else {
                        return PromptTaskOutcome::Cancelled { steps_used };
                    };
                    match join_res {
                        Ok(Ok(annotated_bytes)) => {
                            if reflection_history.replace_last_user_image(ImageAttachment {
                                mime_type: "image/jpeg".to_string(),
                                data: annotated_bytes,
                            }) {
                                prev_unannotated_img = Some(orig_img);
                                marker_legend = Some(marker.reflection_legend());
                            }
                        }
                        Ok(Err(err)) => {
                            debug!(
                                step = steps_used,
                                error = %err,
                                "failed to annotate previous reflection screenshot; keeping unmarked image"
                            );
                        }
                        Err(err) => {
                            debug!(
                                step = steps_used,
                                error = %err,
                                "reflection screenshot annotation task panicked; keeping unmarked image"
                            );
                        }
                    }
                }

                let mut refl_sections = Vec::new();
                if let Some(s) = last_step_summary.as_deref().filter(|s| !s.trim().is_empty()) {
                    refl_sections.push(format!("Previous step result:\n{s}"));
                }
                if let Some(legend) = marker_legend {
                    refl_sections.push(legend.to_string());
                }
                refl_sections.push("Reflect on progress using the latest screenshot.".to_string());
                let refl_user_text = refl_sections.join("\n\n");
                reflection_history.push(build_user_message(
                    vec![UserContentPart::Text(refl_user_text)],
                    screenshot.clone(),
                ));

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
                            last_reflection_image_step = screenshot.as_ref().map(|_| step);
                            reflection_history.push(ChatMessage::Assistant {
                                text: Some(text.clone()),
                                tool_calls: Vec::new(),
                            });
                            if !emit_cancellable(
                                event_tx,
                                cancel_rx,
                                PromptAgentEvent::Reflection {
                                    step: steps_used,
                                    text: text.clone(),
                                },
                            )
                            .await
                            {
                                return PromptTaskOutcome::Cancelled { steps_used };
                            }
                            Some(text)
                        } else {
                            let _ = reflection_history.pop();
                            if let Some(orig) = prev_unannotated_img {
                                let _ = reflection_history.replace_last_user_image(orig);
                            }
                            None
                        }
                    }
                    Some(Err(err)) => {
                        let _ = reflection_history.pop();
                        if let Some(orig) = prev_unannotated_img {
                            let _ = reflection_history.replace_last_user_image(orig);
                        }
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
        let worker_user_parts = build_step_user_parts(
            step,
            &instruction,
            reflection_text.as_deref(),
            notes_block.as_deref(),
            context_block.as_deref(),
        );
        worker_history.push(build_user_message(worker_user_parts, screenshot));

        let resp = match call_worker_with_retries(
            &deps.worker_client,
            &worker_system_prompt,
            worker_history.messages(),
            &deps.tools,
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
            if !emit_cancellable(
                event_tx,
                cancel_rx,
                PromptAgentEvent::AssistantMessage {
                    step: steps_used,
                    text,
                },
            )
            .await
            {
                return PromptTaskOutcome::Cancelled { steps_used };
            }
        }

        let mut step_summaries = Vec::with_capacity(resp.tool_calls.len() + 1);
        if let Some(thought) = resp
            .text
            .as_deref()
            .map(strip_thinking_tags)
            .filter(|s| !s.is_empty())
        {
            step_summaries.push(format!(
                "Worker reasoning: {}",
                truncate_at_char_boundary(&thought, MAX_REFLECTION_THOUGHT_CHARS)
            ));
        }
        let mut any_call_failed_or_blocked = false;
        let mut step_action_marker: Option<ActionMarker> = None;

        let mut ordered_calls: Vec<(usize, _)> =
            resp.tool_calls.into_iter().enumerate().collect();
        ordered_calls.sort_by_key(|(_, call)| {
            if !deps.tools.contains(call.name.as_str())
                && matches!(
                    call.name.as_str(),
                    FINISH_TASK_TOOL_NAME | FAIL_TASK_TOOL_NAME
                )
            {
                1u8
            } else {
                0u8
            }
        });

        let mut indexed_tool_results: Vec<(usize, ToolResultMessage)> =
            Vec::with_capacity(ordered_calls.len());

        for (orig_idx, call) in ordered_calls {
            if *cancel_rx.borrow() {
                return PromptTaskOutcome::Cancelled { steps_used };
            }

            let compact_args = format_compact_args(&call.args);

            if !deps.tools.contains(call.name.as_str()) {
                match call.name.as_str() {
                    FINISH_TASK_TOOL_NAME => {
                        if any_call_failed_or_blocked {
                            let err_msg = "Cannot finish_task in the same turn as a failed or blocked action; inspect the latest state first.";
                            step_summaries.push(format!(
                                "- {FINISH_TASK_TOOL_NAME}({compact_args}): error ({err_msg})"
                            ));
                            indexed_tool_results.push((
                                orig_idx,
                                ToolResultMessage {
                                    call_id: call.id,
                                    name: call.name,
                                    response: json!({ "error": err_msg }),
                                },
                            ));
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
                                if !emit_cancellable(
                                    event_tx,
                                    cancel_rx,
                                    PromptAgentEvent::NoteSaved {
                                        step: steps_used,
                                        note: saved,
                                    },
                                )
                                .await
                                {
                                    return PromptTaskOutcome::Cancelled { steps_used };
                                }
                                step_summaries.push(format!(
                                    "- {SAVE_NOTE_TOOL_NAME}({compact_args}): saved ({count})"
                                ));
                                indexed_tool_results.push((
                                    orig_idx,
                                    ToolResultMessage {
                                        call_id: call.id,
                                        name: call.name,
                                        response: json!({ "ok": true, "notes_count": count }),
                                    },
                                ));
                            }
                            Err(msg) => {
                                any_call_failed_or_blocked = true;
                                step_summaries.push(format!(
                                    "- {SAVE_NOTE_TOOL_NAME}({compact_args}): error ({msg})"
                                ));
                                indexed_tool_results.push((
                                    orig_idx,
                                    ToolResultMessage {
                                        call_id: call.id,
                                        name: call.name,
                                        response: json!({ "error": msg }),
                                    },
                                ));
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
                        step_action_marker = None;
                        any_call_failed_or_blocked = true;
                        if !emit_cancellable(
                            event_tx,
                            cancel_rx,
                            PromptAgentEvent::GuardrailBlocked {
                                step: steps_used,
                                tool: call.name.clone(),
                                reason: block.reason,
                                hard_stop: block.hard_stop,
                                message: block.message.clone(),
                            },
                        )
                        .await
                        {
                            return PromptTaskOutcome::Cancelled { steps_used };
                        }
                        if block.hard_stop {
                            return PromptTaskOutcome::StoppedByGuardrail {
                                reason: block.reason,
                                message: block.message,
                                steps_used,
                            };
                        }
                        step_summaries.push(format!(
                            "- {}({compact_args}): blocked ({})",
                            call.name,
                            truncate_at_char_boundary(&block.message, MAX_SUMMARY_CHARS)
                        ));
                        indexed_tool_results.push((
                            orig_idx,
                            ToolResultMessage {
                                call_id: call.id,
                                name: call.name,
                                response: block.to_response_value(),
                            },
                        ));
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
                step_action_marker = None;
                any_call_failed_or_blocked = true;
                if let Some(sig) = signature {
                    let _ = guard.after_call(sig, true, None);
                }
                let summary = format!("denied ({})", denial.code);
                if !emit_cancellable(
                    event_tx,
                    cancel_rx,
                    PromptAgentEvent::ToolFinished {
                        step: steps_used,
                        tool: call.name.clone(),
                        failed: true,
                        verified: None,
                        summary: summary.clone(),
                    },
                )
                .await
                {
                    return PromptTaskOutcome::Cancelled { steps_used };
                }
                step_summaries.push(format!("- {}({compact_args}): {summary}", call.name));
                indexed_tool_results.push((
                    orig_idx,
                    ToolResultMessage {
                        call_id: call.id,
                        name: call.name,
                        response: denial.to_response_value(),
                    },
                ));
                continue;
            }

            if !emit_cancellable(
                event_tx,
                cancel_rx,
                PromptAgentEvent::ToolStarted {
                    step: steps_used,
                    tool: call.name.clone(),
                    status_text: deps.tools.busy_status_text(&call.name).to_string(),
                },
            )
            .await
            {
                return PromptTaskOutcome::Cancelled { steps_used };
            }

            let Some(outcome) = run_cancellable(
                cancel_rx,
                deps.tools
                    .execute_with_timeout(&call.name, &call.args, cfg.tool_execution_timeout),
            )
            .await
            else {
                return PromptTaskOutcome::Cancelled { steps_used };
            };

            let verified = outcome.response.get("verified").and_then(Value::as_bool);
            let mut response = outcome.response;
            let deferred_to_ui_tree =
                response.get("deferred_to_ui_tree") == Some(&Value::Bool(true));
            let ok_false_not_deferred =
                response.get("ok") == Some(&Value::Bool(false)) && !deferred_to_ui_tree;
            if outcome.failed || ok_false_not_deferred || verified == Some(false) {
                any_call_failed_or_blocked = true;
            }
            if let Some(sig) = signature
                && let Some(warning) = guard.after_call(sig, outcome.failed, outcome.observation)
            {
                inject_guardrail_warning(&mut response, warning);
            }
            last_post_action_frame = outcome.post_action_frame;
            step_action_marker = if outcome.failed {
                None
            } else {
                extract_action_marker(&response)
            };

            let summary = summarize_tool_outcome(outcome.failed, verified, &response);
            if !emit_cancellable(
                event_tx,
                cancel_rx,
                PromptAgentEvent::ToolFinished {
                    step: steps_used,
                    tool: call.name.clone(),
                    failed: outcome.failed,
                    verified,
                    summary: summary.clone(),
                },
            )
            .await
            {
                return PromptTaskOutcome::Cancelled { steps_used };
            }
            step_summaries.push(format!("- {}({compact_args}): {summary}", call.name));
            indexed_tool_results.push((
                orig_idx,
                ToolResultMessage {
                    call_id: call.id,
                    name: call.name,
                    response,
                },
            ));
        }

        indexed_tool_results.sort_by_key(|(idx, _)| *idx);
        let tool_results: Vec<ToolResultMessage> = indexed_tool_results
            .into_iter()
            .map(|(_, res)| res)
            .collect();
        worker_history.push(ChatMessage::ToolResults {
            results: tool_results,
        });
        last_step_summary = Some(step_summaries.join("\n"));
        last_action_marker = step_action_marker;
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

fn build_user_message(
    mut parts: Vec<UserContentPart>,
    screenshot: Option<ImageAttachment>,
) -> ChatMessage {
    if let Some(img) = screenshot {
        parts.push(UserContentPart::Image(img));
    }
    ChatMessage::User { parts }
}

fn format_compact_args(args: &Value) -> String {
    truncate_at_char_boundary(&args.to_string(), MAX_REFLECTION_ARGS_CHARS)
}

fn is_truncated_finish_reason(reason: Option<&str>) -> bool {
    reason.is_some_and(|r| {
        r.eq_ignore_ascii_case("length") || r.eq_ignore_ascii_case("max_tokens")
    })
}

fn validate_worker_response(resp: &ChatResponse, tools: &ToolRegistry) -> Result<(), String> {
    if resp.tool_calls.is_empty() {
        return Err(format!(
            "Worker must call a tool each turn and never finish with plain text alone. Call one action tool to progress, or call `{FINISH_TASK_TOOL_NAME}` / `{FAIL_TASK_TOOL_NAME}` to conclude."
        ));
    }

    let mut non_meta_actions = 0usize;
    let mut terminal_calls = 0usize;
    let mut unknown_tools = Vec::new();

    for call in &resp.tool_calls {
        if tools.contains(call.name.as_str()) {
            non_meta_actions += 1;
        } else {
            match call.name.as_str() {
                SAVE_NOTE_TOOL_NAME => {}
                FINISH_TASK_TOOL_NAME | FAIL_TASK_TOOL_NAME => terminal_calls += 1,
                _ => unknown_tools.push(call.name.as_str()),
            }
        }
    }

    if !unknown_tools.is_empty() {
        return Err(format!(
            "Unknown tool(s): {}. Call only declared tools or `{SAVE_NOTE_TOOL_NAME}` / `{FINISH_TASK_TOOL_NAME}` / `{FAIL_TASK_TOOL_NAME}`.",
            unknown_tools.join(", ")
        ));
    }

    if terminal_calls > 1 {
        return Err(format!(
            "Call at most one terminal tool (`{FINISH_TASK_TOOL_NAME}` or `{FAIL_TASK_TOOL_NAME}`) per turn."
        ));
    }

    if terminal_calls == 1 && non_meta_actions > 0 {
        return Err(format!(
            "Do not combine `{FINISH_TASK_TOOL_NAME}` or `{FAIL_TASK_TOOL_NAME}` with an action tool in the same turn. Run the action first, verify the updated screen, then conclude."
        ));
    }

    if non_meta_actions > 1 {
        return Err(format!(
            "Call at most one device/UI action tool per turn (optionally paired with `{SAVE_NOTE_TOOL_NAME}`)."
        ));
    }

    Ok(())
}

fn summarize_rejected_response(resp: &ChatResponse) -> String {
    if resp.tool_calls.is_empty() {
        let raw = resp
            .text
            .as_deref()
            .map(strip_thinking_tags)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(empty)".to_string());
        return truncate_at_char_boundary(&raw, MAX_REJECTED_SUMMARY_CHARS);
    }

    let names: Vec<&str> = resp.tool_calls.iter().map(|c| c.name.as_str()).collect();
    let base = format!("Attempted tool calls: {}", names.join(", "));
    truncate_at_char_boundary(&base, MAX_REJECTED_SUMMARY_CHARS)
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
    registered_tools: &ToolRegistry,
    tools: &[ToolDeclaration],
    temperature: Option<f32>,
    max_tokens: Option<u32>,
    max_format_retries: usize,
    cancel_rx: &watch::Receiver<bool>,
) -> WorkerCallResult {
    let mut attempt = 0usize;
    let mut retry_turns: Vec<ChatMessage> = Vec::new();
    let mut pending_format_retry = false;

    loop {
        let mut messages = history_messages.to_vec();
        messages.extend(retry_turns.iter().cloned());
        if pending_format_retry {
            if let Some(ChatMessage::User { parts }) = messages.last_mut() {
                parts.push(UserContentPart::Text(FORMAT_RETRY_PROMPT.to_string()));
            } else {
                messages.push(ChatMessage::User {
                    parts: vec![UserContentPart::Text(FORMAT_RETRY_PROMPT.to_string())],
                });
            }
            pending_format_retry = false;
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
            Ok(resp) => {
                if resp.tool_calls.is_empty()
                    && is_truncated_finish_reason(resp.finish_reason.as_deref())
                {
                    return WorkerCallResult::Err(
                        "Worker LLM response was truncated (max tokens reached).".to_string(),
                    );
                }
                match validate_worker_response(&resp, registered_tools) {
                    Ok(()) => return WorkerCallResult::Ok(resp),
                    Err(validation_err) => {
                        if attempt < max_format_retries {
                            warn!(
                                attempt = attempt + 1,
                                max_format_retries,
                                error = %validation_err,
                                "retrying worker LLM call after invalid tool turn"
                            );
                            retry_turns.push(ChatMessage::Assistant {
                                text: Some(summarize_rejected_response(&resp)),
                                tool_calls: Vec::new(),
                            });
                            retry_turns.push(ChatMessage::User {
                                parts: vec![UserContentPart::Text(validation_err)],
                            });
                            attempt += 1;
                            continue;
                        }
                        return WorkerCallResult::Err(validation_err);
                    }
                }
            }
            Err(err) => {
                if attempt < max_format_retries && llm_client::is_response_format_error(&err) {
                    warn!(
                        attempt = attempt + 1,
                        max_format_retries,
                        error = %err,
                        "retrying worker LLM call after format/empty response error"
                    );
                    pending_format_retry = true;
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
        return format!("failed: {}", truncate_at_char_boundary(&msg, MAX_SUMMARY_CHARS));
    }
    if response.get("deferred_to_ui_tree") == Some(&Value::Bool(true)) {
        return "deferred_to_ui_tree (inspect returned ui_tree and call device_control click_node or click_screen with force_vlm=true)".to_string();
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
        None => truncate_at_char_boundary(&response.to_string(), MAX_SUMMARY_CHARS),
    }
}

async fn emit_cancellable(
    event_tx: &mpsc::Sender<PromptAgentEvent>,
    cancel_rx: &watch::Receiver<bool>,
    event: PromptAgentEvent,
) -> bool {
    run_cancellable(cancel_rx, event_tx.send(event))
        .await
        .is_some()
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

        // Verify rich Worker reasoning + tool args + reflection text were passed through.
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3);
        let refl_body = reqs[1].to_string();
        assert!(refl_body.contains("Worker reasoning: Opening app"));
        assert!(refl_body.contains("click_target"));
        assert!(refl_body.contains("OK"));
        let worker_step1_body = reqs[2].to_string();
        assert!(worker_step1_body.contains("Good progress, now save note and finish."));
    }

    #[tokio::test]
    async fn plain_text_response_is_rejected_and_retried_until_finish_task() {
        let (url, captured, _) = spawn_mock_llm(vec![
            openai_text_resp("Already done."),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "finish_task", json!({"summary": "Confirmed"}))]),
            ),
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
            max_format_retries: 2,
            ..Default::default()
        };
        let (_handle, _rx, join) =
            spawn_prompt_task("Check status".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Confirmed".to_string(),
                steps_used: 1
            }
        );

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 2);
        let non_sys: Vec<&str> = reqs[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["role"].as_str())
            .filter(|r| *r != "system")
            .collect();
        assert_eq!(non_sys, vec!["user", "assistant", "user"]);
        assert!(reqs[1].to_string().contains("never finish with plain text alone"));
    }

    #[tokio::test]
    async fn plain_text_exhausting_retries_returns_error() {
        let (url, captured, _) = spawn_mock_llm(vec![
            openai_text_resp("Done 1"),
            openai_text_resp("Done 2"),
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
            spawn_prompt_task("Check status".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert!(matches!(
            outcome,
            PromptTaskOutcome::Error { steps_used: 1, ref message }
                if message.contains("never finish with plain text alone")
        ));
        assert_eq!(captured.lock().await.len(), 2);
    }

    #[tokio::test]
    async fn multi_action_and_terminal_combo_turns_are_rejected_and_retried() {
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

        let (url, captured, _) = spawn_mock_llm(vec![
            // Rejected: 2 non-meta actions
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c1", "click_target", json!({"target": "Go"})),
                    tool_call_json("c2", "wait", json!({})),
                ]),
            ),
            // Rejected: action + terminal
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c3", "click_target", json!({"target": "Go"})),
                    tool_call_json("c4", "finish_task", json!({"summary": "No"})),
                ]),
            ),
            // Rejected: terminal + action
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c5", "finish_task", json!({"summary": "No"})),
                    tool_call_json("c6", "click_target", json!({"target": "Go"})),
                ]),
            ),
            // Accepted: single terminal
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c7", "finish_task", json!({"summary": "Clean"}))]),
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
        reg.register(WaitTool).unwrap();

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
            max_format_retries: 3,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Strict turn test".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Clean".to_string(),
                steps_used: 1
            }
        );
        assert_eq!(tool_calls.load(Ordering::SeqCst), 0);
        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 4);
        assert!(reqs[1].to_string().contains("at most one device/UI action tool"));
        assert!(reqs[2].to_string().contains("Do not combine"));
        assert!(reqs[3].to_string().contains("Do not combine"));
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
                json!([tool_call_json("c1", "click_target", json!({"target": "Go"}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "wait", json!({}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Done"}))]),
            ),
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
                steps_used: 3
            }
        );
        // Step 0 captured fresh, step 1 reused click_target's post_action_frame,
        // step 2 captured fresh because wait had no post_action_frame.
        assert_eq!(snapshots.calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn summarize_tool_outcome_never_reports_unchanged_as_ok_and_handles_deferred_to_ui_tree() {
        let deferred = summarize_tool_outcome(
            false,
            None,
            &json!({ "ok": false, "action_dispatched": false, "deferred_to_ui_tree": true }),
        );
        assert!(deferred.starts_with("deferred_to_ui_tree"));
        assert!(!deferred.contains("unchanged"));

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
    async fn finish_task_after_failed_save_note_in_same_turn_is_rejected() {
        let (url, captured, _) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c1", "save_note", json!({"note": "   "})),
                    tool_call_json("c2", "finish_task", json!({"summary": "Premature"})),
                ]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Verified"}))]),
            ),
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
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "finish_task", json!({"summary": "Recovered"}))]),
            ),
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

    #[tokio::test]
    async fn emit_cancellable_unblocks_and_cancels_when_channel_full() {
        let (event_tx, _event_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        for _ in 0..EVENT_CHANNEL_CAPACITY {
            event_tx
                .try_send(PromptAgentEvent::StepStarted {
                    step: 0,
                    max_steps: 1,
                })
                .unwrap();
        }
        let (cancel_tx, cancel_rx) = watch::channel(false);

        let tx_clone = event_tx.clone();
        let rx_clone = cancel_rx.clone();
        let send_task = tokio::spawn(async move {
            emit_cancellable(
                &tx_clone,
                &rx_clone,
                PromptAgentEvent::TaskStarted {
                    instruction: "blocked".to_string(),
                },
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel_tx.send_replace(true);
        let sent = tokio::time::timeout(Duration::from_secs(1), send_task)
            .await
            .expect("emit_cancellable must cancel promptly")
            .unwrap();
        assert!(!sent);

        // Full run_prompt_task also returns Cancelled promptly when event channel is full.
        let (url, _, _) = spawn_mock_llm(vec![]).await;
        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let task = tokio::spawn(run_prompt_task(
            "blocked task".to_string(),
            deps,
            PromptAgentConfig::default(),
            event_tx,
            cancel_rx,
        ));
        let outcome = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("run_prompt_task must cancel promptly")
            .unwrap();
        assert_eq!(outcome, PromptTaskOutcome::Cancelled { steps_used: 0 });
    }

    fn make_solid_jpeg_bytes(width: u32, height: u32, rgb: [u8; 3]) -> Bytes {
        use image::codecs::jpeg::JpegEncoder;
        use image::{Rgb, RgbImage};

        let img = RgbImage::from_pixel(width, height, Rgb(rgb));
        let mut buf = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode_image(&img).expect("encode test jpeg");
        Bytes::from(buf)
    }

    fn extract_image_urls(req: &Value) -> Vec<String> {
        let mut urls = Vec::new();
        if let Some(messages) = req.get("messages").and_then(Value::as_array) {
            for msg in messages {
                if let Some(content) = msg.get("content").and_then(Value::as_array) {
                    for part in content {
                        if let Some(url) = part.pointer("/image_url/url").and_then(Value::as_str) {
                            urls.push(url.to_string());
                        }
                    }
                }
            }
        }
        urls
    }

    struct RealJpegSnapshotPort {
        data: Bytes,
    }

    impl ScreenSnapshotPort for RealJpegSnapshotPort {
        fn capture_snapshot(
            &self,
            _max_dimension: u32,
            _jpeg_quality: u8,
        ) -> anyhow::Result<ScreenSnapshot> {
            Ok(ScreenSnapshot {
                mime_type: "image/jpeg",
                data: self.data.clone(),
                width: 200,
                height: 200,
                source_width: 200,
                source_height: 200,
            })
        }
    }

    struct CoordClickTool {
        post_frame: Bytes,
    }

    impl Tool for CoordClickTool {
        fn name(&self) -> &'static str {
            "click_screen"
        }

        fn declaration(&self) -> ToolDeclaration {
            ToolDeclaration {
                name: "click_screen".to_string(),
                description: "Click by visual target".to_string(),
                parameters: json!({
                    "type": "object",
                    "properties": { "target": { "type": "string" } },
                    "required": ["target"]
                }),
            }
        }

        fn execute<'a>(&'a self, _args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
            let post_frame = self.post_frame.clone();
            Box::pin(async move {
                ToolOutcome::ok(json!({
                    "ok": true,
                    "verified": true,
                    "x": 0.5,
                    "y": 0.5,
                    "verification": { "status": "changed" }
                }))
                .with_post_action_frame("image/jpeg", post_frame)
            })
        }
    }

    #[tokio::test]
    async fn reflection_annotates_previous_jpeg_without_modifying_worker_history() {
        let initial_jpeg = make_solid_jpeg_bytes(200, 200, [100, 100, 100]);
        let post_jpeg = make_solid_jpeg_bytes(200, 200, [40, 80, 120]);
        let legend = ActionMarker::Point { x: 0.5, y: 0.5 }.reflection_legend();

        // Case A: max_trajectory_images >= 2 -> Reflection gets annotated Step 0 image + legend;
        // Worker keeps original unmarked Step 0 image.
        let (url, captured, _srv) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                Some("Clicking center"),
                json!([tool_call_json("c1", "click_screen", json!({"target": "Button"}))]),
            ),
            openai_text_resp("The red marker hit the button."),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "finish_task", json!({"summary": "Done"}))]),
            ),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(CoordClickTool {
            post_frame: post_jpeg.clone(),
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: Some(Arc::new(RealJpegSnapshotPort {
                data: initial_jpeg.clone(),
            })),
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: true,
            max_trajectory_images: 2,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Click center button".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Done".to_string(),
                steps_used: 2
            }
        );

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3);
        let step0_worker_imgs = extract_image_urls(&reqs[0]);
        let step1_refl_imgs = extract_image_urls(&reqs[1]);
        let step1_worker_imgs = extract_image_urls(&reqs[2]);

        assert_eq!(step0_worker_imgs.len(), 1);
        assert_eq!(step1_refl_imgs.len(), 2);
        assert_eq!(step1_worker_imgs.len(), 2);

        // Reflection Step 0 image is annotated (differs from original) and legend is present.
        assert!(reqs[1].to_string().contains(legend));
        assert!(step1_refl_imgs[0].starts_with("data:image/jpeg;base64,"));
        assert_ne!(step1_refl_imgs[0], step0_worker_imgs[0]);
        // Step 1 image is identical/clean in both reflection and worker requests.
        assert_eq!(step1_refl_imgs[1], step1_worker_imgs[1]);
        // Worker Step 0 image MUST remain 100% identical to the original unmarked snapshot.
        assert_eq!(step1_worker_imgs[0], step0_worker_imgs[0]);
    }

    #[tokio::test]
    async fn reflection_skips_marker_annotation_when_max_trajectory_images_is_one() {
        let initial_jpeg = make_solid_jpeg_bytes(200, 200, [100, 100, 100]);
        let post_jpeg = make_solid_jpeg_bytes(200, 200, [40, 80, 120]);
        let legend = ActionMarker::Point { x: 0.5, y: 0.5 }.reflection_legend();

        let (url, captured, _srv) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c1", "click_screen", json!({"target": "Button"}))]),
            ),
            openai_text_resp("Continuing."),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c2", "finish_task", json!({"summary": "Done"}))]),
            ),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(CoordClickTool {
            post_frame: post_jpeg,
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(url),
            reflection_client: None,
            tools: Arc::new(reg),
            snapshot_port: Some(Arc::new(RealJpegSnapshotPort {
                data: initial_jpeg,
            })),
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: true,
            max_trajectory_images: 1,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Click center button".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Done".to_string(),
                steps_used: 2
            }
        );

        let reqs = captured.lock().await;
        assert_eq!(reqs.len(), 3);
        assert!(!reqs[1].to_string().contains(legend));
        let refl_imgs = extract_image_urls(&reqs[1]);
        let worker_imgs = extract_image_urls(&reqs[2]);
        assert_eq!(refl_imgs.len(), 1);
        assert_eq!(worker_imgs.len(), 1);
        assert_eq!(refl_imgs[0], worker_imgs[0]);
    }

    #[tokio::test]
    async fn reflection_failure_restores_unmarked_image_and_skips_marker_on_next_step() {
        let step0_jpeg = make_solid_jpeg_bytes(200, 200, [100, 100, 100]);
        let step1_jpeg = make_solid_jpeg_bytes(200, 200, [40, 80, 120]);
        let step2_jpeg = make_solid_jpeg_bytes(200, 200, [10, 150, 60]);
        let legend = ActionMarker::Point { x: 0.5, y: 0.5 }.reflection_legend();

        let (worker_url, worker_captured, _wsrv) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                Some("Step 0 click"),
                json!([tool_call_json("c1", "click_screen", json!({"target": "First"}))]),
            ),
            openai_tool_calls_resp(
                Some("Step 1 click"),
                json!([tool_call_json("c2", "click_screen", json!({"target": "Second"}))]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Done"}))]),
            ),
        ])
        .await;

        struct SequentialClickTool {
            frames: Mutex<VecDeque<Bytes>>,
        }
        impl Tool for SequentialClickTool {
            fn name(&self) -> &'static str {
                "click_screen"
            }
            fn declaration(&self) -> ToolDeclaration {
                ToolDeclaration {
                    name: "click_screen".to_string(),
                    description: "Click by visual target".to_string(),
                    parameters: json!({
                        "type": "object",
                        "properties": { "target": { "type": "string" } },
                        "required": ["target"]
                    }),
                }
            }
            fn execute<'a>(&'a self, _args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
                Box::pin(async move {
                    let post_frame = self
                        .frames
                        .lock()
                        .await
                        .pop_front()
                        .expect("expected post action frame");
                    ToolOutcome::ok(json!({
                        "ok": true,
                        "verified": true,
                        "x": 0.5,
                        "y": 0.5,
                        "verification": { "status": "changed" }
                    }))
                    .with_post_action_frame("image/jpeg", post_frame)
                })
            }
        }

        // Step 1 reflection fails (HTTP 400); Step 2 reflection succeeds.
        let (refl_url, refl_captured, _rsrv) = spawn_mock_llm(vec![
            MockResponse {
                status_line: "HTTP/1.1 400 Bad Request",
                body: json!({"error": "reflection down"}).to_string(),
            },
            openai_text_resp("Step 2 reflection succeeded."),
        ])
        .await;

        let mut reg = ToolRegistry::new();
        reg.register(SequentialClickTool {
            frames: Mutex::new(VecDeque::from([step1_jpeg, step2_jpeg])),
        })
        .unwrap();

        let deps = PromptAgentDeps {
            worker_client: make_client(worker_url),
            reflection_client: Some(make_client(refl_url)),
            tools: Arc::new(reg),
            snapshot_port: Some(Arc::new(RealJpegSnapshotPort {
                data: step0_jpeg,
            })),
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: true,
            max_trajectory_images: 3,
            ..Default::default()
        };

        let (_handle, _rx, join) =
            spawn_prompt_task("Two clicks".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Done".to_string(),
                steps_used: 3
            }
        );

        let worker_reqs = worker_captured.lock().await;
        let refl_reqs = refl_captured.lock().await;
        assert_eq!(worker_reqs.len(), 3);
        assert_eq!(refl_reqs.len(), 2);

        let original_step0_url = extract_image_urls(&worker_reqs[0])[0].clone();
        // Step 2 reflection must NOT have legend (Step 1 image was absent after failure).
        assert!(!refl_reqs[1].to_string().contains(legend));
        // Step 0 image in Step 2 reflection must be restored to original unmarked bytes.
        let step2_refl_imgs = extract_image_urls(&refl_reqs[1]);
        assert_eq!(step2_refl_imgs.len(), 2);
        assert_eq!(step2_refl_imgs[0], original_step0_url);
    }

    #[tokio::test]
    async fn finish_task_before_save_note_executes_note_first_and_failed_note_blocks_finish() {
        // Case A: [finish_task, save_note(valid)] -> NoteSaved emitted before Completed.
        let (url_ok, _, _srv_ok) = spawn_mock_llm(vec![openai_tool_calls_resp(
            None,
            json!([
                tool_call_json("c1", "finish_task", json!({"summary": "Done with note"})),
                tool_call_json("c2", "save_note", json!({"note": "important=99"})),
            ]),
        )])
        .await;

        let deps_ok = PromptAgentDeps {
            worker_client: make_client(url_ok),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let cfg = PromptAgentConfig {
            enable_reflection: false,
            ..Default::default()
        };
        let (_h, rx, join) =
            spawn_prompt_task("Save and finish".to_string(), deps_ok, cfg.clone());
        let outcome_ok = join.await.unwrap();
        let events = drain_events(rx).await;
        assert_eq!(
            outcome_ok,
            PromptTaskOutcome::Completed {
                summary: "Done with note".to_string(),
                steps_used: 1
            }
        );
        let note_pos = events
            .iter()
            .position(|e| matches!(e, PromptAgentEvent::NoteSaved { note, .. } if note == "important=99"))
            .expect("NoteSaved must be emitted even when save_note follows finish_task");
        let done_pos = events
            .iter()
            .position(|e| matches!(e, PromptAgentEvent::TaskFinished(_)))
            .expect("TaskFinished must be emitted");
        assert!(note_pos < done_pos);

        // Case B: [finish_task, save_note(empty)] -> failed save_note blocks finish_task.
        let (url_fail, captured_fail, _srv_fail) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([
                    tool_call_json("c1", "finish_task", json!({"summary": "Premature"})),
                    tool_call_json("c2", "save_note", json!({"note": "   "})),
                ]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Verified"}))]),
            ),
        ])
        .await;

        let deps_fail = PromptAgentDeps {
            worker_client: make_client(url_fail),
            reflection_client: None,
            tools: Arc::new(ToolRegistry::new()),
            snapshot_port: None,
            tool_policy: None,
            context_provider: None,
        };
        let (_h2, _rx2, join2) =
            spawn_prompt_task("Save empty and finish".to_string(), deps_fail, cfg);
        let outcome_fail = join2.await.unwrap();
        assert_eq!(
            outcome_fail,
            PromptTaskOutcome::Completed {
                summary: "Verified".to_string(),
                steps_used: 2
            }
        );
        let reqs = captured_fail.lock().await;
        assert!(
            reqs[1]
                .to_string()
                .contains("Cannot finish_task in the same turn as a failed or blocked action")
        );
    }

    #[tokio::test]
    async fn reordered_tool_calls_without_ids_preserve_positional_tool_result_order() {
        let (url, captured, _srv) = spawn_mock_llm(vec![
            openai_tool_calls_resp(
                None,
                json!([
                    {
                        "type": "function",
                        "function": {
                            "name": "finish_task",
                            "arguments": json!({"summary": "Premature"}).to_string()
                        }
                    },
                    {
                        "type": "function",
                        "function": {
                            "name": "save_note",
                            "arguments": json!({"note": "   "}).to_string()
                        }
                    },
                ]),
            ),
            openai_tool_calls_resp(
                None,
                json!([tool_call_json("c3", "finish_task", json!({"summary": "Verified"}))]),
            ),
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
            ..Default::default()
        };

        let (_h, _rx, join) =
            spawn_prompt_task("Save empty without ids and finish".to_string(), deps, cfg);
        let outcome = join.await.unwrap();
        assert_eq!(
            outcome,
            PromptTaskOutcome::Completed {
                summary: "Verified".to_string(),
                steps_used: 2
            }
        );

        let reqs = captured.lock().await;
        let msgs = reqs[1]["messages"].as_array().unwrap();
        let assistant_calls = msgs
            .iter()
            .find(|m| m["role"] == "assistant")
            .unwrap()["tool_calls"]
            .as_array()
            .unwrap();
        let tool_results: Vec<&Value> = msgs.iter().filter(|m| m["role"] == "tool").collect();

        assert_eq!(assistant_calls.len(), 2);
        assert_eq!(tool_results.len(), 2);
        assert_eq!(assistant_calls[0]["function"]["name"], "finish_task");
        assert_eq!(assistant_calls[1]["function"]["name"], "save_note");
        assert_eq!(assistant_calls[0]["id"], "call_0_0");
        assert_eq!(assistant_calls[1]["id"], "call_0_1");
        assert_eq!(tool_results[0]["tool_call_id"], assistant_calls[0]["id"]);
        assert_eq!(tool_results[1]["tool_call_id"], assistant_calls[1]["id"]);
        assert!(
            tool_results[0]["content"]
                .as_str()
                .unwrap()
                .contains("Cannot finish_task in the same turn as a failed or blocked action")
        );
        assert!(
            tool_results[1]["content"]
                .as_str()
                .unwrap()
                .contains("error")
        );
        assert!(
            !tool_results[1]["content"]
                .as_str()
                .unwrap()
                .contains("Cannot finish_task")
        );
    }
}
