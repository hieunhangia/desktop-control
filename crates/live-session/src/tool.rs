pub use agent_core::tool::*;

use gemini_live::protocol::{
    FunctionBehavior, FunctionCall, FunctionDeclaration, FunctionResponseScheduling,
    SessionFunctionDeclaration, ThinkingLevel,
};

fn to_function_declaration(decl: ToolDeclaration) -> FunctionDeclaration {
    FunctionDeclaration {
        name: decl.name,
        description: decl.description,
        parameters: decl.parameters,
    }
}

fn to_function_behavior(behavior: ToolBehavior) -> FunctionBehavior {
    match behavior {
        ToolBehavior::Blocking => FunctionBehavior::Blocking,
        ToolBehavior::NonBlocking => FunctionBehavior::NonBlocking,
    }
}

fn to_function_response_scheduling(
    scheduling: ToolResponseScheduling,
) -> FunctionResponseScheduling {
    match scheduling {
        ToolResponseScheduling::Silent => FunctionResponseScheduling::Silent,
        ToolResponseScheduling::WhenIdle => FunctionResponseScheduling::WhenIdle,
    }
}

/// Gemini Live protocol adapters for transport-agnostic [`ToolRegistry`].
pub trait LiveToolRegistryExt {
    fn declarations_for(
        &self,
        thinking_level: Option<ThinkingLevel>,
    ) -> Vec<SessionFunctionDeclaration>;

    /// Resolve the execution behavior for a tool given the session's thinking level.
    fn resolve_behavior(
        &self,
        name: &str,
        thinking_level: Option<ThinkingLevel>,
    ) -> FunctionBehavior;

    /// Determine response scheduling for a tool call based on thinking level and resolved behavior.
    fn resolve_scheduling(
        &self,
        name: &str,
        thinking_level: Option<ThinkingLevel>,
    ) -> Option<FunctionResponseScheduling>;

    /// Dispatch a Gemini Live [`FunctionCall`] to the registered tool.
    fn execute_function_call<'a>(&'a self, call: &'a FunctionCall) -> BoxFuture<'a, ToolOutcome>;
}

impl LiveToolRegistryExt for ToolRegistry {
    fn declarations_for(
        &self,
        thinking_level: Option<ThinkingLevel>,
    ) -> Vec<SessionFunctionDeclaration> {
        let force_non_blocking =
            thinking_level.is_some_and(ThinkingLevel::is_background_thinking);
        self.iter()
            .map(|t| SessionFunctionDeclaration {
                declaration: to_function_declaration(t.declaration()),
                behavior: if force_non_blocking {
                    FunctionBehavior::NonBlocking
                } else {
                    to_function_behavior(t.preferred_behavior())
                },
            })
            .collect()
    }

    fn resolve_behavior(
        &self,
        name: &str,
        thinking_level: Option<ThinkingLevel>,
    ) -> FunctionBehavior {
        if thinking_level.is_some_and(ThinkingLevel::is_background_thinking) {
            return FunctionBehavior::NonBlocking;
        }
        to_function_behavior(self.preferred_behavior(name))
    }

    fn resolve_scheduling(
        &self,
        name: &str,
        thinking_level: Option<ThinkingLevel>,
    ) -> Option<FunctionResponseScheduling> {
        if thinking_level.is_some_and(ThinkingLevel::is_background_thinking) {
            return None;
        }
        if self.resolve_behavior(name, thinking_level) == FunctionBehavior::Blocking {
            return None;
        }
        self.response_scheduling(name)
            .map(to_function_response_scheduling)
    }

    fn execute_function_call<'a>(&'a self, call: &'a FunctionCall) -> BoxFuture<'a, ToolOutcome> {
        Box::pin(async move { self.execute(&call.name, &call.args).await })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    struct DummyTool {
        name: &'static str,
        busy: &'static str,
        err_notice: &'static str,
        scheduling: ToolResponseScheduling,
        instruction: Option<&'static str>,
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
            Box::pin(async move { ToolOutcome::ok(json!({ "echo": args })) })
        }
    }

    #[test]
    fn declarations_and_resolve_behavior_and_scheduling() {
        let mut reg = ToolRegistry::new();
        reg.register(DummyTool {
            name: "silent",
            busy: "Custom busy",
            err_notice: "Custom err",
            scheduling: ToolResponseScheduling::Silent,
            instruction: Some("inst-silent"),
        })
        .unwrap();
        reg.register(DummyTool {
            name: "default_sched",
            busy: DEFAULT_TOOL_BUSY_STATUS_TEXT,
            err_notice: DEFAULT_TOOL_ERROR_NOTICE_TEXT,
            scheduling: ToolResponseScheduling::WhenIdle,
            instruction: None,
        })
        .unwrap();

        let decls_fast = reg.declarations_for(None);
        assert_eq!(decls_fast.len(), 2);
        assert_eq!(decls_fast[0].behavior, FunctionBehavior::NonBlocking);
        assert_eq!(decls_fast[1].behavior, FunctionBehavior::Blocking);
        let decls_low = reg.declarations_for(Some(ThinkingLevel::Low));
        assert_eq!(decls_low[0].behavior, FunctionBehavior::NonBlocking);
        assert_eq!(decls_low[1].behavior, FunctionBehavior::NonBlocking);

        assert_eq!(
            reg.resolve_behavior("silent", None),
            FunctionBehavior::NonBlocking
        );
        assert_eq!(
            reg.resolve_scheduling("silent", None),
            Some(FunctionResponseScheduling::Silent)
        );
        assert_eq!(
            reg.resolve_scheduling("silent", Some(ThinkingLevel::Minimal)),
            Some(FunctionResponseScheduling::Silent)
        );
        assert_eq!(
            reg.resolve_behavior("silent", Some(ThinkingLevel::Low)),
            FunctionBehavior::NonBlocking
        );
        assert_eq!(
            reg.resolve_scheduling("silent", Some(ThinkingLevel::Low)),
            None
        );
        assert_eq!(
            reg.resolve_scheduling("silent", Some(ThinkingLevel::Medium)),
            None
        );
        assert_eq!(
            reg.resolve_scheduling("silent", Some(ThinkingLevel::High)),
            None
        );

        assert_eq!(
            reg.resolve_behavior("default_sched", None),
            FunctionBehavior::Blocking
        );
        assert_eq!(reg.resolve_scheduling("default_sched", None), None);
        assert_eq!(
            reg.resolve_behavior("default_sched", Some(ThinkingLevel::Minimal)),
            FunctionBehavior::Blocking
        );
        assert_eq!(
            reg.resolve_scheduling("default_sched", Some(ThinkingLevel::Minimal)),
            None
        );
        assert_eq!(
            reg.resolve_behavior("default_sched", Some(ThinkingLevel::Low)),
            FunctionBehavior::NonBlocking
        );
        assert_eq!(
            reg.resolve_scheduling("default_sched", Some(ThinkingLevel::Low)),
            None
        );
        assert_eq!(reg.resolve_scheduling("unknown", None), None);
    }

    #[tokio::test]
    async fn execute_function_call_registered_and_unknown() {
        let mut reg = ToolRegistry::new();
        reg.register(DummyTool {
            name: "ping",
            busy: DEFAULT_TOOL_BUSY_STATUS_TEXT,
            err_notice: DEFAULT_TOOL_ERROR_NOTICE_TEXT,
            scheduling: ToolResponseScheduling::WhenIdle,
            instruction: None,
        })
        .unwrap();

        let ok = reg
            .execute_function_call(&FunctionCall {
                id: Some("1".to_string()),
                name: "ping".to_string(),
                args: json!({ "x": 42 }),
            })
            .await;
        assert!(!ok.failed);
        assert_eq!(ok.response, json!({ "echo": { "x": 42 } }));

        let unknown = reg
            .execute_function_call(&FunctionCall {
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
    }
}
