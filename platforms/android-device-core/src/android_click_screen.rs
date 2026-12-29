use std::sync::Arc;
use std::time::Duration;

use agent_core::tool::{BoxFuture, Tool, ToolDeclaration, ToolOutcome};
use agent_tools::CLICK_SCREEN_TOOL_NAME;
use agent_tools::grounding::{
    MAX_GROUNDING_CONTEXT_CHARS, MAX_GROUNDING_TARGET_CHARS, ScreenGrounder,
};
use agent_tools::verification::{
    DEFAULT_INPUT_SETTLE_DELAY, PostActionFrameSpec, apply_verification,
    capture_snapshot_best_effort, verify_post_action_with_spec,
};
use platform_ports::{
    ClickNodeTarget, DEFAULT_VLM_JPEG_QUALITY, DEFAULT_VLM_MAX_DIMENSION, DeviceControlPort,
    MouseButton, NormalizedPoint, PointerPort, ScreenSnapshotPort,
};
use serde_json::{Value, json};

use crate::device_control::DEFAULT_INSPECT_UI_MAX_NODES;
use crate::ui_tree_first::{
    HighConfidenceMatch, UiTreeFreshness, attach_ui_tree, capture_compact_ui_tree,
    compact_ui_tree_json, count_interactive_nodes, match_high_confidence_node, node_center,
};

const ANDROID_CLICK_SCREEN_BUSY_STATUS_TEXT: &str = "Đang tìm vị trí và chạm màn hình...";
const ANDROID_CLICK_SCREEN_ERROR_NOTICE_TEXT: &str =
    "Không thể chạm vào vị trí đó lúc này, trợ lý vẫn sẽ trả lời bạn.";

const ANDROID_CLICK_SCREEN_SYSTEM_INSTRUCTION: &str = "\
click_screen is a SLOW VISUAL FALLBACK ONLY on Android. \
Always prefer device_control(action=\"inspect_ui\" / \"click_node\") first. \
If click_screen returns deferred_to_ui_tree=true, pick the matching node_id from ui_tree and call device_control(action=\"click_node\", node_id=..., snapshot_id=...); only re-call click_screen with force_vlm=true if the target is genuinely absent from ui_tree (Canvas, WebView, Game, or unlabeled icon). \
Do not tap permanent deletion, payment, or sensitive confirmation controls without explicit user confirmation. \
After tapping, check verified (true/false/null), verification.status, ui_tree, and the latest screenshot before claiming completion; never claim success when verified is false (ok: false / unchanged).";

fn parse_required_target(args: &Value) -> Result<String, String> {
    let Some(raw) = args.get("target").and_then(Value::as_str) else {
        return Err(
            "Missing or invalid 'target' argument: expected a non-empty string.".to_string(),
        );
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Invalid 'target' argument: expected a non-empty string.".to_string());
    }
    if trimmed.chars().count() > MAX_GROUNDING_TARGET_CHARS {
        return Err(format!(
            "Invalid 'target' argument: exceeds maximum length of {MAX_GROUNDING_TARGET_CHARS} characters."
        ));
    }
    Ok(trimmed.to_string())
}

fn parse_optional_context(args: &Value) -> Result<Option<String>, String> {
    match args.get("context") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if trimmed.chars().count() > MAX_GROUNDING_CONTEXT_CHARS {
                return Err(format!(
                    "Invalid 'context' argument: exceeds maximum length of {MAX_GROUNDING_CONTEXT_CHARS} characters."
                ));
            }
            Ok(Some(trimmed.to_string()))
        }
        Some(_) => Err("Invalid 'context' argument: expected a string.".to_string()),
    }
}

fn parse_optional_bool(args: &Value, field: &str) -> Result<bool, String> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(v)) => Ok(*v),
        Some(_) => Err(format!("Invalid '{field}' argument: expected a boolean.")),
    }
}

/// Android-native UI-tree-first tap tool that gates VLM grounding behind Accessibility UI tree checks.
pub struct AndroidClickScreenTool {
    device_control: Arc<dyn DeviceControlPort>,
    grounder: Arc<dyn ScreenGrounder>,
    snapshot: Arc<dyn ScreenSnapshotPort>,
    pointer: Arc<dyn PointerPort>,
    exec_lock: Arc<tokio::sync::Mutex<()>>,
    freshness: Arc<UiTreeFreshness>,
    has_device_control_tool: bool,
    settle_delay: Duration,
    post_action_frame: PostActionFrameSpec,
}

impl AndroidClickScreenTool {
    #[allow(clippy::too_many_arguments)]
    pub fn with_exec_lock(
        device_control: Arc<dyn DeviceControlPort>,
        grounder: Arc<dyn ScreenGrounder>,
        snapshot: Arc<dyn ScreenSnapshotPort>,
        pointer: Arc<dyn PointerPort>,
        exec_lock: Arc<tokio::sync::Mutex<()>>,
        freshness: Arc<UiTreeFreshness>,
        has_device_control_tool: bool,
    ) -> Self {
        Self {
            device_control,
            grounder,
            snapshot,
            pointer,
            exec_lock,
            freshness,
            has_device_control_tool,
            settle_delay: DEFAULT_INPUT_SETTLE_DELAY,
            post_action_frame: PostActionFrameSpec::LIVE_DEFAULT,
        }
    }

    pub fn with_post_action_frame_spec(mut self, spec: PostActionFrameSpec) -> Self {
        self.post_action_frame = spec.sanitized();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_settle_delay(mut self, delay: Duration) -> Self {
        self.settle_delay = delay;
        self
    }
}

impl Tool for AndroidClickScreenTool {
    fn name(&self) -> &'static str {
        CLICK_SCREEN_TOOL_NAME
    }

    fn declaration(&self) -> ToolDeclaration {
        ToolDeclaration {
            name: CLICK_SCREEN_TOOL_NAME.to_string(),
            description: "SLOW VISUAL FALLBACK ONLY. Tap an on-screen element that does NOT exist in the Accessibility UI tree (Canvas, WebView, Game, or unlabeled icon). Always prefer device_control(action='inspect_ui' / 'click_node') first. By default this tool checks the UI tree before invoking VLM grounding; set force_vlm=true ONLY after checking ui_tree and confirming the target is absent.".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "target": {
                        "type": "string",
                        "description": "Clear description of the UI element to tap (visible label, icon, or control)."
                    },
                    "context": {
                        "type": "string",
                        "description": "Optional spatial/window disambiguation hint (e.g. 'top right corner', 'inside Settings dialog')."
                    },
                    "long_press": {
                        "type": "boolean",
                        "description": "Whether to perform a long press instead of a normal tap (default false)."
                    },
                    "double_tap": {
                        "type": "boolean",
                        "description": "Whether to perform a double tap instead of a single tap (default false)."
                    },
                    "force_vlm": {
                        "type": "boolean",
                        "description": "Bypass UI-tree deferral ONLY after inspecting a fresh ui_tree and confirming the target is genuinely absent (default false)."
                    }
                },
                "required": ["target"]
            }),
        }
    }

    fn system_instruction(&self) -> Option<&str> {
        Some(ANDROID_CLICK_SCREEN_SYSTEM_INSTRUCTION)
    }

    fn busy_status_text(&self) -> &str {
        ANDROID_CLICK_SCREEN_BUSY_STATUS_TEXT
    }

    fn error_notice_text(&self) -> &str {
        ANDROID_CLICK_SCREEN_ERROR_NOTICE_TEXT
    }

    fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
        Box::pin(async move {
            let target = match parse_required_target(args) {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let context = match parse_optional_context(args) {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let long_press = match parse_optional_bool(args, "long_press") {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let double_tap = match parse_optional_bool(args, "double_tap") {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };
            let force_vlm = match parse_optional_bool(args, "force_vlm") {
                Ok(v) => v,
                Err(err) => return ToolOutcome::err(err),
            };

            if long_press && double_tap {
                return ToolOutcome::err(
                    "Invalid arguments: 'long_press' and 'double_tap' cannot both be true.",
                );
            }

            let guard = Arc::clone(&self.exec_lock).lock_owned().await;

            let bypass_ui_tree = force_vlm && self.freshness.is_fresh();
            if !bypass_ui_tree {
                let port_for_inspect = Arc::clone(&self.device_control);
                let (returned_guard, inspect_res) = match tokio::task::spawn_blocking(move || {
                    let res = port_for_inspect.inspect_ui(None, DEFAULT_INSPECT_UI_MAX_NODES);
                    (guard, res)
                })
                .await
                {
                    Ok(pair) => pair,
                    Err(join_err) => {
                        tracing::error!(error = %join_err, "click_screen inspect_ui task failed");
                        return ToolOutcome::err("Internal error while inspecting UI tree.");
                    }
                };
                let guard = returned_guard;

                match inspect_res {
                    Err(err) => {
                        tracing::warn!(error = %err, "click_screen inspect_ui failed; falling back to VLM");
                        return self
                            .execute_vlm_fallback(
                                guard, target, context, long_press, double_tap,
                            )
                            .await;
                    }
                    Ok(tree) => {
                        self.freshness.record(&tree);
                        let interactive_count = count_interactive_nodes(&tree.nodes);

                        // Case A: empty / non-interactive UI tree (Canvas/Game/WebView) -> VLM immediately.
                        if interactive_count == 0 {
                            return self
                                .execute_vlm_fallback(
                                    guard, target, context, long_press, double_tap,
                                )
                                .await;
                        }

                        // Case B: unambiguous high-confidence interactive node -> auto-click without VLM.
                        if let HighConfidenceMatch::Unique(node) =
                            match_high_confidence_node(&tree.nodes, &target)
                        {
                            let center = match node_center(node) {
                                Ok(pt) => pt,
                                Err(err) => {
                                    tracing::warn!(error = %err, "invalid UI node bounds");
                                    return ToolOutcome::err(format!(
                                        "Invalid UI node bounds for '{target}': {err:#}"
                                    ));
                                }
                            };
                            let node_id = node.id;
                            let snapshot_id = tree.snapshot_id;
                            let label = node
                                .text
                                .clone()
                                .or_else(|| node.desc.clone())
                                .or_else(|| node.resource_id.clone());

                            let before = capture_snapshot_best_effort(
                                &self.snapshot,
                                self.post_action_frame.max_dimension,
                                self.post_action_frame.jpeg_quality,
                            )
                            .await;

                            let click_res = if double_tap {
                                let pointer = Arc::clone(&self.pointer);
                                tokio::task::spawn_blocking(move || {
                                    let res = pointer.click(center, MouseButton::Left, true);
                                    (guard, res)
                                })
                                .await
                            } else {
                                let port_for_click = Arc::clone(&self.device_control);
                                let click_target = ClickNodeTarget {
                                    snapshot_id: Some(snapshot_id),
                                    node_id: Some(node_id),
                                    query: None,
                                    long_click: long_press,
                                };
                                tokio::task::spawn_blocking(move || {
                                    let res = port_for_click
                                        .click_node(&click_target)
                                        .map(|_| ());
                                    (guard, res)
                                })
                                .await
                            };

                            return match click_res {
                                Ok((guard, Ok(()))) => {
                                    let verification = verify_post_action_with_spec(
                                        &self.snapshot,
                                        before,
                                        Some(center),
                                        self.settle_delay,
                                        self.post_action_frame,
                                    )
                                    .await;
                                    let ui_tree = capture_compact_ui_tree(
                                        &self.device_control,
                                        &self.freshness,
                                    )
                                    .await;
                                    drop(guard);
                                    let mut outcome = ToolOutcome::ok(json!({
                                        "ok": true,
                                        "method": "ui_tree_auto",
                                        "target": target,
                                        "node_id": node_id,
                                        "label": label,
                                        "long_press": long_press,
                                        "double_tap": double_tap,
                                        "x": center.x,
                                        "y": center.y,
                                    }));
                                    attach_ui_tree(&mut outcome, ui_tree);
                                    apply_verification(outcome, verification)
                                }
                                Ok((_guard, Err(err))) => {
                                    tracing::warn!(error = %err, "click_screen ui_tree_auto click failed");
                                    ToolOutcome::err(format!(
                                        "Failed to click matched UI node '{target}': {err:#}"
                                    ))
                                }
                                Err(join_err) => {
                                    tracing::error!(error = %join_err, "click_screen ui_tree_auto task failed");
                                    ToolOutcome::err("Internal error while executing click_screen.")
                                }
                            };
                        }

                        // Case C: UI tree has interactive nodes -> defer cleanly so Gemini selects node_id.
                        if self.has_device_control_tool {
                            drop(guard);
                            return ToolOutcome::ok(json!({
                                "ok": false,
                                "action_dispatched": false,
                                "deferred_to_ui_tree": true,
                                "target": target,
                                "reason": "ui_tree_available_inspect_first",
                                "instruction": "UI tree was inspected instead of running slow VLM. Pick the matching node_id from ui_tree and call device_control(action=\"click_node\", node_id=..., snapshot_id=...), or re-call click_screen with force_vlm=true ONLY if the target is genuinely absent from ui_tree.",
                                "ui_tree": compact_ui_tree_json(&tree),
                            }));
                        }

                        // Case D: device_control tool disabled -> fall through to VLM.
                        return self
                            .execute_vlm_fallback(
                                guard, target, context, long_press, double_tap,
                            )
                            .await;
                    }
                }
            }

            self.execute_vlm_fallback(guard, target, context, long_press, double_tap)
                .await
        })
    }
}

impl AndroidClickScreenTool {
    async fn execute_vlm_fallback(
        &self,
        guard: tokio::sync::OwnedMutexGuard<()>,
        target: String,
        context: Option<String>,
        long_press: bool,
        double_tap: bool,
    ) -> ToolOutcome {
        let snapshot_port = Arc::clone(&self.snapshot);
        let (guard, snap) = match tokio::task::spawn_blocking(move || {
            let res =
                snapshot_port.capture_snapshot(DEFAULT_VLM_MAX_DIMENSION, DEFAULT_VLM_JPEG_QUALITY);
            (guard, res)
        })
        .await
        {
            Ok((g, Ok(snap))) => (g, snap),
            Ok((_g, Err(err))) => {
                tracing::warn!(error = %err, "click_screen snapshot capture failed");
                return ToolOutcome::err(format!("Failed to capture screen snapshot: {err:#}"));
            }
            Err(join_err) => {
                tracing::error!(error = %join_err, "click_screen snapshot blocking task failed");
                return ToolOutcome::err("Internal error while capturing screen snapshot.");
            }
        };

        let ground_res = match self
            .grounder
            .locate(&target, context.as_deref(), &snap)
            .await
        {
            Ok(res) => res,
            Err(err) => {
                tracing::warn!(error = %err, "click_screen VLM grounding failed");
                return ToolOutcome::err(format!("Failed to locate '{target}' on screen: {err:#}"));
            }
        };

        let (raw_point, reason) = match (ground_res.found, ground_res.point) {
            (true, Some(pt)) => (pt, ground_res.reason),
            _ => {
                let detail = ground_res
                    .reason
                    .as_deref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default();
                return ToolOutcome::err(format!(
                    "Could not find target '{target}' on screen{detail}."
                ));
            }
        };

        let point = match NormalizedPoint::new(raw_point.x, raw_point.y) {
            Ok(pt) => pt,
            Err(err) => {
                tracing::warn!(error = %err, x = raw_point.x, y = raw_point.y, "click_screen invalid VLM coordinates");
                return ToolOutcome::err(format!(
                    "Grounding returned invalid coordinates for '{target}': {err:#}"
                ));
            }
        };

        let button = if long_press {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        let pointer = Arc::clone(&self.pointer);
        let click_res = tokio::task::spawn_blocking(move || {
            let res = pointer.click(point, button, double_tap);
            (guard, res)
        })
        .await;

        match click_res {
            Ok((guard, Ok(()))) => {
                let verification = verify_post_action_with_spec(
                    &self.snapshot,
                    Some(snap),
                    Some(point),
                    self.settle_delay,
                    self.post_action_frame,
                )
                .await;
                let ui_tree = capture_compact_ui_tree(&self.device_control, &self.freshness).await;
                drop(guard);
                let mut outcome = ToolOutcome::ok(json!({
                    "ok": true,
                    "method": "vlm_fallback",
                    "target": target,
                    "long_press": long_press,
                    "double_tap": double_tap,
                    "x": point.x,
                    "y": point.y,
                    "reason": reason,
                }));
                attach_ui_tree(&mut outcome, ui_tree);
                apply_verification(outcome, verification)
            }
            Ok((_guard, Err(err))) => {
                tracing::warn!(error = %err, "click_screen pointer click failed");
                ToolOutcome::err(format!("Failed to click screen: {err:#}"))
            }
            Err(join_err) => {
                tracing::error!(error = %join_err, "click_screen pointer blocking task failed");
                ToolOutcome::err("Internal error while executing click_screen.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use agent_tools::{GroundingPoint, GroundingResult};
    use anyhow::bail;
    use platform_ports::{
        ClickNodeResult, DeviceNavAction, InstalledAppInfo, LaunchedAppInfo, ScreenSnapshot,
        ScrollDirection, SettingsTarget, UiBounds, UiNodeInfo, UiTreeSnapshot,
    };

    use super::*;

    fn test_node(id: u32, text: &str, clickable: bool) -> UiNodeInfo {
        UiNodeInfo {
            id,
            role: if clickable { "button" } else { "text" }.to_string(),
            text: Some(text.to_string()),
            desc: None,
            resource_id: None,
            clickable,
            long_clickable: false,
            editable: false,
            scrollable: false,
            checkable: false,
            checked: None,
            enabled: true,
            bounds: UiBounds {
                x: 0.2,
                y: 0.3,
                width: 0.2,
                height: 0.1,
            },
        }
    }

    struct MockDevice {
        tree: Mutex<UiTreeSnapshot>,
        inspect_calls: AtomicUsize,
        click_node_calls: Mutex<Vec<ClickNodeTarget>>,
    }

    impl MockDevice {
        fn new(tree: UiTreeSnapshot) -> Self {
            Self {
                tree: Mutex::new(tree),
                inspect_calls: AtomicUsize::new(0),
                click_node_calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl DeviceControlPort for MockDevice {
        fn navigate(&self, _action: DeviceNavAction) -> anyhow::Result<()> {
            Ok(())
        }
        fn open_app(&self, query: &str) -> anyhow::Result<LaunchedAppInfo> {
            Ok(LaunchedAppInfo {
                package_name: "com.example".to_string(),
                label: query.to_string(),
            })
        }
        fn list_apps(
            &self,
            _filter: Option<&str>,
            _limit: usize,
        ) -> anyhow::Result<Vec<InstalledAppInfo>> {
            Ok(vec![])
        }
        fn open_settings(&self, _target: SettingsTarget) -> anyhow::Result<()> {
            Ok(())
        }
        fn inspect_ui(
            &self,
            _query: Option<&str>,
            _max_nodes: usize,
        ) -> anyhow::Result<UiTreeSnapshot> {
            self.inspect_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.tree.lock().unwrap().clone())
        }
        fn click_node(&self, target: &ClickNodeTarget) -> anyhow::Result<ClickNodeResult> {
            self.click_node_calls.lock().unwrap().push(target.clone());
            Ok(ClickNodeResult {
                method: "accessibility_action".to_string(),
                node_id: target.node_id,
                label: target.query.clone(),
                center_x: 0.3,
                center_y: 0.35,
            })
        }
    }

    struct MockVlm {
        calls: AtomicUsize,
    }

    impl ScreenGrounder for MockVlm {
        fn locate<'a>(
            &'a self,
            _target: &'a str,
            _context: Option<&'a str>,
            _snapshot: &'a ScreenSnapshot,
        ) -> BoxFuture<'a, anyhow::Result<GroundingResult>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(GroundingResult {
                    found: true,
                    point: Some(GroundingPoint { x: 0.7, y: 0.8 }),
                    reason: Some("vlm_found".to_string()),
                })
            })
        }
    }

    struct MockSnapshot {
        calls: AtomicUsize,
    }

    impl ScreenSnapshotPort for MockSnapshot {
        fn capture_snapshot(
            &self,
            _max_dimension: u32,
            _jpeg_quality: u8,
        ) -> anyhow::Result<ScreenSnapshot> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ScreenSnapshot {
                mime_type: "image/jpeg",
                data: vec![0xFF, 0xD8, 0xFF].into(),
                width: 100,
                height: 200,
                source_width: 100,
                source_height: 200,
            })
        }
    }

    struct MockPointer {
        clicks: Mutex<Vec<(NormalizedPoint, MouseButton, bool)>>,
    }

    impl PointerPort for MockPointer {
        fn click(
            &self,
            point: NormalizedPoint,
            button: MouseButton,
            double_click: bool,
        ) -> anyhow::Result<()> {
            self.clicks
                .lock()
                .unwrap()
                .push((point, button, double_click));
            Ok(())
        }
        fn scroll(
            &self,
            _point: Option<NormalizedPoint>,
            _direction: ScrollDirection,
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

    struct TestRig {
        tool: AndroidClickScreenTool,
        device: Arc<MockDevice>,
        vlm: Arc<MockVlm>,
        snap: Arc<MockSnapshot>,
        ptr: Arc<MockPointer>,
        freshness: Arc<UiTreeFreshness>,
    }

    fn make_tool(tree: UiTreeSnapshot, has_device_control_tool: bool) -> TestRig {
        let device = Arc::new(MockDevice::new(tree));
        let vlm = Arc::new(MockVlm {
            calls: AtomicUsize::new(0),
        });
        let snap = Arc::new(MockSnapshot {
            calls: AtomicUsize::new(0),
        });
        let ptr = Arc::new(MockPointer {
            clicks: Mutex::new(Vec::new()),
        });
        let freshness = Arc::new(UiTreeFreshness::default());
        let tool = AndroidClickScreenTool::with_exec_lock(
            Arc::clone(&device) as Arc<dyn DeviceControlPort>,
            Arc::clone(&vlm) as Arc<dyn ScreenGrounder>,
            Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>,
            Arc::clone(&ptr) as Arc<dyn PointerPort>,
            Arc::new(tokio::sync::Mutex::new(())),
            Arc::clone(&freshness),
            has_device_control_tool,
        )
        .with_settle_delay(Duration::ZERO);
        TestRig {
            tool,
            device,
            vlm,
            snap,
            ptr,
            freshness,
        }
    }

    fn interactive_tree() -> UiTreeSnapshot {
        UiTreeSnapshot {
            snapshot_id: 5,
            package_name: Some("com.android.settings".to_string()),
            window_count: 1,
            total_nodes: 3,
            truncated: false,
            nodes: vec![
                test_node(1, "Cài đặt", true),
                test_node(2, "Xóa", true),
                test_node(3, "Xóa", true),
            ],
        }
    }

    #[test]
    fn declaration_is_android_native_and_marks_fallback_only() {
        let rig = make_tool(interactive_tree(), true);
        assert_eq!(rig.tool.name(), CLICK_SCREEN_TOOL_NAME);
        let decl = rig.tool.declaration();
        assert!(decl.description.contains("SLOW VISUAL FALLBACK ONLY"));
        let props = decl.parameters["properties"].as_object().unwrap();
        assert!(props.contains_key("target"));
        assert!(props.contains_key("context"));
        assert!(props.contains_key("long_press"));
        assert!(props.contains_key("double_tap"));
        assert!(props.contains_key("force_vlm"));
        assert!(!props.contains_key("button"));
        assert!(!rig.tool.system_instruction().unwrap().contains("frame_sent"));
    }

    #[tokio::test]
    async fn invalid_args_rejected_before_inspect_or_vlm() {
        let rig = make_tool(interactive_tree(), true);
        for bad in [
            json!({}),
            json!({ "target": "   " }),
            json!({ "target": "OK", "long_press": true, "double_tap": true }),
            json!({ "target": "OK", "force_vlm": "yes" }),
        ] {
            assert!(
                rig.tool.execute(&bad).await.failed,
                "expected error for {bad}"
            );
        }
        assert_eq!(rig.device.inspect_calls.load(Ordering::SeqCst), 0);
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
        assert_eq!(rig.snap.calls.load(Ordering::SeqCst), 0);
        assert!(rig.ptr.clicks.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn unique_ui_tree_match_auto_clicks_without_vlm() {
        let rig = make_tool(interactive_tree(), true);

        let tap = rig.tool.execute(&json!({ "target": "nút cai dat" })).await;
        assert!(!tap.failed);
        assert_eq!(tap.response["ok"], true);
        assert_eq!(tap.response["method"], "ui_tree_auto");
        assert_eq!(tap.response["node_id"], 1);
        assert!(tap.response.get("ui_tree").is_some());
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
        assert_eq!(rig.device.click_node_calls.lock().unwrap().len(), 1);
        assert!(!rig.device.click_node_calls.lock().unwrap()[0].long_click);

        let long = rig
            .tool
            .execute(&json!({ "target": "cai dat", "long_press": true }))
            .await;
        assert!(!long.failed);
        assert_eq!(long.response["method"], "ui_tree_auto");
        assert!(rig.device.click_node_calls.lock().unwrap()[1].long_click);

        let dbl = rig
            .tool
            .execute(&json!({ "target": "cai dat", "double_tap": true }))
            .await;
        assert!(!dbl.failed);
        assert_eq!(dbl.response["method"], "ui_tree_auto");
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
        assert_eq!(rig.ptr.clicks.lock().unwrap().len(), 1);
        assert!(rig.ptr.clicks.lock().unwrap()[0].2);
    }

    #[tokio::test]
    async fn unmatched_or_ambiguous_defers_cleanly_without_vlm() {
        let rig = make_tool(interactive_tree(), true);

        let miss = rig
            .tool
            .execute(&json!({ "target": "red star icon" }))
            .await;
        assert!(!miss.failed);
        assert_eq!(miss.response["ok"], false);
        assert_eq!(miss.response["action_dispatched"], false);
        assert_eq!(miss.response["deferred_to_ui_tree"], true);
        assert!(miss.observation.is_none());
        assert_eq!(miss.response["ui_tree"]["snapshot_id"], 5);
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
        assert!(rig.ptr.clicks.lock().unwrap().is_empty());

        let amb = rig.tool.execute(&json!({ "target": "Xóa" })).await;
        assert!(!amb.failed);
        assert_eq!(amb.response["deferred_to_ui_tree"], true);
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn force_vlm_requires_fresh_ui_tree_inspection() {
        let rig = make_tool(interactive_tree(), true);

        // Stale freshness -> still inspects UI tree and defers!
        let blocked = rig
            .tool
            .execute(&json!({ "target": "red star icon", "force_vlm": true }))
            .await;
        assert!(!blocked.failed);
        assert_eq!(blocked.response["deferred_to_ui_tree"], true);
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 0);
        assert!(rig.freshness.is_fresh());

        // Now freshness is valid -> force_vlm invokes VLM directly.
        let allowed = rig
            .tool
            .execute(&json!({ "target": "red star icon", "force_vlm": true }))
            .await;
        assert!(!allowed.failed);
        assert_eq!(allowed.response["method"], "vlm_fallback");
        assert!(allowed.response.get("ui_tree").is_some());
        assert_eq!(rig.vlm.calls.load(Ordering::SeqCst), 1);
        assert_eq!(rig.ptr.clicks.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn empty_ui_tree_and_disabled_device_control_fallback_to_vlm_immediately() {
        let empty_tree = UiTreeSnapshot {
            snapshot_id: 9,
            package_name: Some("com.example.game".to_string()),
            window_count: 1,
            total_nodes: 1,
            truncated: false,
            nodes: vec![test_node(1, "Score: 10", false)],
        };
        let rig_empty = make_tool(empty_tree, true);
        let res = rig_empty.tool.execute(&json!({ "target": "Play" })).await;
        assert!(!res.failed);
        assert_eq!(res.response["method"], "vlm_fallback");
        assert_eq!(rig_empty.vlm.calls.load(Ordering::SeqCst), 1);

        let rig_no_dc = make_tool(interactive_tree(), false);
        let res2 = rig_no_dc
            .tool
            .execute(&json!({ "target": "red star icon" }))
            .await;
        assert!(!res2.failed);
        assert_eq!(res2.response["method"], "vlm_fallback");
        assert_eq!(rig_no_dc.vlm.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn inspect_ui_error_falls_back_to_vlm() {
        struct FailingInspect;
        impl DeviceControlPort for FailingInspect {
            fn navigate(&self, _action: DeviceNavAction) -> anyhow::Result<()> {
                Ok(())
            }
            fn open_app(&self, query: &str) -> anyhow::Result<LaunchedAppInfo> {
                Ok(LaunchedAppInfo {
                    package_name: "com.example".to_string(),
                    label: query.to_string(),
                })
            }
            fn list_apps(
                &self,
                _filter: Option<&str>,
                _limit: usize,
            ) -> anyhow::Result<Vec<InstalledAppInfo>> {
                Ok(vec![])
            }
            fn open_settings(&self, _target: SettingsTarget) -> anyhow::Result<()> {
                Ok(())
            }
            fn inspect_ui(
                &self,
                _query: Option<&str>,
                _max_nodes: usize,
            ) -> anyhow::Result<UiTreeSnapshot> {
                bail!("service busy")
            }
            fn click_node(&self, _target: &ClickNodeTarget) -> anyhow::Result<ClickNodeResult> {
                bail!("unused")
            }
        }

        let vlm = Arc::new(MockVlm {
            calls: AtomicUsize::new(0),
        });
        let tool = AndroidClickScreenTool::with_exec_lock(
            Arc::new(FailingInspect),
            Arc::clone(&vlm) as Arc<dyn ScreenGrounder>,
            Arc::new(MockSnapshot {
                calls: AtomicUsize::new(0),
            }),
            Arc::new(MockPointer {
                clicks: Mutex::new(Vec::new()),
            }),
            Arc::new(tokio::sync::Mutex::new(())),
            Arc::new(UiTreeFreshness::default()),
            true,
        )
        .with_settle_delay(Duration::ZERO);

        let res = tool.execute(&json!({ "target": "OK" })).await;
        assert!(!res.failed);
        assert_eq!(res.response["method"], "vlm_fallback");
        assert_eq!(vlm.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn custom_post_action_frame_spec_passed_to_ui_tree_auto_snapshots() {
        struct RecordingSnapshot {
            calls: Mutex<Vec<(u32, u8)>>,
        }
        impl ScreenSnapshotPort for RecordingSnapshot {
            fn capture_snapshot(
                &self,
                max_dimension: u32,
                jpeg_quality: u8,
            ) -> anyhow::Result<ScreenSnapshot> {
                self.calls.lock().unwrap().push((max_dimension, jpeg_quality));
                Ok(ScreenSnapshot {
                    mime_type: "image/jpeg",
                    data: vec![0xFF, 0xD8, 0xFF].into(),
                    width: 1280,
                    height: 720,
                    source_width: 1280,
                    source_height: 720,
                })
            }
        }
        let snap = Arc::new(RecordingSnapshot {
            calls: Mutex::new(Vec::new()),
        });
        let tool = AndroidClickScreenTool::with_exec_lock(
            Arc::new(MockDevice::new(interactive_tree())),
            Arc::new(MockVlm {
                calls: AtomicUsize::new(0),
            }),
            Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>,
            Arc::new(MockPointer {
                clicks: Mutex::new(Vec::new()),
            }),
            Arc::new(tokio::sync::Mutex::new(())),
            Arc::new(UiTreeFreshness::default()),
            true,
        )
        .with_settle_delay(Duration::ZERO)
        .with_post_action_frame_spec(PostActionFrameSpec::HIGH_DETAIL);

        let res = tool.execute(&json!({ "target": "cai dat" })).await;
        assert!(!res.failed);
        assert_eq!(res.response["method"], "ui_tree_auto");
        assert_eq!(*snap.calls.lock().unwrap(), vec![(1280, 85), (1280, 85)]);
    }
}
