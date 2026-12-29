use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::grounding::{
    MAX_GROUNDING_CONTEXT_CHARS, MAX_GROUNDING_TARGET_CHARS, ScreenGrounder, parse_optional_text,
};
use crate::verification::{
    DEFAULT_INPUT_SETTLE_DELAY, PostActionFrameSpec, apply_verification,
    capture_snapshot_best_effort, verify_post_action_with_spec,
};
use agent_core::tool::{BoxFuture, Tool, ToolDeclaration, ToolObservation, ToolOutcome};
use platform_ports::{
    DEFAULT_VLM_JPEG_QUALITY, DEFAULT_VLM_MAX_DIMENSION, KeyCode, KeyCombo, KeyboardPort,
    MouseButton, NormalizedPoint, PasteShortcut, PointerPort, ScreenSnapshotPort, TextTyper,
    TypeTextResult, validate_printable_text,
};
use vlm_client::GroundingPoint;

pub const TYPE_TEXT_TOOL_NAME: &str = "type_text";
pub const TYPE_TEXT_BUSY_STATUS_TEXT: &str = "Đang gõ chữ...";
pub const TYPE_TEXT_ERROR_NOTICE_TEXT: &str =
    "Không thể gõ chữ vào máy lúc này, trợ lý vẫn sẽ trả lời bạn.";
pub const DEFAULT_FOCUS_SETTLE_DELAY: Duration = Duration::from_millis(120);

const OVERWRITE_KEY_DELAY: Duration = Duration::from_millis(30);
const SUBMIT_KEY_DELAY: Duration = Duration::from_millis(40);

const TYPE_TEXT_SYSTEM_INSTRUCTION_DESKTOP: &str = "\
Use type_text only when it helps fulfill the user's request. \
When the text to enter is clear, call type_text immediately without asking for confirmation again; ask briefly only if the text is unclear or missing. \
Pass only printable characters (letters, numbers, spaces, punctuation, symbols); never include newlines/Enter, Tab, control characters, or hotkeys. \
When target/context, overwrite, or submit parameters are available, combine focusing the field (target + optional context), replacing existing text (overwrite=true), typing, and pressing Enter (submit=true) in a single type_text call instead of chaining separate click/hotkey/type/Enter turns. \
Use default paste_shortcut \"ctrl_v\" for normal apps, and \"ctrl_shift_v\" (or \"shift_insert\") for terminals. \
If it fails, explain briefly and instruct the user to type manually. \
After typing, check verified (true/false/null), verification.status, and the latest screenshot before confirming the text appeared in the right input field; never claim success when verified is false (ok: false / unchanged).";

const TYPE_TEXT_SYSTEM_INSTRUCTION_MOBILE: &str = "\
Use type_text only when it helps fulfill the user's request. \
When the text to enter is clear, call type_text immediately without asking for confirmation again; ask briefly only if the text is unclear or missing. \
Pass only printable characters (letters, numbers, spaces, punctuation, symbols); never include newlines/Enter, Tab, control characters, or hotkeys. \
When target is available, pass target (and optional context) to focus an input field before typing; type_text replaces text via Android accessibility ACTION_SET_TEXT when supported. \
If it fails, explain briefly and instruct the user to type manually. \
After typing, check verified (true/false/null), verification.status, and the latest screenshot before confirming the text appeared in the right input field; never claim success when verified is false (ok: false / unchanged).";

fn paste_shortcut_canonical(shortcut: PasteShortcut) -> &'static str {
    match shortcut {
        PasteShortcut::CtrlV => "ctrl_v",
        PasteShortcut::CtrlShiftV => "ctrl_shift_v",
        PasteShortcut::ShiftInsert => "shift_insert",
    }
}

fn parse_optional_bool(args: &Value, field: &str) -> Result<bool, String> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(v)) => Ok(*v),
        Some(_) => Err(format!("Invalid '{field}' argument: expected a boolean.")),
    }
}

pub struct TypeTextTool {
    typer: Arc<dyn TextTyper>,
    exec_lock: Arc<tokio::sync::Mutex<()>>,
    snapshot: Option<Arc<dyn ScreenSnapshotPort>>,
    keyboard: Option<Arc<dyn KeyboardPort>>,
    focus_grounder: Option<Arc<dyn ScreenGrounder>>,
    focus_pointer: Option<Arc<dyn PointerPort>>,
    settle_delay: Duration,
    focus_settle_delay: Duration,
    include_paste_shortcut_hints: bool,
    post_action_frame: PostActionFrameSpec,
}

impl TypeTextTool {
    /// Create a new `TypeTextTool` backed by the provided [`TextTyper`].
    pub fn new(typer: Arc<dyn TextTyper>) -> Self {
        Self::with_exec_lock(typer, Arc::new(tokio::sync::Mutex::new(())))
    }

    /// Create a new `TypeTextTool` sharing an external execution lock with other UI I/O tools.
    pub fn with_exec_lock(
        typer: Arc<dyn TextTyper>,
        exec_lock: Arc<tokio::sync::Mutex<()>>,
    ) -> Self {
        Self {
            typer,
            exec_lock,
            snapshot: None,
            keyboard: None,
            focus_grounder: None,
            focus_pointer: None,
            settle_delay: DEFAULT_INPUT_SETTLE_DELAY,
            focus_settle_delay: DEFAULT_FOCUS_SETTLE_DELAY,
            include_paste_shortcut_hints: true,
            post_action_frame: PostActionFrameSpec::LIVE_DEFAULT,
        }
    }

    /// Control whether desktop paste shortcut hints (`ctrl_v`/`ctrl_shift_v`/`shift_insert`) are exposed.
    pub fn with_paste_shortcut_hints(mut self, include: bool) -> Self {
        self.include_paste_shortcut_hints = include;
        self
    }

    /// Attach a [`ScreenSnapshotPort`] for best-effort post-action visual verification.
    pub fn with_snapshot(mut self, snapshot: Arc<dyn ScreenSnapshotPort>) -> Self {
        self.snapshot = Some(snapshot);
        self
    }

    /// Attach a [`KeyboardPort`] to enable atomic `overwrite` (Ctrl+A + Backspace) and `submit` (Enter).
    pub fn with_keyboard(mut self, keyboard: Arc<dyn KeyboardPort>) -> Self {
        self.keyboard = Some(keyboard);
        self
    }

    /// Attach a [`ScreenGrounder`] and [`PointerPort`] to enable focusing a `target` field before typing.
    pub fn with_focus_targeting(
        mut self,
        grounder: Arc<dyn ScreenGrounder>,
        pointer: Arc<dyn PointerPort>,
    ) -> Self {
        self.focus_grounder = Some(grounder);
        self.focus_pointer = Some(pointer);
        self
    }

    /// Override the post-action snapshot resolution and JPEG quality.
    pub fn with_post_action_frame_spec(mut self, spec: PostActionFrameSpec) -> Self {
        self.post_action_frame = spec.sanitized();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_settle_delay(mut self, delay: Duration) -> Self {
        self.settle_delay = delay;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_focus_settle_delay(mut self, delay: Duration) -> Self {
        self.focus_settle_delay = delay;
        self
    }

    fn supports_focus_targeting(&self) -> bool {
        self.focus_grounder.is_some() && self.focus_pointer.is_some() && self.snapshot.is_some()
    }
}

impl Tool for TypeTextTool {
    fn name(&self) -> &'static str {
        TYPE_TEXT_TOOL_NAME
    }

    fn declaration(&self) -> ToolDeclaration {
        let mut properties = json!({
            "text": {
                "type": "string",
                "description": "Exact printable text to type (1 to 2000 Unicode characters: letters, numbers, spaces, punctuation, symbols). Must NOT contain Enter/newlines (\\n/\\r), Tab (\\t), control characters, or keyboard shortcuts."
            }
        });
        if self.include_paste_shortcut_hints {
            properties["paste_shortcut"] = json!({
                "type": "string",
                "enum": ["ctrl_v", "ctrl_shift_v", "shift_insert"],
                "description": "Paste shortcut to use. Default 'ctrl_v' for normal apps; use 'ctrl_shift_v' (or 'shift_insert') when typing into a terminal emulator."
            });
        }
        if self.supports_focus_targeting() {
            properties["target"] = json!({
                "type": "string",
                "description": "Optional visual/label description of the input field to click and focus before typing."
            });
            properties["context"] = json!({
                "type": "string",
                "description": "Optional spatial/window disambiguation hint for locating target."
            });
        }
        if self.keyboard.is_some() {
            properties["overwrite"] = json!({
                "type": "boolean",
                "description": "If true, select all (Ctrl+A) and delete existing text before typing (default false)."
            });
            properties["submit"] = json!({
                "type": "boolean",
                "description": "If true, press Enter after typing (default false)."
            });
        }

        let description = if self.keyboard.is_some() {
            "Type exact printable text. Use only when it helps fulfill the user's request. When the text is clear, execute immediately without asking for confirmation again. Printable characters only (letters, numbers, spaces, punctuation, symbols); NEVER include control/newline characters (\\n/\\r/\\t); use submit=true to press Enter."
        } else {
            "Type exact printable text. Use only when it helps fulfill the user's request. When the text is clear, execute immediately without asking for confirmation again. Printable characters only (letters, numbers, spaces, punctuation, symbols); NEVER include control/newline characters (\\n/\\r/\\t). This tool never submits or presses Enter."
        };

        ToolDeclaration {
            name: TYPE_TEXT_TOOL_NAME.to_string(),
            description: description.to_string(),
            parameters: json!({
                "type": "object",
                "properties": properties,
                "required": ["text"]
            }),
        }
    }

    fn system_instruction(&self) -> Option<&str> {
        if self.include_paste_shortcut_hints {
            Some(TYPE_TEXT_SYSTEM_INSTRUCTION_DESKTOP)
        } else {
            Some(TYPE_TEXT_SYSTEM_INSTRUCTION_MOBILE)
        }
    }

    fn busy_status_text(&self) -> &str {
        TYPE_TEXT_BUSY_STATUS_TEXT
    }

    fn error_notice_text(&self) -> &str {
        TYPE_TEXT_ERROR_NOTICE_TEXT
    }

    fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
        Box::pin(async move {
            let Some(text) = args.get("text").and_then(Value::as_str) else {
                return ToolOutcome::err(
                    "Missing or invalid 'text' argument: expected a printable string.",
                );
            };

            if let Err(err) = validate_printable_text(text) {
                return ToolOutcome::err(format!("Invalid 'text' argument: {err}"));
            }

            let shortcut = if self.include_paste_shortcut_hints {
                match args.get("paste_shortcut") {
                    None | Some(Value::Null) => PasteShortcut::CtrlV,
                    Some(Value::String(raw)) => match PasteShortcut::parse(raw) {
                        Some(parsed) => parsed,
                        None => {
                            return ToolOutcome::err(format!(
                                "Invalid 'paste_shortcut' argument '{raw}': expected one of 'ctrl_v', 'ctrl_shift_v', 'shift_insert'."
                            ));
                        }
                    },
                    Some(_) => {
                        return ToolOutcome::err(
                            "Invalid 'paste_shortcut' argument: expected a string ('ctrl_v', 'ctrl_shift_v', or 'shift_insert').",
                        );
                    }
                }
            } else {
                if matches!(args.get("paste_shortcut"), Some(v) if !v.is_null()) {
                    return ToolOutcome::err(
                        "'paste_shortcut' is not supported on this platform.",
                    );
                }
                PasteShortcut::CtrlV
            };
            let shortcut_canonical = paste_shortcut_canonical(shortcut);

            let target = match parse_optional_text(args, "target", MAX_GROUNDING_TARGET_CHARS) {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let context = match parse_optional_text(args, "context", MAX_GROUNDING_CONTEXT_CHARS) {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            if target.is_some() && !self.supports_focus_targeting() {
                return ToolOutcome::err(
                    "Cannot focus a specific target because grounding/pointer/snapshot is not configured; omit 'target' to type at the current cursor position.",
                );
            }

            let overwrite = match parse_optional_bool(args, "overwrite") {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let submit = match parse_optional_bool(args, "submit") {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            if overwrite && self.keyboard.is_none() {
                return ToolOutcome::err("'overwrite' is not supported on this platform.");
            }
            if submit && self.keyboard.is_none() {
                return ToolOutcome::err("'submit' is not supported on this platform.");
            }

            let exec_lock = Arc::clone(&self.exec_lock);
            let typer = Arc::clone(&self.typer);
            let keyboard = self.keyboard.clone();
            let focus_pointer = self.focus_pointer.clone();
            let focus_settle_delay = self.focus_settle_delay;
            let owned_text = text.to_owned();

            let mut owned_guard = exec_lock.lock_owned().await;

            let (focus_point, before) = if let Some(target_str) = target.as_deref() {
                let snapshot_port = Arc::clone(
                    self.snapshot
                        .as_ref()
                        .expect("snapshot checked by supports_focus_targeting"),
                );
                let (guard, snap) = match tokio::task::spawn_blocking(move || {
                    let res = snapshot_port
                        .capture_snapshot(DEFAULT_VLM_MAX_DIMENSION, DEFAULT_VLM_JPEG_QUALITY);
                    (owned_guard, res)
                })
                .await
                {
                    Ok((guard, Ok(snap))) => (guard, snap),
                    Ok((_guard, Err(err))) => {
                        tracing::warn!(error = %err, "type_text focus snapshot capture failed");
                        return ToolOutcome::err(format!(
                            "Failed to capture screen snapshot: {err:#}"
                        ));
                    }
                    Err(join_err) => {
                        tracing::error!(error = %join_err, "type_text focus snapshot task failed");
                        return ToolOutcome::err("Internal error while capturing screen snapshot.");
                    }
                };
                owned_guard = guard;

                let grounder = self
                    .focus_grounder
                    .as_ref()
                    .expect("grounder checked by supports_focus_targeting");
                let ground_res = match grounder
                    .locate(target_str, context.as_deref(), &snap)
                    .await
                {
                    Ok(res) => res,
                    Err(err) => {
                        tracing::warn!(error = %err, "type_text focus grounding failed");
                        return ToolOutcome::err(format!(
                            "Failed to locate '{target_str}' on screen: {err:#}"
                        ));
                    }
                };

                let GroundingPoint { x, y } = match (ground_res.found, ground_res.point) {
                    (true, Some(pt)) => pt,
                    _ => {
                        let detail = ground_res
                            .reason
                            .as_deref()
                            .map(|r| format!(" ({r})"))
                            .unwrap_or_default();
                        return ToolOutcome::err(format!(
                            "Could not find target '{target_str}' on screen{detail}."
                        ));
                    }
                };

                let point = match NormalizedPoint::new(x, y) {
                    Ok(pt) => pt,
                    Err(err) => {
                        tracing::warn!(error = %err, x, y, "type_text received out-of-range coordinates");
                        return ToolOutcome::err(format!(
                            "Grounding returned invalid coordinates for '{target_str}': {err:#}"
                        ));
                    }
                };

                (Some(point), Some(snap))
            } else if let Some(snapshot) = &self.snapshot {
                let snap = capture_snapshot_best_effort(
                    snapshot,
                    self.post_action_frame.max_dimension,
                    self.post_action_frame.jpeg_quality,
                )
                .await;
                (None, snap)
            } else {
                (None, None)
            };

            let join_res = tokio::task::spawn_blocking(move || {
                let res = (|| -> anyhow::Result<TypeTextResult> {
                    if let (Some(pt), Some(pointer)) = (focus_point, focus_pointer.as_ref()) {
                        pointer
                            .click(pt, MouseButton::Left, false)
                            .map_err(|err| anyhow::anyhow!("Failed to click focus target: {err:#}"))?;
                        if !focus_settle_delay.is_zero() {
                            std::thread::sleep(focus_settle_delay);
                        }
                    }

                    if overwrite {
                        let kb = keyboard.as_ref().ok_or_else(|| {
                            anyhow::anyhow!("keyboard port unavailable for overwrite")
                        })?;
                        kb.press_combo(&KeyCombo {
                            modifiers: vec![KeyCode::Ctrl],
                            key: KeyCode::A,
                        })
                        .map_err(|err| anyhow::anyhow!("Failed to select existing text: {err:#}"))?;
                        if !focus_settle_delay.is_zero() {
                            std::thread::sleep(OVERWRITE_KEY_DELAY);
                        }
                        kb.press_combo(&KeyCombo {
                            modifiers: vec![],
                            key: KeyCode::Backspace,
                        })
                        .map_err(|err| anyhow::anyhow!("Failed to clear existing text: {err:#}"))?;
                        if !focus_settle_delay.is_zero() {
                            std::thread::sleep(OVERWRITE_KEY_DELAY);
                        }
                    }

                    let typed = typer
                        .type_text(&owned_text, shortcut)
                        .map_err(|err| anyhow::anyhow!("Failed to type text: {err:#}"))?;

                    if submit {
                        let kb = keyboard.as_ref().ok_or_else(|| {
                            anyhow::anyhow!("keyboard port unavailable for submit")
                        })?;
                        if !focus_settle_delay.is_zero() {
                            std::thread::sleep(SUBMIT_KEY_DELAY);
                        }
                        kb.press_combo(&KeyCombo {
                            modifiers: vec![],
                            key: KeyCode::Enter,
                        })
                        .map_err(|err| {
                            anyhow::anyhow!("Failed to press Enter to submit: {err:#}")
                        })?;
                    }

                    Ok(typed)
                })();
                (owned_guard, res)
            })
            .await;

            match join_res {
                Ok((owned_guard, Ok(TypeTextResult { chars_typed }))) => {
                    let mut response = json!({
                        "ok": true,
                        "chars_typed": chars_typed,
                    });
                    if self.include_paste_shortcut_hints {
                        response["paste_shortcut"] = json!(shortcut_canonical);
                    }
                    if let (Some(t), Some(pt)) = (&target, focus_point) {
                        response["target"] = json!(t);
                        response["x"] = json!(pt.x);
                        response["y"] = json!(pt.y);
                    }
                    if overwrite {
                        response["overwrite"] = json!(true);
                    }
                    if submit {
                        response["submit"] = json!(true);
                    }
                    let outcome = ToolOutcome::ok(response);
                    if let Some(snapshot) = &self.snapshot {
                        let verification = verify_post_action_with_spec(
                            snapshot,
                            before,
                            focus_point,
                            self.settle_delay,
                            self.post_action_frame,
                        )
                        .await;
                        drop(owned_guard);
                        apply_verification(outcome, verification)
                    } else {
                        drop(owned_guard);
                        outcome.with_observation(ToolObservation {
                            mutates_ui: true,
                            screen_changed: None,
                            screen_fingerprint: None,
                        })
                    }
                }
                Ok((owned_guard, Err(err))) => {
                    drop(owned_guard);
                    tracing::warn!(error = %err, "type_text tool failed");
                    ToolOutcome::err(format!("{err:#}"))
                }
                Err(join_err) => {
                    tracing::error!(error = %join_err, "type_text blocking task failed");
                    ToolOutcome::err("Internal error while executing type_text.")
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use anyhow::bail;

    use super::*;
    use agent_core::tool::{ToolBehavior, ToolRegistry, ToolResponseScheduling};
    use platform_ports::MAX_TYPE_TEXT_CHARS;

    struct MockTyper {
        calls: Mutex<Vec<(String, PasteShortcut)>>,
        fail_with: Option<String>,
        delay: Duration,
        active: AtomicUsize,
        max_active: AtomicUsize,
    }

    impl MockTyper {
        fn ok() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail_with: None,
                delay: Duration::ZERO,
                active: AtomicUsize::new(0),
                max_active: AtomicUsize::new(0),
            }
        }

        fn failing(msg: &str) -> Self {
            Self {
                fail_with: Some(msg.to_string()),
                ..Self::ok()
            }
        }

        fn slow(delay: Duration) -> Self {
            Self {
                delay,
                ..Self::ok()
            }
        }

        fn calls(&self) -> Vec<(String, PasteShortcut)> {
            self.calls.lock().unwrap().clone()
        }

        fn max_active(&self) -> usize {
            self.max_active.load(Ordering::SeqCst)
        }
    }

    impl TextTyper for MockTyper {
        fn type_text(
            &self,
            text: &str,
            paste_shortcut: PasteShortcut,
        ) -> anyhow::Result<TypeTextResult> {
            let cur = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_active.fetch_max(cur, Ordering::SeqCst);

            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }

            self.calls
                .lock()
                .unwrap()
                .push((text.to_string(), paste_shortcut));
            self.active.fetch_sub(1, Ordering::SeqCst);

            if let Some(msg) = &self.fail_with {
                bail!("{msg}");
            }

            Ok(TypeTextResult {
                chars_typed: text.chars().count(),
            })
        }
    }

    #[test]
    fn declaration_and_metadata_match_spec() {
        let tool = TypeTextTool::new(Arc::new(MockTyper::ok()));
        assert_eq!(tool.name(), TYPE_TEXT_TOOL_NAME);

        let decl = tool.declaration();
        assert_eq!(decl.name, TYPE_TEXT_TOOL_NAME);
        assert_eq!(decl.parameters["type"], "object");
        assert_eq!(decl.parameters["required"], json!(["text"]));

        let props = decl.parameters["properties"].as_object().unwrap();
        assert_eq!(props.len(), 2);
        assert_eq!(props["text"]["type"], "string");
        assert_eq!(props["paste_shortcut"]["type"], "string");
        assert_eq!(
            props["paste_shortcut"]["enum"],
            json!(["ctrl_v", "ctrl_shift_v", "shift_insert"])
        );
        assert!(!props.contains_key("submit"));

        let instruction = tool.system_instruction().unwrap();
        assert!(instruction.contains("type_text"));
        assert!(instruction.contains("only when it helps fulfill the user's request"));
        assert!(instruction.contains("without asking for confirmation again"));
        assert!(instruction.contains("never include newlines/Enter"));
        assert!(instruction.contains("ctrl_shift_v"));
        assert!(instruction.contains("shift_insert"));
        assert!(!instruction.contains("frame_sent"));

        assert_eq!(tool.busy_status_text(), TYPE_TEXT_BUSY_STATUS_TEXT);
        assert!(!tool.busy_status_text().is_empty());
        assert_eq!(tool.error_notice_text(), TYPE_TEXT_ERROR_NOTICE_TEXT);
        assert!(!tool.error_notice_text().is_empty());

        let mut reg = ToolRegistry::new();
        reg.register(tool).unwrap();
        assert_eq!(
            reg.preferred_behavior(TYPE_TEXT_TOOL_NAME),
            ToolBehavior::Blocking
        );
        assert_eq!(
            reg.response_scheduling(TYPE_TEXT_TOOL_NAME),
            Some(ToolResponseScheduling::WhenIdle)
        );
    }

    #[test]
    fn declaration_omits_paste_shortcut_when_hints_disabled() {
        let mobile_tool = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_paste_shortcut_hints(false);
        let decl = mobile_tool.declaration();
        let props = decl.parameters["properties"].as_object().unwrap();
        assert_eq!(props.len(), 1);
        assert!(props.contains_key("text"));
        assert!(!props.contains_key("paste_shortcut"));

        let instruction = mobile_tool.system_instruction().unwrap();
        assert!(!instruction.contains("paste_shortcut"));
        assert!(!instruction.contains("ctrl_shift_v"));
        assert!(!instruction.contains("shift_insert"));
        assert!(!instruction.contains("overwrite"));
        assert!(!instruction.contains("submit"));
        assert!(!instruction.contains("frame_sent"));
    }

    #[tokio::test]
    async fn invalid_args_fail_without_invoking_typer() {
        let typer = Arc::new(MockTyper::ok());
        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>);
        let too_long = "a".repeat(MAX_TYPE_TEXT_CHARS + 1);

        let invalid_cases = vec![
            json!({}),
            json!("plain string"),
            json!({ "text": null }),
            json!({ "text": 123 }),
            json!({ "text": true }),
            json!({ "text": ["xin chao"] }),
            json!({ "text": "" }),
            json!({ "text": "   " }),
            json!({ "text": "dòng 1\ndòng 2" }),
            json!({ "text": "dòng 1\rdòng 2" }),
            json!({ "text": "cột 1\tcột 2" }),
            json!({ "text": "abc\0def" }),
            json!({ "text": "abc\u{2028}def" }),
            json!({ "text": "abc\u{2029}def" }),
            json!({ "text": too_long }),
            json!({ "text": "hello", "paste_shortcut": "alt_v" }),
            json!({ "text": "hello", "paste_shortcut": 123 }),
            json!({ "text": "hello", "paste_shortcut": true }),
            json!({ "text": "hello", "paste_shortcut": "" }),
        ];

        for args in invalid_cases {
            let outcome = tool.execute(&args).await;
            assert!(outcome.failed, "expected failure for args: {args}");
            assert!(outcome.response.get("error").is_some());
        }

        assert!(typer.calls().is_empty());
    }

    #[tokio::test]
    async fn happy_path_preserves_untrimmed_vietnamese_text_and_ignores_extra_keys() {
        let typer = Arc::new(MockTyper::ok());
        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>);

        let text = " Xin chào Việt Nam! 😊 ";
        let expected_chars = text.chars().count();
        let outcome = tool
            .execute(&json!({ "text": text, "unknown_extra": true }))
            .await;

        assert!(!outcome.failed);
        assert_eq!(
            outcome.response,
            json!({
                "ok": true,
                "chars_typed": expected_chars,
                "paste_shortcut": "ctrl_v"
            })
        );
        assert_eq!(typer.calls(), vec![(text.to_string(), PasteShortcut::CtrlV)]);
    }

    #[tokio::test]
    async fn supports_null_and_explicit_paste_shortcuts() {
        let typer = Arc::new(MockTyper::ok());
        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>);

        let r_null = tool
            .execute(&json!({ "text": "a", "paste_shortcut": null }))
            .await;
        assert!(!r_null.failed);
        assert_eq!(r_null.response["paste_shortcut"], "ctrl_v");

        let r_csv = tool
            .execute(&json!({ "text": "echo hi", "paste_shortcut": "ctrl_shift_v" }))
            .await;
        assert!(!r_csv.failed);
        assert_eq!(
            r_csv.response,
            json!({ "ok": true, "chars_typed": 7, "paste_shortcut": "ctrl_shift_v" })
        );

        let r_si = tool
            .execute(&json!({ "text": "ls", "paste_shortcut": "shift_insert" }))
            .await;
        assert!(!r_si.failed);
        assert_eq!(
            r_si.response,
            json!({ "ok": true, "chars_typed": 2, "paste_shortcut": "shift_insert" })
        );

        assert_eq!(
            typer.calls(),
            vec![
                ("a".to_string(), PasteShortcut::CtrlV),
                ("echo hi".to_string(), PasteShortcut::CtrlShiftV),
                ("ls".to_string(), PasteShortcut::ShiftInsert),
            ]
        );
    }

    #[tokio::test]
    async fn backend_failure_returns_failed_outcome() {
        let typer = Arc::new(MockTyper::failing("portal denied"));
        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>);

        let outcome = tool.execute(&json!({ "text": "Xin chào" })).await;
        assert!(outcome.failed);
        let err = outcome.response["error"].as_str().unwrap();
        assert!(err.contains("portal denied"));
        assert_eq!(
            typer.calls(),
            vec![("Xin chào".to_string(), PasteShortcut::CtrlV)]
        );
    }

    #[tokio::test]
    async fn concurrent_calls_are_strictly_serialized() {
        let typer = Arc::new(MockTyper::slow(Duration::from_millis(40)));
        let tool = Arc::new(TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>));

        let t1 = Arc::clone(&tool);
        let t2 = Arc::clone(&tool);
        let (r1, r2) = tokio::join!(
            async move { t1.execute(&json!({ "text": "first" })).await },
            async move { t2.execute(&json!({ "text": "second" })).await },
        );

        assert!(!r1.failed);
        assert!(!r2.failed);
        assert_eq!(typer.max_active(), 1);
        assert_eq!(typer.calls().len(), 2);
    }

    #[tokio::test]
    async fn aborting_in_flight_future_holds_lock_until_blocking_call_finishes() {
        struct GateTyper {
            events: Mutex<Vec<String>>,
            first_started_tx: Mutex<Option<std::sync::mpsc::Sender<()>>>,
            first_release_rx: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        }

        impl TextTyper for GateTyper {
            fn type_text(
                &self,
                text: &str,
                _paste_shortcut: PasteShortcut,
            ) -> anyhow::Result<TypeTextResult> {
                self.events.lock().unwrap().push(format!("start:{text}"));
                if text == "first" {
                    if let Some(tx) = self.first_started_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = self.first_release_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                }
                self.events.lock().unwrap().push(format!("end:{text}"));
                Ok(TypeTextResult {
                    chars_typed: text.chars().count(),
                })
            }
        }

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let typer = Arc::new(GateTyper {
            events: Mutex::new(Vec::new()),
            first_started_tx: Mutex::new(Some(started_tx)),
            first_release_rx: Mutex::new(Some(release_rx)),
        });
        let tool = Arc::new(TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>));

        let tool_for_first = Arc::clone(&tool);
        let first_handle =
            tokio::spawn(async move { tool_for_first.execute(&json!({ "text": "first" })).await });

        // Wait until the first call is actively inside the blocking TextTyper.
        tokio::task::spawn_blocking(move || started_rx.recv().unwrap())
            .await
            .unwrap();

        // Abort the first async task while its blocking call is still running.
        first_handle.abort();
        let _ = first_handle.await;

        let tool_for_second = Arc::clone(&tool);
        let second_handle = tokio::spawn(async move {
            tool_for_second
                .execute(&json!({ "text": "second" }))
                .await
        });

        // Give the second task a moment to attempt acquiring the lock.
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(*typer.events.lock().unwrap(), vec!["start:first"]);

        // Release the first blocking call; only then should the second call enter TextTyper.
        release_tx.send(()).unwrap();
        let second_outcome = second_handle.await.unwrap();
        assert!(!second_outcome.failed);

        assert_eq!(
            *typer.events.lock().unwrap(),
            vec!["start:first", "end:first", "start:second", "end:second"]
        );
    }

    struct SequenceSnapshot {
        items: Mutex<std::collections::VecDeque<Result<platform_ports::ScreenSnapshot, String>>>,
        calls: AtomicUsize,
    }

    impl SequenceSnapshot {
        fn new(
            items: Vec<Result<platform_ports::ScreenSnapshot, String>>,
        ) -> Arc<Self> {
            Arc::new(Self {
                items: Mutex::new(items.into()),
                calls: AtomicUsize::new(0),
            })
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl ScreenSnapshotPort for SequenceSnapshot {
        fn capture_snapshot(
            &self,
            _max_dimension: u32,
            _jpeg_quality: u8,
        ) -> anyhow::Result<platform_ports::ScreenSnapshot> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match self.items.lock().unwrap().pop_front() {
                Some(Ok(snap)) => Ok(snap),
                Some(Err(msg)) => bail!("{msg}"),
                None => bail!("no snapshot queued"),
            }
        }
    }

    #[tokio::test]
    async fn snapshot_none_sets_observation_without_verification() {
        let typer = Arc::new(MockTyper::ok());
        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>);
        let outcome = tool.execute(&json!({ "text": "hello" })).await;
        assert!(!outcome.failed);
        assert!(outcome.response.get("verification").is_none());
        assert!(outcome.post_action_frame.is_none());
        assert_eq!(
            outcome.observation,
            Some(ToolObservation {
                mutates_ui: true,
                screen_changed: None,
                screen_fingerprint: None,
            })
        );
    }

    #[tokio::test]
    async fn invalid_args_skip_before_snapshot() {
        let snap = SequenceSnapshot::new(vec![]);
        let tool = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
            .with_settle_delay(Duration::ZERO);
        let outcome = tool.execute(&json!({ "text": "" })).await;
        assert!(outcome.failed);
        assert_eq!(snap.call_count(), 0);
    }

    #[tokio::test]
    async fn verification_reports_changed_and_unchanged() {
        use crate::verification::make_test_jpeg_snapshot;

        let before = make_test_jpeg_snapshot(160, 90, [20, 30, 40], None);
        let after_changed = make_test_jpeg_snapshot(160, 90, [220, 210, 200], None);
        let snap_changed = SequenceSnapshot::new(vec![Ok(before.clone()), Ok(after_changed)]);
        let tool_changed = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap_changed) as Arc<dyn ScreenSnapshotPort>)
            .with_settle_delay(Duration::ZERO);
        let r_changed = tool_changed.execute(&json!({ "text": "hi" })).await;
        assert!(!r_changed.failed);
        assert_eq!(r_changed.response["ok"], true);
        assert_eq!(r_changed.response["verified"], true);
        assert_eq!(r_changed.response["verification"]["status"], "changed");
        assert_eq!(r_changed.response["verification"]["screen_changed"], true);
        assert!(r_changed.post_action_frame.is_some());
        let obs = r_changed.observation.unwrap();
        assert!(obs.mutates_ui);
        assert_eq!(obs.screen_changed, Some(true));
        assert!(obs.screen_fingerprint.is_some());
        assert_eq!(snap_changed.call_count(), 2);

        let snap_same = SequenceSnapshot::new(vec![Ok(before.clone()), Ok(before)]);
        let tool_same = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap_same) as Arc<dyn ScreenSnapshotPort>)
            .with_settle_delay(Duration::ZERO);
        let r_same = tool_same.execute(&json!({ "text": "hi" })).await;
        assert!(!r_same.failed);
        assert_eq!(r_same.response["ok"], false);
        assert_eq!(r_same.response["verified"], false);
        assert_eq!(r_same.response["action_dispatched"], true);
        assert_eq!(r_same.response["verification"]["status"], "unchanged");
        assert_eq!(r_same.response["verification"]["screen_changed"], false);
        assert!(r_same.post_action_frame.is_some());
        assert_eq!(r_same.observation.unwrap().screen_changed, Some(false));
        assert_eq!(snap_same.call_count(), 2);
    }

    #[tokio::test]
    async fn snapshot_failure_resilient_and_backend_error_skips_after() {
        use crate::verification::make_test_jpeg_snapshot;

        let snap_fail = SequenceSnapshot::new(vec![
            Err("before failed".to_string()),
            Err("after failed".to_string()),
        ]);
        let tool_ok = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap_fail) as Arc<dyn ScreenSnapshotPort>)
            .with_settle_delay(Duration::ZERO);
        let outcome = tool_ok.execute(&json!({ "text": "ok" })).await;
        assert!(!outcome.failed);
        assert_eq!(outcome.response["verification"]["status"], "unavailable");
        assert!(outcome.post_action_frame.is_none());
        let obs = outcome.observation.unwrap();
        assert!(obs.mutates_ui);
        assert_eq!(obs.screen_changed, None);

        let before = make_test_jpeg_snapshot(64, 64, [10, 20, 30], None);
        let snap_err = SequenceSnapshot::new(vec![Ok(before.clone()), Ok(before)]);
        let tool_err = TypeTextTool::new(Arc::new(MockTyper::failing("boom")))
            .with_snapshot(Arc::clone(&snap_err) as Arc<dyn ScreenSnapshotPort>)
            .with_settle_delay(Duration::ZERO);
        let err_outcome = tool_err.execute(&json!({ "text": "ok" })).await;
        assert!(err_outcome.failed);
        assert_eq!(snap_err.call_count(), 1);
        assert!(err_outcome.post_action_frame.is_none());
        assert!(err_outcome.observation.is_none());
    }

    struct RecordingKeyboard {
        events: Arc<Mutex<Vec<String>>>,
        combos: Mutex<Vec<KeyCombo>>,
        fail_on: Option<KeyCode>,
    }

    impl RecordingKeyboard {
        fn new(events: Arc<Mutex<Vec<String>>>) -> Arc<Self> {
            Arc::new(Self {
                events,
                combos: Mutex::new(Vec::new()),
                fail_on: None,
            })
        }

        fn failing_on(events: Arc<Mutex<Vec<String>>>, key: KeyCode) -> Arc<Self> {
            Arc::new(Self {
                events,
                combos: Mutex::new(Vec::new()),
                fail_on: Some(key),
            })
        }

        fn combos(&self) -> Vec<KeyCombo> {
            self.combos.lock().unwrap().clone()
        }
    }

    impl KeyboardPort for RecordingKeyboard {
        fn press_combo(&self, combo: &KeyCombo) -> anyhow::Result<()> {
            self.events
                .lock()
                .unwrap()
                .push(format!("key:{}", combo.canonical_string()));
            self.combos.lock().unwrap().push(combo.clone());
            if self.fail_on == Some(combo.key) {
                bail!("key {:?} failed", combo.key);
            }
            Ok(())
        }

        fn key_down(&self, _key: KeyCode) -> anyhow::Result<()> {
            Ok(())
        }

        fn key_up(&self, _key: KeyCode) -> anyhow::Result<()> {
            Ok(())
        }
    }

    struct RecordingPointer {
        events: Arc<Mutex<Vec<String>>>,
        clicks: Mutex<Vec<(NormalizedPoint, MouseButton, bool)>>,
        fail_with: Option<String>,
    }

    impl RecordingPointer {
        fn new(events: Arc<Mutex<Vec<String>>>) -> Arc<Self> {
            Arc::new(Self {
                events,
                clicks: Mutex::new(Vec::new()),
                fail_with: None,
            })
        }

        fn failing(events: Arc<Mutex<Vec<String>>>, msg: &str) -> Arc<Self> {
            Arc::new(Self {
                events,
                clicks: Mutex::new(Vec::new()),
                fail_with: Some(msg.to_string()),
            })
        }

        fn clicks(&self) -> Vec<(NormalizedPoint, MouseButton, bool)> {
            self.clicks.lock().unwrap().clone()
        }
    }

    impl PointerPort for RecordingPointer {
        fn click(
            &self,
            point: NormalizedPoint,
            button: MouseButton,
            double_click: bool,
        ) -> anyhow::Result<()> {
            self.events.lock().unwrap().push("click".to_string());
            self.clicks
                .lock()
                .unwrap()
                .push((point, button, double_click));
            if let Some(msg) = &self.fail_with {
                bail!("{msg}");
            }
            Ok(())
        }

        fn scroll(
            &self,
            _point: Option<NormalizedPoint>,
            _direction: platform_ports::ScrollDirection,
            _ticks: u32,
        ) -> anyhow::Result<()> {
            Ok(())
        }

        fn drag(
            &self,
            _from: NormalizedPoint,
            _to: NormalizedPoint,
            _button: MouseButton,
        ) -> anyhow::Result<()> {
            Ok(())
        }
    }

    struct RecordingGrounder {
        events: Arc<Mutex<Vec<String>>>,
        result: vlm_client::GroundingResult,
    }

    impl RecordingGrounder {
        fn found(events: Arc<Mutex<Vec<String>>>, x: f64, y: f64) -> Arc<Self> {
            Arc::new(Self {
                events,
                result: vlm_client::GroundingResult {
                    found: true,
                    point: Some(GroundingPoint { x, y }),
                    reason: None,
                },
            })
        }

        fn not_found(events: Arc<Mutex<Vec<String>>>, reason: &str) -> Arc<Self> {
            Arc::new(Self {
                events,
                result: vlm_client::GroundingResult {
                    found: false,
                    point: None,
                    reason: Some(reason.to_string()),
                },
            })
        }
    }

    impl ScreenGrounder for RecordingGrounder {
        fn locate<'a>(
            &'a self,
            target: &'a str,
            _context: Option<&'a str>,
            _snapshot: &'a platform_ports::ScreenSnapshot,
        ) -> BoxFuture<'a, anyhow::Result<vlm_client::GroundingResult>> {
            let target = target.to_string();
            Box::pin(async move {
                self.events
                    .lock()
                    .unwrap()
                    .push(format!("locate:{target}"));
                Ok(self.result.clone())
            })
        }
    }

    struct RecordingTyper {
        events: Arc<Mutex<Vec<String>>>,
        fail_with: Option<String>,
    }

    impl RecordingTyper {
        fn new(events: Arc<Mutex<Vec<String>>>) -> Arc<Self> {
            Arc::new(Self {
                events,
                fail_with: None,
            })
        }

        fn failing(events: Arc<Mutex<Vec<String>>>, msg: &str) -> Arc<Self> {
            Arc::new(Self {
                events,
                fail_with: Some(msg.to_string()),
            })
        }
    }

    impl TextTyper for RecordingTyper {
        fn type_text(
            &self,
            text: &str,
            _paste_shortcut: PasteShortcut,
        ) -> anyhow::Result<TypeTextResult> {
            self.events.lock().unwrap().push(format!("type:{text}"));
            if let Some(msg) = &self.fail_with {
                bail!("{msg}");
            }
            Ok(TypeTextResult {
                chars_typed: text.chars().count(),
            })
        }
    }

    struct RecordingSnapshot {
        events: Arc<Mutex<Vec<String>>>,
        dims: Mutex<Vec<(u32, u8)>>,
        frames: Mutex<std::collections::VecDeque<platform_ports::ScreenSnapshot>>,
    }

    impl RecordingSnapshot {
        fn new(
            events: Arc<Mutex<Vec<String>>>,
            frames: Vec<platform_ports::ScreenSnapshot>,
        ) -> Arc<Self> {
            Arc::new(Self {
                events,
                dims: Mutex::new(Vec::new()),
                frames: Mutex::new(frames.into()),
            })
        }

        fn dims(&self) -> Vec<(u32, u8)> {
            self.dims.lock().unwrap().clone()
        }
    }

    impl ScreenSnapshotPort for RecordingSnapshot {
        fn capture_snapshot(
            &self,
            max_dimension: u32,
            jpeg_quality: u8,
        ) -> anyhow::Result<platform_ports::ScreenSnapshot> {
            self.events.lock().unwrap().push("snapshot".to_string());
            self.dims.lock().unwrap().push((max_dimension, jpeg_quality));
            self.frames
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| anyhow::anyhow!("no snapshot queued"))
        }
    }

    #[test]
    fn dynamic_schema_matches_capabilities() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let kb = RecordingKeyboard::new(Arc::clone(&events));
        let ptr = RecordingPointer::new(Arc::clone(&events));
        let grounder = RecordingGrounder::found(Arc::clone(&events), 0.5, 0.5);
        let snap = RecordingSnapshot::new(Arc::clone(&events), vec![]);

        // Full desktop: text, paste_shortcut, target, context, overwrite, submit
        let full_desktop = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
            .with_keyboard(Arc::clone(&kb) as Arc<dyn KeyboardPort>)
            .with_focus_targeting(
                Arc::clone(&grounder) as Arc<dyn ScreenGrounder>,
                Arc::clone(&ptr) as Arc<dyn PointerPort>,
            );
        let decl = full_desktop.declaration();
        let props = decl.parameters["properties"].as_object().unwrap();
        assert_eq!(props.len(), 6);
        for key in [
            "text",
            "paste_shortcut",
            "target",
            "context",
            "overwrite",
            "submit",
        ] {
            assert!(props.contains_key(key), "missing {key}");
        }
        let instr = full_desktop.system_instruction().unwrap();
        assert!(instr.contains("overwrite=true"));
        assert!(instr.contains("submit=true"));
        assert!(instr.contains("verified"));
        assert!(instr.contains("verification.status"));

        // Desktop without grounder: text, paste_shortcut, overwrite, submit (no target/context)
        let desktop_no_grounder = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
            .with_keyboard(Arc::clone(&kb) as Arc<dyn KeyboardPort>);
        let decl = desktop_no_grounder.declaration();
        let props = decl.parameters["properties"].as_object().unwrap();
        assert_eq!(props.len(), 4);
        assert!(props.contains_key("text"));
        assert!(props.contains_key("paste_shortcut"));
        assert!(props.contains_key("overwrite"));
        assert!(props.contains_key("submit"));
        assert!(!props.contains_key("target"));
        assert!(!props.contains_key("context"));

        // Mobile with focus targeting and without keyboard: text, target, context
        let mobile_with_focus = TypeTextTool::new(Arc::new(MockTyper::ok()))
            .with_paste_shortcut_hints(false)
            .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
            .with_focus_targeting(
                Arc::clone(&grounder) as Arc<dyn ScreenGrounder>,
                Arc::clone(&ptr) as Arc<dyn PointerPort>,
            );
        let decl = mobile_with_focus.declaration();
        let props = decl.parameters["properties"].as_object().unwrap();
        assert_eq!(props.len(), 3);
        assert!(props.contains_key("text"));
        assert!(props.contains_key("target"));
        assert!(props.contains_key("context"));
        assert!(!props.contains_key("paste_shortcut"));
        assert!(!props.contains_key("overwrite"));
        assert!(!props.contains_key("submit"));
        let m_instr = mobile_with_focus.system_instruction().unwrap();
        assert!(m_instr.contains("target"));
        assert!(m_instr.contains("ACTION_SET_TEXT"));
        assert!(!m_instr.contains("paste_shortcut"));
        assert!(!m_instr.contains("ctrl_shift_v"));
        assert!(!m_instr.contains("shift_insert"));
        assert!(!m_instr.contains("overwrite"));
        assert!(!m_instr.contains("submit"));
        assert!(!decl.description.contains("submit=true"));
        assert!(decl.description.contains("never submits or presses Enter"));
    }

    #[tokio::test]
    async fn atomic_focus_overwrite_type_submit_executes_in_strict_order_with_roi() {
        use crate::verification::make_test_jpeg_snapshot;

        let events = Arc::new(Mutex::new(Vec::new()));
        let before = make_test_jpeg_snapshot(320, 180, [30, 40, 50], None);
        // Localized small change only around normalized (0.5, 0.5) -> (160, 90)
        let after =
            make_test_jpeg_snapshot(320, 180, [30, 40, 50], Some((156, 86, 8, 8, [245, 245, 245])));
        let snap = RecordingSnapshot::new(Arc::clone(&events), vec![before, after]);
        let grounder = RecordingGrounder::found(Arc::clone(&events), 0.5, 0.5);
        let ptr = RecordingPointer::new(Arc::clone(&events));
        let kb = RecordingKeyboard::new(Arc::clone(&events));
        let typer = RecordingTyper::new(Arc::clone(&events));

        let tool = TypeTextTool::new(Arc::clone(&typer) as Arc<dyn TextTyper>)
            .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
            .with_keyboard(Arc::clone(&kb) as Arc<dyn KeyboardPort>)
            .with_focus_targeting(
                Arc::clone(&grounder) as Arc<dyn ScreenGrounder>,
                Arc::clone(&ptr) as Arc<dyn PointerPort>,
            )
            .with_settle_delay(Duration::ZERO)
            .with_focus_settle_delay(Duration::ZERO);

        let out = tool
            .execute(&json!({
                "text": "rust lang",
                "target": "Search bar",
                "context": "top",
                "overwrite": true,
                "submit": true
            }))
            .await;

        assert!(!out.failed);
        assert_eq!(out.response["ok"], true);
        assert_eq!(out.response["chars_typed"], 9);
        assert_eq!(out.response["paste_shortcut"], "ctrl_v");
        assert_eq!(out.response["target"], "Search bar");
        assert_eq!(out.response["x"], 0.5);
        assert_eq!(out.response["y"], 0.5);
        assert_eq!(out.response["overwrite"], true);
        assert_eq!(out.response["submit"], true);
        assert_eq!(out.response["verified"], true);
        assert_eq!(out.response["verification"]["status"], "changed");

        assert_eq!(
            *events.lock().unwrap(),
            vec![
                "snapshot",
                "locate:Search bar",
                "click",
                "key:Ctrl+A",
                "key:Backspace",
                "type:rust lang",
                "key:Enter",
                "snapshot",
            ]
        );
        assert_eq!(snap.dims()[0], (DEFAULT_VLM_MAX_DIMENSION, DEFAULT_VLM_JPEG_QUALITY));
        assert_eq!(
            ptr.clicks(),
            vec![(NormalizedPoint { x: 0.5, y: 0.5 }, MouseButton::Left, false)]
        );
        assert_eq!(kb.combos().len(), 3);
    }

    #[tokio::test]
    async fn failure_short_circuits_downstream_steps() {
        use crate::verification::make_test_jpeg_snapshot;
        let frame = || make_test_jpeg_snapshot(64, 64, [10, 20, 30], None);

        // 1. locate not found -> no click, overwrite, type, submit
        let ev1 = Arc::new(Mutex::new(Vec::new()));
        let tool1 = TypeTextTool::new(RecordingTyper::new(Arc::clone(&ev1)))
            .with_snapshot(RecordingSnapshot::new(Arc::clone(&ev1), vec![frame()]))
            .with_keyboard(RecordingKeyboard::new(Arc::clone(&ev1)))
            .with_focus_targeting(
                RecordingGrounder::not_found(Arc::clone(&ev1), "hidden"),
                RecordingPointer::new(Arc::clone(&ev1)),
            )
            .with_settle_delay(Duration::ZERO)
            .with_focus_settle_delay(Duration::ZERO);
        let r1 = tool1
            .execute(&json!({
                "text": "abc",
                "target": "Input",
                "overwrite": true,
                "submit": true
            }))
            .await;
        assert!(r1.failed);
        assert_eq!(*ev1.lock().unwrap(), vec!["snapshot", "locate:Input"]);

        // 2. click fails -> no overwrite, type, submit
        let ev2 = Arc::new(Mutex::new(Vec::new()));
        let tool2 = TypeTextTool::new(RecordingTyper::new(Arc::clone(&ev2)))
            .with_snapshot(RecordingSnapshot::new(Arc::clone(&ev2), vec![frame()]))
            .with_keyboard(RecordingKeyboard::new(Arc::clone(&ev2)))
            .with_focus_targeting(
                RecordingGrounder::found(Arc::clone(&ev2), 0.3, 0.4),
                RecordingPointer::failing(Arc::clone(&ev2), "click denied"),
            )
            .with_settle_delay(Duration::ZERO)
            .with_focus_settle_delay(Duration::ZERO);
        let r2 = tool2
            .execute(&json!({
                "text": "abc",
                "target": "Input",
                "overwrite": true,
                "submit": true
            }))
            .await;
        assert!(r2.failed);
        assert!(r2.response["error"].as_str().unwrap().contains("click denied"));
        assert_eq!(
            *ev2.lock().unwrap(),
            vec!["snapshot", "locate:Input", "click"]
        );

        // 3. overwrite (Ctrl+A) fails -> no Backspace, type, submit
        let ev3 = Arc::new(Mutex::new(Vec::new()));
        let tool3 = TypeTextTool::new(RecordingTyper::new(Arc::clone(&ev3)))
            .with_snapshot(RecordingSnapshot::new(Arc::clone(&ev3), vec![frame()]))
            .with_keyboard(RecordingKeyboard::failing_on(Arc::clone(&ev3), KeyCode::A))
            .with_focus_targeting(
                RecordingGrounder::found(Arc::clone(&ev3), 0.3, 0.4),
                RecordingPointer::new(Arc::clone(&ev3)),
            )
            .with_settle_delay(Duration::ZERO)
            .with_focus_settle_delay(Duration::ZERO);
        let r3 = tool3
            .execute(&json!({
                "text": "abc",
                "target": "Input",
                "overwrite": true,
                "submit": true
            }))
            .await;
        assert!(r3.failed);
        assert_eq!(
            *ev3.lock().unwrap(),
            vec!["snapshot", "locate:Input", "click", "key:Ctrl+A"]
        );

        // 4. type_text fails -> Enter MUST NOT be pressed
        let ev4 = Arc::new(Mutex::new(Vec::new()));
        let tool4 = TypeTextTool::new(RecordingTyper::failing(Arc::clone(&ev4), "type boom"))
            .with_snapshot(RecordingSnapshot::new(Arc::clone(&ev4), vec![frame()]))
            .with_keyboard(RecordingKeyboard::new(Arc::clone(&ev4)))
            .with_focus_targeting(
                RecordingGrounder::found(Arc::clone(&ev4), 0.3, 0.4),
                RecordingPointer::new(Arc::clone(&ev4)),
            )
            .with_settle_delay(Duration::ZERO)
            .with_focus_settle_delay(Duration::ZERO);
        let r4 = tool4
            .execute(&json!({
                "text": "abc",
                "target": "Input",
                "overwrite": true,
                "submit": true
            }))
            .await;
        assert!(r4.failed);
        assert!(r4.response["error"].as_str().unwrap().contains("type boom"));
        assert_eq!(
            *ev4.lock().unwrap(),
            vec![
                "snapshot",
                "locate:Input",
                "click",
                "key:Ctrl+A",
                "key:Backspace",
                "type:abc",
            ]
        );
    }

    #[tokio::test]
    async fn mobile_rejects_desktop_only_args_and_omits_paste_shortcut_in_response() {
        let typer = Arc::new(MockTyper::ok());
        let snap = SequenceSnapshot::new(vec![]);
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let tool = TypeTextTool::with_exec_lock(
            Arc::clone(&typer) as Arc<dyn TextTyper>,
            Arc::clone(&lock),
        )
        .with_paste_shortcut_hints(false)
        .with_snapshot(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>)
        .with_settle_delay(Duration::ZERO);

        // Hold lock to prove rejection happens BEFORE acquiring exec_lock.
        let held = lock.lock().await;
        for bad in [
            json!({ "text": "hello", "paste_shortcut": "ctrl_v" }),
            json!({ "text": "hello", "overwrite": true }),
            json!({ "text": "hello", "submit": true }),
            json!({ "text": "hello", "target": "Search" }),
        ] {
            let res = tool.execute(&bad).await;
            assert!(res.failed, "expected failure for {bad}");
        }
        drop(held);
        assert!(typer.calls().is_empty());
        assert_eq!(snap.call_count(), 0);

        let ok = tool.execute(&json!({ "text": "hello" })).await;
        assert!(!ok.failed);
        assert_eq!(ok.response["ok"], true);
        assert_eq!(ok.response["chars_typed"], 5);
        assert!(ok.response.get("paste_shortcut").is_none());
        assert!(ok.response.get("overwrite").is_none());
        assert!(ok.response.get("submit").is_none());

        let ok_null = tool
            .execute(&json!({ "text": "hi", "paste_shortcut": null }))
            .await;
        assert!(!ok_null.failed);
        assert!(ok_null.response.get("paste_shortcut").is_none());
    }

    #[tokio::test]
    async fn desktop_without_grounder_rejects_target_and_supports_overwrite_submit() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let tool = TypeTextTool::with_exec_lock(
            RecordingTyper::new(Arc::clone(&events)),
            Arc::clone(&lock),
        )
        .with_keyboard(RecordingKeyboard::new(Arc::clone(&events)))
        .with_focus_settle_delay(Duration::ZERO);

        let held = lock.lock().await;
        let bad = tool.execute(&json!({ "text": "hi", "target": "box" })).await;
        assert!(bad.failed);
        assert!(bad.response["error"].as_str().unwrap().contains("omit 'target'"));
        drop(held);
        assert!(events.lock().unwrap().is_empty());

        let ok = tool
            .execute(&json!({ "text": "hi", "overwrite": true, "submit": true }))
            .await;
        assert!(!ok.failed);
        assert_eq!(ok.response["overwrite"], true);
        assert_eq!(ok.response["submit"], true);
        assert_eq!(
            *events.lock().unwrap(),
            vec!["key:Ctrl+A", "key:Backspace", "type:hi", "key:Enter"]
        );
    }
}
