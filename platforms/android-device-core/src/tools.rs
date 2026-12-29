//! Shared Android tool registry builder used by both voice-control and prompt-control bridges.

use std::sync::Arc;

use agent_core::ToolRegistry;
use agent_tools::{
    CommonToolsConfig, DragScreenTool, GroundingPlatformHint, LlmScreenGrounder, ScreenGrounder,
    ScrollScreenTool, TypeTextTool, register_common_tools,
};
use anyhow::{Context, Result, bail};
use llm_client::{LlmClient, LlmClientConfig};

use crate::android_click_screen::AndroidClickScreenTool;
use crate::device_control::DeviceControlTool;
use crate::ports::AndroidPorts;
use crate::ui_tree_first::{PostActionUiTreeTool, UiTreeFirstGrounder, UiTreeFreshness};

pub fn build_android_tool_registry(
    tools_cfg: &CommonToolsConfig,
    device_control_enabled: bool,
    grounding_cfg: Option<&LlmClientConfig>,
    android_ports: &AndroidPorts,
) -> Result<ToolRegistry> {
    let mut registry = ToolRegistry::new();
    let input_lock = Arc::new(tokio::sync::Mutex::new(()));
    let ui_freshness = Arc::new(UiTreeFreshness::default());

    // Register device_control FIRST so UI-tree tools always appear ahead of visual fallback tools.
    if device_control_enabled {
        let mut tool = DeviceControlTool::with_exec_lock(
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
        )
        .with_ui_freshness(Arc::clone(&ui_freshness))
        .with_post_action_frame_spec(tools_cfg.post_action_frame);
        if let Some(snapshot) = android_ports.common.snapshot.clone() {
            tool = tool.with_snapshot(snapshot);
        }
        registry.register(tool)?;
    }

    // Register non-pointer common tools; Android registers custom UI-tree-first type/pointer tools below.
    let mut non_pointer_cfg = tools_cfg.clone();
    non_pointer_cfg.enabled_tools.type_text = false;
    non_pointer_cfg.enabled_tools.click_screen = false;
    non_pointer_cfg.enabled_tools.scroll_screen = false;
    non_pointer_cfg.enabled_tools.drag_screen = false;
    register_common_tools(
        &mut registry,
        &input_lock,
        &non_pointer_cfg,
        &android_ports.common,
    )?;

    let vlm_grounder: Option<Arc<dyn ScreenGrounder>> = if tools_cfg.enabled_tools.click_screen
        || tools_cfg.enabled_tools.drag_screen
        || tools_cfg.enabled_tools.type_text
    {
        match grounding_cfg {
            Some(cfg) => {
                let client =
                    LlmClient::new(cfg).context("failed to initialize mobile LLM grounder")?;
                let grounder = LlmScreenGrounder::new(client, GroundingPlatformHint::Mobile);
                Some(Arc::new(grounder) as Arc<dyn ScreenGrounder>)
            }
            None => {
                tracing::info!(
                    "Skipping visual pointer tools (click_screen/drag_screen) because mobile grounding is not configured"
                );
                None
            }
        }
    } else {
        None
    };

    if tools_cfg.enabled_tools.type_text {
        let Some(typer) = android_ports.common.typer.clone() else {
            bail!("type_text tool requires a TextTyper port");
        };
        let mut type_tool = TypeTextTool::with_exec_lock(typer, Arc::clone(&input_lock))
            .with_paste_shortcut_hints(false)
            .with_post_action_frame_spec(tools_cfg.post_action_frame);
        if let Some(snapshot) = android_ports.common.snapshot.clone() {
            type_tool = type_tool.with_snapshot(snapshot);
        }
        if let (Some(_snapshot), Some(pointer)) = (
            android_ports.common.snapshot.as_ref(),
            android_ports.common.pointer.clone(),
        ) && (device_control_enabled || vlm_grounder.is_some())
        {
            let grounder: Arc<dyn ScreenGrounder> = if device_control_enabled {
                Arc::new(UiTreeFirstGrounder::new(
                    Arc::clone(&android_ports.device_control),
                    vlm_grounder.clone(),
                    Arc::clone(&ui_freshness),
                ))
            } else {
                vlm_grounder
                    .clone()
                    .expect("vlm_grounder is Some when device_control_enabled is false")
            };
            type_tool = type_tool.with_focus_targeting(grounder, pointer);
        }
        if device_control_enabled {
            registry.register(PostActionUiTreeTool::new(
                type_tool,
                Arc::clone(&android_ports.device_control),
                Arc::clone(&input_lock),
                Arc::clone(&ui_freshness),
            ))?;
        } else {
            registry.register(type_tool)?;
        }
    }

    if tools_cfg.enabled_tools.scroll_screen {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("scroll_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("scroll_screen tool requires a PointerPort");
        };
        let scroll =
            ScrollScreenTool::with_exec_lock(None, snapshot, pointer, Arc::clone(&input_lock))
                .with_post_action_frame_spec(tools_cfg.post_action_frame);
        registry.register(PostActionUiTreeTool::new(
            scroll,
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
            Arc::clone(&ui_freshness),
        ))?;
    }

    if tools_cfg.enabled_tools.click_screen
        && let Some(grounder) = vlm_grounder.clone()
    {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("click_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("click_screen tool requires a PointerPort");
        };
        registry.register(
            AndroidClickScreenTool::with_exec_lock(
                Arc::clone(&android_ports.device_control),
                grounder,
                snapshot,
                pointer,
                Arc::clone(&input_lock),
                Arc::clone(&ui_freshness),
                device_control_enabled,
            )
            .with_post_action_frame_spec(tools_cfg.post_action_frame),
        )?;
    }

    if tools_cfg.enabled_tools.drag_screen
        && let Some(grounder) = vlm_grounder
    {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("drag_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("drag_screen tool requires a PointerPort");
        };
        let hybrid_grounder = Arc::new(UiTreeFirstGrounder::new(
            Arc::clone(&android_ports.device_control),
            Some(grounder),
            Arc::clone(&ui_freshness),
        ));
        let drag = DragScreenTool::with_exec_lock(
            hybrid_grounder,
            snapshot,
            pointer,
            Arc::clone(&input_lock),
        )
        .with_post_action_frame_spec(tools_cfg.post_action_frame);
        registry.register(PostActionUiTreeTool::new(
            drag,
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
            Arc::clone(&ui_freshness),
        ))?;
    }

    tracing::info!(tools = ?registry.names(), "Registered Android agent tools");
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use agent_tools::CommonToolEnableConfig;
    use llm_client::{DEFAULT_GROUNDING_TIMEOUT, LlmProvider};

    use super::*;
    use crate::host::AndroidDeviceHost;
    use crate::ports::{build_platform_ports, test_support::MockHost};

    #[test]
    fn android_tool_registry_orders_ui_tree_first_and_gates_vlm_schemas() {
        let host = Arc::new(MockHost::new()) as Arc<dyn AndroidDeviceHost>;
        let grounding_cfg = LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "test-grounder".to_string(),
            api_key: None,
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };

        let tools_cfg = CommonToolsConfig {
            tavily_api_key: Some("tvly-test".to_string()),
            vlm: None,
            enabled_tools: CommonToolEnableConfig::default(),
            include_desktop_paste_hints: false,
            ..Default::default()
        };
        let ports_vlm = build_platform_ports(Arc::clone(&host));
        let reg_vlm =
            build_android_tool_registry(&tools_cfg, true, Some(&grounding_cfg), &ports_vlm)
                .unwrap();
        let names = reg_vlm.names();
        assert_eq!(names.first().copied(), Some("device_control"));
        assert!(names.contains(&"click_screen"));
        assert!(names.contains(&"scroll_screen"));
        assert!(names.contains(&"drag_screen"));

        let decls = reg_vlm.declarations();
        let scroll_decl = decls.iter().find(|d| d.name == "scroll_screen").unwrap();
        let scroll_props = scroll_decl.parameters["properties"].as_object().unwrap();
        assert!(!scroll_props.contains_key("target"));
        assert!(!scroll_props.contains_key("context"));

        let click_decl = decls.iter().find(|d| d.name == "click_screen").unwrap();
        assert!(click_decl.description.contains("SLOW VISUAL FALLBACK ONLY"));
        let click_props = click_decl.parameters["properties"].as_object().unwrap();
        assert!(click_props.contains_key("force_vlm"));
        assert!(click_props.contains_key("long_press"));
        assert!(click_props.contains_key("double_tap"));
        assert!(!click_props.contains_key("button"));

        // With mobile grounding not configured
        let ports_no_vlm = build_platform_ports(Arc::clone(&host));
        let reg_no_vlm =
            build_android_tool_registry(&tools_cfg, true, None, &ports_no_vlm).unwrap();
        assert_eq!(reg_no_vlm.names().first().copied(), Some("device_control"));
        assert!(!reg_no_vlm.contains("click_screen"));
        assert!(!reg_no_vlm.contains("drag_screen"));
        assert!(reg_no_vlm.contains("scroll_screen"));

        // With grounding configured but pointer tools disabled
        let tools_cfg_disabled_ptr = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                click_screen: false,
                drag_screen: false,
                ..CommonToolEnableConfig::default()
            },
            ..tools_cfg
        };
        let ports_disabled_ptr = build_platform_ports(host);
        let reg_disabled_ptr = build_android_tool_registry(
            &tools_cfg_disabled_ptr,
            true,
            Some(&grounding_cfg),
            &ports_disabled_ptr,
        )
        .unwrap();
        assert!(!reg_disabled_ptr.contains("click_screen"));
        assert!(!reg_disabled_ptr.contains("drag_screen"));
        assert!(reg_disabled_ptr.contains("scroll_screen"));
    }

    #[test]
    fn android_tool_registry_requires_tavily_key_and_always_registers_wait() {
        let host = Arc::new(MockHost::new()) as Arc<dyn AndroidDeviceHost>;
        let ports = build_platform_ports(host);

        let tools_cfg = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                web_search: true,
                type_text: false,
                clipboard: false,
                click_screen: false,
                scroll_screen: false,
                drag_screen: false,
                system_control: false,
            },
            tavily_api_key: None,
            ..Default::default()
        };
        let err = build_android_tool_registry(&tools_cfg, false, None, &ports).unwrap_err();
        assert!(
            err.to_string()
                .contains("web_search tool is enabled but tavily_api_key is missing")
        );

        let all_disabled_cfg = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                web_search: false,
                type_text: false,
                clipboard: false,
                click_screen: false,
                scroll_screen: false,
                drag_screen: false,
                system_control: false,
            },
            tavily_api_key: None,
            ..Default::default()
        };
        let reg = build_android_tool_registry(&all_disabled_cfg, false, None, &ports).unwrap();
        assert_eq!(reg.names(), vec![agent_tools::WAIT_TOOL_NAME]);
    }

    #[tokio::test]
    async fn android_type_text_schema_and_post_action_ui_tree() {
        let host = Arc::new(MockHost::new()) as Arc<dyn AndroidDeviceHost>;
        let ports = build_platform_ports(Arc::clone(&host));
        let cfg = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                web_search: false,
                type_text: true,
                clipboard: false,
                click_screen: false,
                scroll_screen: false,
                drag_screen: false,
                system_control: false,
            },
            include_desktop_paste_hints: false,
            ..Default::default()
        };

        // device_control_enabled = true, grounding_cfg = None -> exposes target/context, omits desktop args, attaches ui_tree
        let reg = build_android_tool_registry(&cfg, true, None, &ports).unwrap();
        let type_decl = reg
            .declarations()
            .into_iter()
            .find(|d| d.name == agent_tools::TYPE_TEXT_TOOL_NAME)
            .unwrap();
        let props = type_decl.parameters["properties"].as_object().unwrap();
        assert!(props.contains_key("text"));
        assert!(props.contains_key("target"));
        assert!(props.contains_key("context"));
        assert!(!props.contains_key("paste_shortcut"));
        assert!(!props.contains_key("overwrite"));
        assert!(!props.contains_key("submit"));

        let res = reg
            .execute(
                agent_tools::TYPE_TEXT_TOOL_NAME,
                &serde_json::json!({ "text": "hello" }),
            )
            .await;
        assert!(!res.failed);
        assert!(res.response.get("paste_shortcut").is_none());
        assert_eq!(res.response["ui_tree"]["snapshot_id"], 1);

        // device_control_enabled = false, grounding_cfg = None -> omits target/context and ui_tree
        let reg_no_dc = build_android_tool_registry(&cfg, false, None, &ports).unwrap();
        let decl_no_dc = reg_no_dc
            .declarations()
            .into_iter()
            .find(|d| d.name == agent_tools::TYPE_TEXT_TOOL_NAME)
            .unwrap();
        let props_no_dc = decl_no_dc.parameters["properties"].as_object().unwrap();
        assert!(props_no_dc.contains_key("text"));
        assert!(!props_no_dc.contains_key("target"));
        assert!(!props_no_dc.contains_key("context"));
        assert!(!props_no_dc.contains_key("paste_shortcut"));
        assert!(!props_no_dc.contains_key("overwrite"));
        assert!(!props_no_dc.contains_key("submit"));

        let res_no_dc = reg_no_dc
            .execute(
                agent_tools::TYPE_TEXT_TOOL_NAME,
                &serde_json::json!({ "text": "hello" }),
            )
            .await;
        assert!(!res_no_dc.failed);
        assert!(res_no_dc.response.get("paste_shortcut").is_none());
        assert!(res_no_dc.response.get("ui_tree").is_none());
    }
}
