use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_core::tool::{
    BoxFuture, Tool, ToolBehavior, ToolDeclaration, ToolOutcome, ToolResponseScheduling,
};
use agent_tools::{GroundingResult, ScreenGrounder};
use anyhow::Result;
use platform_ports::{DeviceControlPort, NormalizedPoint, ScreenSnapshot, UiNodeInfo, UiTreeSnapshot};
use serde_json::{Map, Value, json};

use crate::device_control::DEFAULT_INSPECT_UI_MAX_NODES;

pub const COMPACT_UI_TREE_MAX_NODES: usize = 48;
pub const COMPACT_NON_INTERACTIVE_CAP: usize = 12;
const DEFAULT_UI_TREE_FRESHNESS_TTL: Duration = Duration::from_secs(15);

/// Returns `true` if the UI node accepts direct interaction (aligned with Kotlin `UiTreeExtractor`).
pub fn is_interactive_node(node: &UiNodeInfo) -> bool {
    node.clickable || node.long_clickable || node.editable || node.checkable
}

/// Counts interactive nodes in a UI tree slice.
pub fn count_interactive_nodes(nodes: &[UiNodeInfo]) -> usize {
    nodes.iter().filter(|n| is_interactive_node(n)).count()
}

#[derive(Debug, Clone)]
struct FreshUiState {
    #[cfg(test)]
    snapshot_id: u64,
    inspected_at: Instant,
}

/// Tracks whether the current screen's Accessibility UI tree was recently inspected.
pub struct UiTreeFreshness {
    ttl: Duration,
    state: Mutex<Option<FreshUiState>>,
}

impl Default for UiTreeFreshness {
    fn default() -> Self {
        Self::new(DEFAULT_UI_TREE_FRESHNESS_TTL)
    }
}

impl UiTreeFreshness {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            state: Mutex::new(None),
        }
    }

    pub fn record(&self, _tree: &UiTreeSnapshot) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = Some(FreshUiState {
                #[cfg(test)]
                snapshot_id: _tree.snapshot_id,
                inspected_at: Instant::now(),
            });
        }
    }

    pub fn invalidate(&self) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = None;
        }
    }

    pub fn is_fresh(&self) -> bool {
        let Ok(guard) = self.state.lock() else {
            return false;
        };
        guard
            .as_ref()
            .is_some_and(|s| s.inspected_at.elapsed() <= self.ttl)
    }

    #[cfg(test)]
    pub fn snapshot_id(&self) -> Option<u64> {
        let Ok(guard) = self.state.lock() else {
            return None;
        };
        guard
            .as_ref()
            .filter(|s| s.inspected_at.elapsed() <= self.ttl)
            .map(|s| s.snapshot_id)
    }
}

fn short_resource_id(raw: &str) -> &str {
    match raw.rsplit_once('/') {
        Some((_, suffix)) if !suffix.is_empty() => suffix,
        _ => raw,
    }
}

fn serialize_compact_node(node: &UiNodeInfo) -> Value {
    let mut obj = Map::new();
    obj.insert("id".to_string(), json!(node.id));
    obj.insert("role".to_string(), json!(node.role));
    if let Some(text) = node.text.as_deref().filter(|s| !s.is_empty()) {
        obj.insert("text".to_string(), json!(text));
    }
    if let Some(desc) = node.desc.as_deref().filter(|s| !s.is_empty()) {
        obj.insert("desc".to_string(), json!(desc));
    }
    if let Some(res) = node.resource_id.as_deref().filter(|s| !s.is_empty()) {
        obj.insert("res".to_string(), json!(short_resource_id(res)));
    }
    if let Some(checked) = node.checked {
        obj.insert("checked".to_string(), json!(checked));
    }
    if node.editable {
        obj.insert("editable".to_string(), json!(true));
    }
    if node.scrollable {
        obj.insert("scrollable".to_string(), json!(true));
    }
    if !node.enabled {
        obj.insert("enabled".to_string(), json!(false));
    }
    Value::Object(obj)
}

/// Serializes a token-efficient compact UI tree preserving exact `snapshot_id` and original `node.id` values.
pub fn compact_ui_tree_json(tree: &UiTreeSnapshot) -> Value {
    let interactive_count = count_interactive_nodes(&tree.nodes);

    let mut primary_indices = Vec::new();
    let mut secondary_indices = Vec::new();
    for (idx, node) in tree.nodes.iter().enumerate() {
        if is_interactive_node(node) || node.scrollable {
            primary_indices.push(idx);
        } else if node.text.as_deref().is_some_and(|s| !s.trim().is_empty())
            || node.desc.as_deref().is_some_and(|s| !s.trim().is_empty())
        {
            secondary_indices.push(idx);
        }
    }

    let mut selected_indices = Vec::with_capacity(COMPACT_UI_TREE_MAX_NODES);
    for idx in primary_indices {
        if selected_indices.len() >= COMPACT_UI_TREE_MAX_NODES {
            break;
        }
        selected_indices.push(idx);
    }

    let remaining = COMPACT_UI_TREE_MAX_NODES.saturating_sub(selected_indices.len());
    let non_interactive_limit = remaining.min(COMPACT_NON_INTERACTIVE_CAP);
    for idx in secondary_indices.into_iter().take(non_interactive_limit) {
        selected_indices.push(idx);
    }

    // Preserve original visual/tree order.
    selected_indices.sort_unstable();

    let selected_count = selected_indices.len();
    let nodes_json: Vec<Value> = selected_indices
        .into_iter()
        .map(|idx| serialize_compact_node(&tree.nodes[idx]))
        .collect();

    let mut out = Map::new();
    out.insert("snapshot_id".to_string(), json!(tree.snapshot_id));
    if let Some(pkg) = tree.package_name.as_deref().filter(|s| !s.is_empty()) {
        out.insert("package_name".to_string(), json!(pkg));
    }
    out.insert("interactive_count".to_string(), json!(interactive_count));
    out.insert(
        "suggest_vlm_fallback".to_string(),
        json!(interactive_count == 0),
    );
    out.insert(
        "truncated".to_string(),
        json!(tree.truncated || selected_count < tree.nodes.len()),
    );
    out.insert("nodes".to_string(), Value::Array(nodes_json));
    Value::Object(out)
}

fn fold_vietnamese_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
        | 'ặ' | 'ẳ' | 'ẵ' | 'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ'
        | 'Ẫ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ặ' | 'Ẳ' | 'Ẵ' => 'a',
        'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' | 'È' | 'É' | 'Ẹ'
        | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => 'e',
        'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' | 'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'i',
        'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
        | 'ợ' | 'ở' | 'ỡ' | 'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ'
        | 'Ỗ' | 'Ơ' | 'Ờ' | 'Ớ' | 'Ợ' | 'Ở' | 'Ỡ' => 'o',
        'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' | 'Ù' | 'Ú' | 'Ụ'
        | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => 'u',
        'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' | 'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'y',
        'đ' | 'Đ' => 'd',
        other => other,
    }
}

/// Lowercases, folds Vietnamese diacritics and `đ`/`Đ`, maps punctuation to spaces, and collapses whitespace.
pub fn normalize_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_was_space = false;

    for raw_ch in raw.chars() {
        let folded = fold_vietnamese_char(raw_ch);
        if matches!(
            folded,
            '-' | '_' | '/' | ':' | '.' | ',' | '(' | ')' | '[' | ']' | '|' | '•'
        ) || folded.is_whitespace()
        {
            if !last_was_space && !out.is_empty() {
                out.push(' ');
                last_was_space = true;
            }
            continue;
        }
        if folded.is_control() {
            continue;
        }
        for lower in folded.to_lowercase() {
            out.push(lower);
        }
        last_was_space = false;
    }

    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn strip_ui_filler_words(normalized: &str) -> String {
    const SINGLE_FILLERS: &[&str] = &[
        "button", "btn", "icon", "switch", "toggle", "tab", "field", "input", "link", "item",
        "option", "nut", "o", "muc",
    ];
    const PHRASE_FILLERS: &[(&str, &str)] = &[("bieu", "tuong"), ("cong", "tac")];

    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let mut kept = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if i + 1 < tokens.len()
            && PHRASE_FILLERS
                .iter()
                .any(|(a, b)| tokens[i] == *a && tokens[i + 1] == *b)
        {
            i += 2;
            continue;
        }
        if SINGLE_FILLERS.contains(&tokens[i]) {
            i += 1;
            continue;
        }
        kept.push(tokens[i]);
        i += 1;
    }

    if kept.is_empty() {
        normalized.to_string()
    } else {
        kept.join(" ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HighConfidenceMatch<'a> {
    Unique(&'a UiNodeInfo),
    Ambiguous,
    None,
}

fn evaluate_tier<'a, F>(candidates: &[&'a UiNodeInfo], predicate: F) -> HighConfidenceMatch<'a>
where
    F: Fn(&UiNodeInfo) -> bool,
{
    let mut matched: Option<&'a UiNodeInfo> = None;
    for &node in candidates {
        if predicate(node) {
            if matched.is_some() {
                return HighConfidenceMatch::Ambiguous;
            }
            matched = Some(node);
        }
    }
    match matched {
        Some(node) => HighConfidenceMatch::Unique(node),
        None => HighConfidenceMatch::None,
    }
}

fn is_whole_word_prefix(haystack: &str, needle: &str) -> bool {
    if !haystack.starts_with(needle) {
        return false;
    }
    match haystack[needle.len()..].chars().next() {
        None | Some(' ') => true,
        Some(_) => false,
    }
}

/// Deterministically matches an enabled interactive node only when confidence is high and unambiguous.
pub fn match_high_confidence_node<'a>(
    nodes: &'a [UiNodeInfo],
    target: &str,
) -> HighConfidenceMatch<'a> {
    let norm_target = normalize_label(target);
    if norm_target.is_empty() {
        return HighConfidenceMatch::None;
    }

    let stripped = strip_ui_filler_words(&norm_target);
    let mut queries = vec![norm_target.as_str()];
    if !stripped.is_empty() && stripped != norm_target {
        queries.push(stripped.as_str());
    }

    let interactive: Vec<&UiNodeInfo> = nodes
        .iter()
        .filter(|n| n.enabled && is_interactive_node(n))
        .collect();
    if interactive.is_empty() {
        return HighConfidenceMatch::None;
    }

    // Tier 1: Exact normalized text/desc or exact Compose " - " segment.
    for q in &queries {
        let res = evaluate_tier(&interactive, |node| {
            let text_hit = node.text.as_deref().is_some_and(|raw| {
                if normalize_label(raw) == *q {
                    return true;
                }
                raw.contains(" - ") && raw.split(" - ").any(|seg| normalize_label(seg) == *q)
            });
            let desc_hit = node
                .desc
                .as_deref()
                .is_some_and(|raw| normalize_label(raw) == *q);
            text_hit || desc_hit
        });
        if res != HighConfidenceMatch::None {
            return res;
        }
    }

    // Tier 2: Exact normalized resource_id or its "/" suffix.
    for q in &queries {
        let res = evaluate_tier(&interactive, |node| {
            node.resource_id.as_deref().is_some_and(|raw| {
                let norm_full = normalize_label(raw);
                let norm_suffix = normalize_label(short_resource_id(raw));
                (!q.contains(' ') && norm_full == *q) || norm_suffix == *q
            })
        });
        if res != HighConfidenceMatch::None {
            return res;
        }
    }

    // Tier 3: Whole-word prefix match on normalized text/desc (only when query >= 3 chars).
    for q in &queries {
        if q.chars().count() < 3 {
            continue;
        }
        let res = evaluate_tier(&interactive, |node| {
            let text_hit = node
                .text
                .as_deref()
                .is_some_and(|raw| is_whole_word_prefix(&normalize_label(raw), q));
            let desc_hit = node
                .desc
                .as_deref()
                .is_some_and(|raw| is_whole_word_prefix(&normalize_label(raw), q));
            text_hit || desc_hit
        });
        if res != HighConfidenceMatch::None {
            return res;
        }
    }

    HighConfidenceMatch::None
}

/// Computes the clamped normalized center point of a UI node.
pub fn node_center(node: &UiNodeInfo) -> Result<NormalizedPoint> {
    let cx = (node.bounds.x + node.bounds.width / 2.0).clamp(0.0, 1.0);
    let cy = (node.bounds.y + node.bounds.height / 2.0).clamp(0.0, 1.0);
    NormalizedPoint::new(cx, cy)
}

/// Inspects the current Accessibility UI tree, updates `freshness`, and returns compact JSON.
pub async fn capture_compact_ui_tree(
    port: &Arc<dyn DeviceControlPort>,
    freshness: &Arc<UiTreeFreshness>,
) -> Option<Value> {
    let port_clone = Arc::clone(port);
    let result = tokio::task::spawn_blocking(move || {
        port_clone.inspect_ui(None, DEFAULT_INSPECT_UI_MAX_NODES)
    })
    .await;

    match result {
        Ok(Ok(tree)) => {
            freshness.record(&tree);
            Some(compact_ui_tree_json(&tree))
        }
        Ok(Err(err)) => {
            tracing::debug!(error = %err, "post-action compact inspect_ui failed");
            freshness.invalidate();
            None
        }
        Err(join_err) => {
            tracing::debug!(error = %join_err, "post-action compact inspect_ui task failed");
            freshness.invalidate();
            None
        }
    }
}

/// Inserts a compact `"ui_tree"` object into `outcome.response` when available.
pub fn attach_ui_tree(outcome: &mut ToolOutcome, ui_tree: Option<Value>) {
    if let (Some(tree), Value::Object(map)) = (ui_tree, &mut outcome.response) {
        map.insert("ui_tree".to_string(), tree);
    }
}

/// Decorator tool that appends a fresh compact `"ui_tree"` after successful executions.
pub struct PostActionUiTreeTool<T> {
    inner: T,
    device_control: Arc<dyn DeviceControlPort>,
    exec_lock: Arc<tokio::sync::Mutex<()>>,
    freshness: Arc<UiTreeFreshness>,
}

impl<T> PostActionUiTreeTool<T> {
    pub fn new(
        inner: T,
        device_control: Arc<dyn DeviceControlPort>,
        exec_lock: Arc<tokio::sync::Mutex<()>>,
        freshness: Arc<UiTreeFreshness>,
    ) -> Self {
        Self {
            inner,
            device_control,
            exec_lock,
            freshness,
        }
    }
}

impl<T: Tool> Tool for PostActionUiTreeTool<T> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn declaration(&self) -> ToolDeclaration {
        self.inner.declaration()
    }

    fn system_instruction(&self) -> Option<&str> {
        self.inner.system_instruction()
    }

    fn busy_status_text(&self) -> &str {
        self.inner.busy_status_text()
    }

    fn error_notice_text(&self) -> &str {
        self.inner.error_notice_text()
    }

    fn response_scheduling(&self) -> ToolResponseScheduling {
        self.inner.response_scheduling()
    }

    fn preferred_behavior(&self) -> ToolBehavior {
        self.inner.preferred_behavior()
    }

    fn reports_busy_activity(&self) -> bool {
        self.inner.reports_busy_activity()
    }

    fn counts_toward_budget(&self) -> bool {
        self.inner.counts_toward_budget()
    }

    fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
        Box::pin(async move {
            let mut outcome = self.inner.execute(args).await;
            if !outcome.failed {
                let _guard = self.exec_lock.lock().await;
                let ui_tree = capture_compact_ui_tree(&self.device_control, &self.freshness).await;
                attach_ui_tree(&mut outcome, ui_tree);
            }
            outcome
        })
    }
}

/// Grounder that resolves elements from the Accessibility UI tree first and optionally falls back to VLM.
pub struct UiTreeFirstGrounder {
    device_control: Arc<dyn DeviceControlPort>,
    vlm: Option<Arc<dyn ScreenGrounder>>,
    freshness: Arc<UiTreeFreshness>,
}

impl UiTreeFirstGrounder {
    pub fn new(
        device_control: Arc<dyn DeviceControlPort>,
        vlm: Option<Arc<dyn ScreenGrounder>>,
        freshness: Arc<UiTreeFreshness>,
    ) -> Self {
        Self {
            device_control,
            vlm,
            freshness,
        }
    }
}

impl ScreenGrounder for UiTreeFirstGrounder {
    fn locate<'a>(
        &'a self,
        target: &'a str,
        context: Option<&'a str>,
        snapshot: &'a ScreenSnapshot,
    ) -> BoxFuture<'a, Result<GroundingResult>> {
        Box::pin(async move {
            let port = Arc::clone(&self.device_control);
            let inspect_res = tokio::task::spawn_blocking(move || {
                port.inspect_ui(None, DEFAULT_INSPECT_UI_MAX_NODES)
            })
            .await;

            if let Ok(Ok(tree)) = inspect_res {
                self.freshness.record(&tree);
                if let HighConfidenceMatch::Unique(node) =
                    match_high_confidence_node(&tree.nodes, target)
                    && let Ok(pt) = node_center(node)
                {
                    let label = node
                        .text
                        .as_deref()
                        .or(node.desc.as_deref())
                        .or(node.resource_id.as_deref())
                        .unwrap_or("node");
                    return Ok(GroundingResult {
                        found: true,
                        point: Some(agent_tools::GroundingPoint { x: pt.x, y: pt.y }),
                        reason: Some(format!("ui_tree_match: {label} (node_id={})", node.id)),
                    });
                }
            }

            match &self.vlm {
                Some(vlm) => vlm.locate(target, context, snapshot).await,
                None => Ok(GroundingResult {
                    found: false,
                    point: None,
                    reason: Some(
                        "no unique UI tree node matched target; use device_control(inspect_ui/click_node) first"
                            .to_string(),
                    ),
                }),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use anyhow::bail;
    use platform_ports::{
        ClickNodeResult, ClickNodeTarget, DeviceNavAction, InstalledAppInfo, LaunchedAppInfo,
        SettingsTarget, UiBounds,
    };

    use super::*;

    fn node(
        id: u32,
        text: Option<&str>,
        desc: Option<&str>,
        resource_id: Option<&str>,
        clickable: bool,
    ) -> UiNodeInfo {
        UiNodeInfo {
            id,
            role: if clickable { "button" } else { "text" }.to_string(),
            text: text.map(str::to_string),
            desc: desc.map(str::to_string),
            resource_id: resource_id.map(str::to_string),
            clickable,
            long_clickable: false,
            editable: false,
            scrollable: false,
            checkable: false,
            checked: None,
            enabled: true,
            bounds: UiBounds {
                x: 0.2,
                y: 0.4,
                width: 0.4,
                height: 0.1,
            },
        }
    }

    struct StubDevicePort {
        tree: Mutex<Result<UiTreeSnapshot, String>>,
    }

    impl StubDevicePort {
        fn with_tree(tree: UiTreeSnapshot) -> Self {
            Self {
                tree: Mutex::new(Ok(tree)),
            }
        }
    }

    impl DeviceControlPort for StubDevicePort {
        fn navigate(&self, _action: DeviceNavAction) -> Result<()> {
            Ok(())
        }
        fn open_app(&self, query: &str) -> Result<LaunchedAppInfo> {
            Ok(LaunchedAppInfo {
                package_name: "com.example".to_string(),
                label: query.to_string(),
            })
        }
        fn list_apps(&self, _filter: Option<&str>, _limit: usize) -> Result<Vec<InstalledAppInfo>> {
            Ok(vec![])
        }
        fn open_settings(&self, _target: SettingsTarget) -> Result<()> {
            Ok(())
        }
        fn inspect_ui(&self, _query: Option<&str>, _max_nodes: usize) -> Result<UiTreeSnapshot> {
            match self.tree.lock().unwrap().clone() {
                Ok(t) => Ok(t),
                Err(e) => bail!("{e}"),
            }
        }
        fn click_node(&self, target: &ClickNodeTarget) -> Result<ClickNodeResult> {
            Ok(ClickNodeResult {
                method: "accessibility_action".to_string(),
                node_id: target.node_id,
                label: target.query.clone(),
                center_x: 0.4,
                center_y: 0.45,
            })
        }
    }

    struct CountingVlm {
        calls: AtomicUsize,
    }

    impl ScreenGrounder for CountingVlm {
        fn locate<'a>(
            &'a self,
            _target: &'a str,
            _context: Option<&'a str>,
            _snapshot: &'a ScreenSnapshot,
        ) -> BoxFuture<'a, Result<GroundingResult>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                Ok(GroundingResult {
                    found: true,
                    point: Some(agent_tools::GroundingPoint { x: 0.9, y: 0.9 }),
                    reason: Some("vlm".to_string()),
                })
            })
        }
    }

    struct DummyTool {
        fail: bool,
    }

    impl Tool for DummyTool {
        fn name(&self) -> &'static str {
            "dummy"
        }
        fn declaration(&self) -> ToolDeclaration {
            ToolDeclaration {
                name: "dummy".to_string(),
                description: "dummy".to_string(),
                parameters: json!({ "type": "object", "properties": {} }),
            }
        }
        fn execute<'a>(&'a self, _args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
            let fail = self.fail;
            Box::pin(async move {
                if fail {
                    ToolOutcome::err("boom")
                } else {
                    ToolOutcome::ok(json!({ "ok": true }))
                }
            })
        }
    }

    #[test]
    fn normalize_and_filler_stripping_handle_vietnamese() {
        assert_eq!(normalize_label("Cài đặt"), "cai dat");
        assert_eq!(normalize_label("Đăng nhập / Đăng ký"), "dang nhap dang ky");
        assert_eq!(normalize_label("Wi-Fi: Bật (OK)"), "wi fi bat ok");
        assert_eq!(
            strip_ui_filler_words(&normalize_label("nút Cài đặt")),
            "cai dat"
        );
        assert_eq!(
            strip_ui_filler_words(&normalize_label("Wi-Fi switch")),
            "wi fi"
        );
        assert_eq!(
            strip_ui_filler_words(&normalize_label("biểu tượng Tìm kiếm")),
            "tim kiem"
        );
        assert_eq!(
            strip_ui_filler_words(&normalize_label("button")),
            "button"
        );
    }

    #[test]
    fn match_high_confidence_covers_segments_duplicates_and_short_queries() {
        let nodes = vec![
            node(10, Some("Wi-Fi - Đã kết nối"), None, Some("com.android.settings:id/wifi_row"), true),
            node(11, Some("Đăng nhập"), None, None, true),
            node(12, Some("Lưu"), None, None, true),
            node(13, Some("Lưu"), None, None, true),
            node(14, Some("ABC Extra"), None, None, true),
        ];

        // Compose merged row segment exact match
        match match_high_confidence_node(&nodes, "Wi-Fi switch") {
            HighConfidenceMatch::Unique(n) => assert_eq!(n.id, 10),
            other => panic!("expected unique node 10, got {other:?}"),
        }
        // Vietnamese diacritic-insensitive match
        match match_high_confidence_node(&nodes, "nút dang nhap") {
            HighConfidenceMatch::Unique(n) => assert_eq!(n.id, 11),
            other => panic!("expected unique node 11, got {other:?}"),
        }
        // Resource ID suffix exact match
        match match_high_confidence_node(&nodes, "wifi_row") {
            HighConfidenceMatch::Unique(n) => assert_eq!(n.id, 10),
            other => panic!("expected unique node 10, got {other:?}"),
        }
        // Duplicate interactive nodes -> Ambiguous
        assert_eq!(
            match_high_confidence_node(&nodes, "Lưu"),
            HighConfidenceMatch::Ambiguous
        );
        // Short 2-char query does not false-match via prefix tier
        assert_eq!(
            match_high_confidence_node(&nodes, "ab"),
            HighConfidenceMatch::None
        );
        // 3-char whole-word prefix match succeeds
        match match_high_confidence_node(&nodes, "abc") {
            HighConfidenceMatch::Unique(n) => assert_eq!(n.id, 14),
            other => panic!("expected unique node 14, got {other:?}"),
        }
    }

    #[test]
    fn compact_ui_tree_preserves_ids_omits_bounds_and_prioritizes_interactive() {
        let mut nodes = Vec::new();
        for i in 1..=20u32 {
            nodes.push(node(i, Some(&format!("Label {i}")), None, None, false));
        }
        nodes.push(node(99, Some("Wi-Fi"), None, Some("android:id/switch_widget"), true));

        let tree = UiTreeSnapshot {
            snapshot_id: 7,
            package_name: Some("com.android.settings".to_string()),
            window_count: 1,
            total_nodes: nodes.len(),
            truncated: false,
            nodes,
        };

        let compact = compact_ui_tree_json(&tree);
        assert_eq!(compact["snapshot_id"], 7);
        assert_eq!(compact["interactive_count"], 1);
        assert_eq!(compact["suggest_vlm_fallback"], false);
        assert_eq!(compact["truncated"], true);

        let arr = compact["nodes"].as_array().unwrap();
        assert_eq!(arr.len(), COMPACT_NON_INTERACTIVE_CAP + 1);
        let switch_node = arr.iter().find(|n| n["id"] == 99).unwrap();
        assert_eq!(switch_node["res"], "switch_widget");
        assert!(switch_node.get("bounds").is_none());
        assert!(switch_node.get("enabled").is_none());
    }

    #[test]
    fn freshness_tracks_record_expiry_and_invalidate() {
        let tree = UiTreeSnapshot {
            snapshot_id: 42,
            package_name: None,
            window_count: 1,
            total_nodes: 0,
            truncated: false,
            nodes: vec![],
        };
        let fresh = UiTreeFreshness::new(Duration::from_secs(10));
        assert!(!fresh.is_fresh());
        fresh.record(&tree);
        assert!(fresh.is_fresh());
        assert_eq!(fresh.snapshot_id(), Some(42));
        fresh.invalidate();
        assert!(!fresh.is_fresh());

        let expired = UiTreeFreshness::new(Duration::ZERO);
        expired.record(&tree);
        assert!(!expired.is_fresh());
    }

    #[tokio::test]
    async fn grounder_skips_vlm_on_unique_match_and_falls_back_otherwise() {
        let snap = ScreenSnapshot {
            mime_type: "image/jpeg",
            data: vec![0xFF, 0xD8, 0xFF].into(),
            width: 100,
            height: 200,
            source_width: 100,
            source_height: 200,
        };
        let port = Arc::new(StubDevicePort::with_tree(UiTreeSnapshot {
            snapshot_id: 3,
            package_name: Some("com.example".to_string()),
            window_count: 1,
            total_nodes: 2,
            truncated: false,
            nodes: vec![
                node(5, Some("Cài đặt"), None, None, true),
                node(6, Some("Hủy"), None, None, true),
                node(7, Some("Hủy"), None, None, true),
            ],
        }));
        let vlm = Arc::new(CountingVlm {
            calls: AtomicUsize::new(0),
        });
        let freshness = Arc::new(UiTreeFreshness::default());
        let grounder = UiTreeFirstGrounder::new(
            Arc::clone(&port) as Arc<dyn DeviceControlPort>,
            Some(Arc::clone(&vlm) as Arc<dyn ScreenGrounder>),
            Arc::clone(&freshness),
        );

        let hit = grounder.locate("cai dat", None, &snap).await.unwrap();
        assert!(hit.found);
        assert_eq!(vlm.calls.load(Ordering::SeqCst), 0);
        assert!(hit.reason.unwrap().starts_with("ui_tree_match:"));
        assert_eq!(freshness.snapshot_id(), Some(3));

        // Ambiguous falls back to VLM
        let amb = grounder.locate("Hủy", None, &snap).await.unwrap();
        assert!(amb.found);
        assert_eq!(vlm.calls.load(Ordering::SeqCst), 1);

        // Miss falls back to VLM
        let miss = grounder.locate("red star icon", None, &snap).await.unwrap();
        assert!(miss.found);
        assert_eq!(vlm.calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn grounder_without_vlm_matches_unique_node_and_returns_not_found_on_miss() {
        let snap = ScreenSnapshot {
            mime_type: "image/jpeg",
            data: vec![0xFF, 0xD8, 0xFF].into(),
            width: 100,
            height: 200,
            source_width: 100,
            source_height: 200,
        };
        let port = Arc::new(StubDevicePort::with_tree(UiTreeSnapshot {
            snapshot_id: 9,
            package_name: Some("com.example".to_string()),
            window_count: 1,
            total_nodes: 3,
            truncated: false,
            nodes: vec![
                node(5, Some("Tìm kiếm"), None, None, true),
                node(6, Some("Hủy"), None, None, true),
                node(7, Some("Hủy"), None, None, true),
            ],
        }));
        let freshness = Arc::new(UiTreeFreshness::default());
        let grounder = UiTreeFirstGrounder::new(port, None, Arc::clone(&freshness));

        let hit = grounder.locate("tim kiem", None, &snap).await.unwrap();
        assert!(hit.found);
        assert!(hit.point.is_some());
        assert!(hit.reason.unwrap().starts_with("ui_tree_match:"));
        assert_eq!(freshness.snapshot_id(), Some(9));

        let amb = grounder.locate("Hủy", None, &snap).await.unwrap();
        assert!(!amb.found);
        assert!(amb.point.is_none());
        assert!(amb.reason.unwrap().contains("no unique UI tree node matched"));

        let miss = grounder.locate("red star icon", None, &snap).await.unwrap();
        assert!(!miss.found);
        assert!(miss.point.is_none());
        assert!(miss.reason.unwrap().contains("device_control(inspect_ui/click_node)"));
    }

    #[tokio::test]
    async fn post_action_decorator_attaches_tree_only_on_success() {
        let port = Arc::new(StubDevicePort::with_tree(UiTreeSnapshot {
            snapshot_id: 12,
            package_name: None,
            window_count: 1,
            total_nodes: 1,
            truncated: false,
            nodes: vec![node(1, Some("OK"), None, None, true)],
        }));
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        let freshness = Arc::new(UiTreeFreshness::default());

        let ok_tool = PostActionUiTreeTool::new(
            DummyTool { fail: false },
            Arc::clone(&port) as Arc<dyn DeviceControlPort>,
            Arc::clone(&lock),
            Arc::clone(&freshness),
        );
        let ok_res = ok_tool.execute(&json!({})).await;
        assert!(!ok_res.failed);
        assert_eq!(ok_res.response["ui_tree"]["snapshot_id"], 12);
        assert_eq!(freshness.snapshot_id(), Some(12));

        let err_tool = PostActionUiTreeTool::new(
            DummyTool { fail: true },
            port,
            lock,
            freshness,
        );
        let err_res = err_tool.execute(&json!({})).await;
        assert!(err_res.failed);
        assert!(err_res.response.get("ui_tree").is_none());
    }
}
