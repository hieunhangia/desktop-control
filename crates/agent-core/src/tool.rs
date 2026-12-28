use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const DEFAULT_TOOL_BUSY_STATUS_TEXT: &str = "Đang xử lý yêu cầu...";
pub const DEFAULT_TOOL_ERROR_NOTICE_TEXT: &str =
    "Lúc này chưa thực hiện được thao tác này, trợ lý vẫn sẽ trả lời bạn.";
pub const DEFAULT_TOOL_EXECUTION_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ToolDeclaration {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: Option<String>,
    pub name: String,
    pub args: Value,
}

#[derive(Serialize, Deserialize, Copy, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolResponseScheduling {
    Silent,
    WhenIdle,
}

#[derive(Serialize, Deserialize, Copy, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolBehavior {
    Blocking,
    NonBlocking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolVisualFrame {
    pub mime_type: &'static str,
    pub data: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ToolObservation {
    pub mutates_ui: bool,
    pub screen_changed: Option<bool>,
    pub screen_fingerprint: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub response: Value,
    pub failed: bool,
    pub post_action_frame: Option<ToolVisualFrame>,
    pub observation: Option<ToolObservation>,
}

impl ToolOutcome {
    /// Construct a successful tool outcome with the given JSON response payload.
    pub fn ok(response: Value) -> Self {
        Self {
            response,
            failed: false,
            post_action_frame: None,
            observation: None,
        }
    }

    /// Construct a failed tool outcome carrying an error message.
    pub fn err(message: impl Into<String>) -> Self {
        Self {
            response: json!({ "error": message.into() }),
            failed: true,
            post_action_frame: None,
            observation: None,
        }
    }

    /// Attach a post-action visual frame to be sent before the tool response.
    pub fn with_post_action_frame(mut self, mime_type: &'static str, data: Bytes) -> Self {
        self.post_action_frame = Some(ToolVisualFrame { mime_type, data });
        self
    }

    /// Attach a structured UI observation for loop and stagnation guardrails.
    pub fn with_observation(mut self, observation: ToolObservation) -> Self {
        self.observation = Some(observation);
        self
    }
}

pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn declaration(&self) -> ToolDeclaration;

    fn system_instruction(&self) -> Option<&str> {
        None
    }

    fn busy_status_text(&self) -> &str {
        DEFAULT_TOOL_BUSY_STATUS_TEXT
    }

    fn error_notice_text(&self) -> &str {
        DEFAULT_TOOL_ERROR_NOTICE_TEXT
    }

    fn response_scheduling(&self) -> ToolResponseScheduling {
        ToolResponseScheduling::WhenIdle
    }

    fn preferred_behavior(&self) -> ToolBehavior {
        if self.response_scheduling() == ToolResponseScheduling::Silent {
            ToolBehavior::NonBlocking
        } else {
            ToolBehavior::Blocking
        }
    }

    fn reports_busy_activity(&self) -> bool {
        true
    }

    fn counts_toward_budget(&self) -> bool {
        self.reports_busy_activity()
    }

    fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome>;
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    ordered: Vec<Arc<dyn Tool>>,
    by_name: HashMap<&'static str, Arc<dyn Tool>>,
}

impl fmt::Debug for ToolRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolRegistry")
            .field("tools", &self.names())
            .finish()
    }
}

impl ToolRegistry {
    /// Create an empty tool registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a concrete tool implementation, rejecting blank or duplicate names.
    pub fn register<T: Tool + 'static>(&mut self, tool: T) -> Result<()> {
        let tool: Arc<dyn Tool> = Arc::new(tool);
        let name = tool.name();
        if name.trim().is_empty() {
            bail!("tool name must not be empty");
        }
        if self.by_name.contains_key(name) {
            bail!("duplicate tool registration for '{name}'");
        }
        self.ordered.push(Arc::clone(&tool));
        self.by_name.insert(name, tool);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.ordered.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ordered.len()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.ordered.iter().map(|t| t.name()).collect()
    }

    pub fn declarations(&self) -> Vec<ToolDeclaration> {
        self.ordered.iter().map(|t| t.declaration()).collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Tool>> {
        self.ordered.iter()
    }

    pub fn system_instructions(&self) -> Vec<&str> {
        self.ordered
            .iter()
            .filter_map(|t| t.system_instruction().filter(|s| !s.trim().is_empty()))
            .collect()
    }

    pub fn busy_status_text(&self, name: &str) -> &str {
        self.by_name
            .get(name)
            .map_or(DEFAULT_TOOL_BUSY_STATUS_TEXT, |t| t.busy_status_text())
    }

    pub fn error_notice_text(&self, name: &str) -> &str {
        self.by_name
            .get(name)
            .map_or(DEFAULT_TOOL_ERROR_NOTICE_TEXT, |t| t.error_notice_text())
    }

    pub fn reports_busy_activity(&self, name: &str) -> bool {
        self.by_name
            .get(name)
            .is_none_or(|t| t.reports_busy_activity())
    }

    pub fn counts_toward_budget(&self, name: &str) -> bool {
        self.by_name
            .get(name)
            .is_none_or(|t| t.counts_toward_budget())
    }

    pub fn preferred_behavior(&self, name: &str) -> ToolBehavior {
        self.by_name
            .get(name)
            .map_or(ToolBehavior::Blocking, |t| t.preferred_behavior())
    }

    pub fn response_scheduling(&self, name: &str) -> Option<ToolResponseScheduling> {
        Some(self.by_name.get(name)?.response_scheduling())
    }

    /// Dispatch a tool execution by name, returning a failed outcome if unknown.
    pub async fn execute(&self, name: &str, args: &Value) -> ToolOutcome {
        let Some(tool) = self.by_name.get(name) else {
            return ToolOutcome::err(format!("Unsupported tool '{name}'"));
        };
        tool.execute(args).await
    }

    /// Dispatch a [`ToolCall`] to the registered tool.
    pub async fn execute_call(&self, call: &ToolCall) -> ToolOutcome {
        self.execute(&call.name, &call.args).await
    }

    /// Execute a tool with an optional timeout (`Duration::ZERO` disables the timeout wrapper).
    pub async fn execute_with_timeout(
        &self,
        name: &str,
        args: &Value,
        timeout: Duration,
    ) -> ToolOutcome {
        if timeout.is_zero() {
            return self.execute(name, args).await;
        }
        match tokio::time::timeout(timeout, self.execute(name, args)).await {
            Ok(outcome) => outcome,
            Err(_) => ToolOutcome::err(format!(
                "Tool '{name}' timed out after {}ms.",
                timeout.as_millis()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyTool {
        name: &'static str,
        busy: &'static str,
        err_notice: &'static str,
        scheduling: ToolResponseScheduling,
        instruction: Option<&'static str>,
        delay: Duration,
    }

    impl DummyTool {
        fn new(
            name: &'static str,
            busy: &'static str,
            err_notice: &'static str,
            scheduling: ToolResponseScheduling,
            instruction: Option<&'static str>,
        ) -> Self {
            Self {
                name,
                busy,
                err_notice,
                scheduling,
                instruction,
                delay: Duration::ZERO,
            }
        }
    }

    impl Tool for DummyTool {
        fn name(&self) -> &'static str {
            self.name
        }

        fn declaration(&self) -> ToolDeclaration {
            ToolDeclaration {
                name: self.name.to_string(),
                description: "dummy".to_string(),
                parameters: json!({ "type": "object", "properties": {} }),
            }
        }

        fn system_instruction(&self) -> Option<&str> {
            self.instruction
        }

        fn busy_status_text(&self) -> &str {
            self.busy
        }

        fn error_notice_text(&self) -> &str {
            self.err_notice
        }

        fn response_scheduling(&self) -> ToolResponseScheduling {
            self.scheduling
        }

        fn execute<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, ToolOutcome> {
            let delay = self.delay;
            Box::pin(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                ToolOutcome::ok(json!({ "echo": args }))
            })
        }
    }

    #[test]
    fn registration_order_and_blank_or_duplicate_rejection() {
        let mut reg = ToolRegistry::new();
        assert!(
            reg.register(DummyTool::new(
                "   ",
                "b",
                "e",
                ToolResponseScheduling::WhenIdle,
                None,
            ))
            .is_err()
        );

        reg.register(DummyTool::new(
            "alpha",
            "busy-alpha",
            "err-alpha",
            ToolResponseScheduling::Silent,
            Some("inst-alpha"),
        ))
        .unwrap();

        reg.register(DummyTool::new(
            "beta",
            "busy-beta",
            "err-beta",
            ToolResponseScheduling::WhenIdle,
            Some("   "),
        ))
        .unwrap();

        assert!(
            reg.register(DummyTool::new(
                "alpha",
                "b",
                "e",
                ToolResponseScheduling::WhenIdle,
                None,
            ))
            .is_err()
        );

        assert_eq!(reg.names(), vec!["alpha", "beta"]);
        assert_eq!(reg.iter().count(), 2);
        let decls = reg.declarations();
        assert_eq!(decls.len(), 2);
        assert_eq!(decls[0].name, "alpha");
        assert_eq!(decls[1].name, "beta");
        assert_eq!(reg.preferred_behavior("alpha"), ToolBehavior::NonBlocking);
        assert_eq!(reg.preferred_behavior("beta"), ToolBehavior::Blocking);
        assert_eq!(
            reg.response_scheduling("alpha"),
            Some(ToolResponseScheduling::Silent)
        );
        assert_eq!(
            reg.response_scheduling("beta"),
            Some(ToolResponseScheduling::WhenIdle)
        );
        assert_eq!(reg.response_scheduling("missing"), None);
        assert_eq!(reg.system_instructions(), vec!["inst-alpha"]);
    }

    #[tokio::test]
    async fn execute_registered_unknown_and_timeout() {
        let mut reg = ToolRegistry::new();
        reg.register(DummyTool::new(
            "ping",
            DEFAULT_TOOL_BUSY_STATUS_TEXT,
            DEFAULT_TOOL_ERROR_NOTICE_TEXT,
            ToolResponseScheduling::WhenIdle,
            None,
        ))
        .unwrap();
        reg.register(DummyTool {
            delay: Duration::from_millis(200),
            ..DummyTool::new(
                "slow",
                DEFAULT_TOOL_BUSY_STATUS_TEXT,
                DEFAULT_TOOL_ERROR_NOTICE_TEXT,
                ToolResponseScheduling::WhenIdle,
                None,
            )
        })
        .unwrap();

        let ok = reg
            .execute_call(&ToolCall {
                id: Some("1".to_string()),
                name: "ping".to_string(),
                args: json!({ "x": 42 }),
            })
            .await;
        assert!(!ok.failed);
        assert_eq!(ok.response, json!({ "echo": { "x": 42 } }));

        let unknown = reg
            .execute_call(&ToolCall {
                id: Some("2".to_string()),
                name: "missing_tool".to_string(),
                args: json!({}),
            })
            .await;
        assert!(unknown.failed);
        assert!(
            unknown.response["error"]
                .as_str()
                .unwrap()
                .contains("Unsupported tool 'missing_tool'")
        );

        let no_timeout = reg
            .execute_with_timeout("ping", &json!({ "ok": true }), Duration::ZERO)
            .await;
        assert!(!no_timeout.failed);

        let within_timeout = reg
            .execute_with_timeout("ping", &json!({ "ok": true }), Duration::from_secs(1))
            .await;
        assert!(!within_timeout.failed);

        let timed_out = reg
            .execute_with_timeout("slow", &json!({}), Duration::from_millis(20))
            .await;
        assert!(timed_out.failed);
        assert!(
            timed_out.response["error"]
                .as_str()
                .unwrap()
                .contains("timed out")
        );
    }

    #[test]
    fn status_texts_and_defaults() {
        let mut reg = ToolRegistry::new();
        reg.register(DummyTool::new(
            "silent",
            "Custom busy",
            "Custom err",
            ToolResponseScheduling::Silent,
            None,
        ))
        .unwrap();

        assert_eq!(reg.busy_status_text("silent"), "Custom busy");
        assert_eq!(reg.error_notice_text("silent"), "Custom err");
        assert_eq!(reg.busy_status_text("unknown"), DEFAULT_TOOL_BUSY_STATUS_TEXT);
        assert_eq!(
            reg.error_notice_text("unknown"),
            DEFAULT_TOOL_ERROR_NOTICE_TEXT
        );
        assert_eq!(reg.preferred_behavior("unknown"), ToolBehavior::Blocking);
        assert_eq!(reg.response_scheduling("unknown"), None);
    }
}
