pub mod policy;
pub mod press_hotkey;

use std::sync::Arc;

use agent_core::ToolRegistry;
use agent_tools::{
    CommonToolEnableConfig, CommonToolPorts, CommonToolsConfig, ScreenGrounder,
    register_common_tools,
};
use anyhow::Result;
use platform_ports::ScreenSnapshotPort;

use crate::platform::{DesktopControlPorts, DesktopPlatformIdentity};

pub use policy::DesktopToolPolicy;
pub use press_hotkey::{PRESS_HOTKEY_TOOL_NAME, PressHotkeyTool};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreDesktopToolEnableConfig {
    pub common: CommonToolEnableConfig,
    pub press_hotkey: bool,
}

impl Default for CoreDesktopToolEnableConfig {
    fn default() -> Self {
        Self {
            common: CommonToolEnableConfig::default(),
            press_hotkey: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CoreDesktopToolsConfig {
    pub common: CommonToolsConfig,
    pub press_hotkey: bool,
}

impl Default for CoreDesktopToolsConfig {
    fn default() -> Self {
        Self {
            common: CommonToolsConfig::default(),
            press_hotkey: true,
        }
    }
}

pub struct DesktopToolsBundle {
    pub registry: ToolRegistry,
    pub snapshot_port: Option<Arc<dyn ScreenSnapshotPort>>,
}

/// Build the core desktop `ToolRegistry` and optional shared `ScreenSnapshotPort`.
/// Initializes `DesktopControlPorts` at most once (never opens two portal/EIS sessions).
pub fn build_desktop_tools_bundle(
    identity: DesktopPlatformIdentity,
    config: &CoreDesktopToolsConfig,
    custom_grounder: Option<Arc<dyn ScreenGrounder>>,
    always_init_snapshot: bool,
) -> Result<DesktopToolsBundle> {
    build_desktop_tools_bundle_with(
        config,
        custom_grounder,
        always_init_snapshot,
        || crate::platform::create_control_ports(identity),
        crate::platform::create_system_control,
    )
}

fn build_desktop_tools_bundle_with<FC, FS>(
    config: &CoreDesktopToolsConfig,
    custom_grounder: Option<Arc<dyn ScreenGrounder>>,
    always_init_snapshot: bool,
    create_control: FC,
    create_sys_control: FS,
) -> Result<DesktopToolsBundle>
where
    FC: FnOnce() -> DesktopControlPorts,
    FS: FnOnce() -> Arc<dyn platform_ports::SystemControlPort>,
{
    let common_enabled = &config.common.enabled_tools;
    let has_grounder = custom_grounder.is_some() || config.common.vlm.is_some();
    let needs_control_ports = always_init_snapshot
        || common_enabled.type_text
        || common_enabled.clipboard
        || common_enabled.scroll_screen
        || config.press_hotkey
        || ((common_enabled.click_screen || common_enabled.drag_screen) && has_grounder);

    let control_ports = needs_control_ports.then(create_control);
    let snapshot_port = control_ports.as_ref().map(|p| Arc::clone(&p.snapshot));
    let system_control = common_enabled.system_control.then(create_sys_control);

    let ports = CommonToolPorts {
        typer: control_ports.as_ref().map(|p| Arc::clone(&p.typer)),
        clipboard: control_ports.as_ref().map(|p| Arc::clone(&p.clipboard)),
        pointer: control_ports.as_ref().map(|p| Arc::clone(&p.pointer)),
        snapshot: snapshot_port.clone(),
        keyboard: control_ports.as_ref().map(|p| Arc::clone(&p.keyboard)),
        system_control,
        grounder: custom_grounder,
    };

    let mut registry = ToolRegistry::new();
    let input_lock = Arc::new(tokio::sync::Mutex::new(()));

    register_common_tools(&mut registry, &input_lock, &config.common, &ports)?;

    if config.press_hotkey {
        let ctrl = control_ports
            .as_ref()
            .expect("control ports initialized when press_hotkey is enabled");
        registry.register(
            PressHotkeyTool::with_exec_lock(Arc::clone(&ctrl.keyboard), Arc::clone(&input_lock))
                .with_snapshot(Arc::clone(&ctrl.snapshot))
                .with_post_action_frame_spec(config.common.post_action_frame),
        )?;
    }

    Ok(DesktopToolsBundle {
        registry,
        snapshot_port,
    })
}

/// Build the core desktop `ToolRegistry` containing all enabled common and core desktop tools.
/// Callers may register additional variant-specific tools and log the final `registry.names()`.
pub fn build_core_desktop_tools(
    identity: DesktopPlatformIdentity,
    config: &CoreDesktopToolsConfig,
) -> Result<ToolRegistry> {
    build_desktop_tools_bundle(identity, config, None, false).map(|b| b.registry)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use agent_core::tool::BoxFuture;
    use agent_core::{ToolBehavior, ToolResponseScheduling};
    use agent_tools::{
        CLICK_SCREEN_TOOL_NAME, CLIPBOARD_TOOL_NAME, DRAG_SCREEN_TOOL_NAME, GroundingPoint,
        GroundingResult, SCROLL_SCREEN_TOOL_NAME, SYSTEM_CONTROL_TOOL_NAME, TYPE_TEXT_TOOL_NAME,
        WAIT_TOOL_NAME, WEB_SEARCH_TOOL_NAME,
    };
    use platform_ports::ScreenSnapshot;

    use super::*;

    const TEST_IDENTITY: DesktopPlatformIdentity = DesktopPlatformIdentity {
        eis_client_name: "desktop-platform-test",
        state_dir: "desktop-platform-test",
    };

    struct StubGrounder;
    impl ScreenGrounder for StubGrounder {
        fn locate<'a>(
            &'a self,
            _target: &'a str,
            _context: Option<&'a str>,
            _snapshot: &'a ScreenSnapshot,
        ) -> BoxFuture<'a, Result<GroundingResult>> {
            Box::pin(async {
                Ok(GroundingResult {
                    found: true,
                    point: Some(GroundingPoint { x: 0.5, y: 0.5 }),
                    reason: None,
                })
            })
        }
    }

    #[test]
    fn desktop_tool_enable_config_defaults_all_true() {
        let cfg = CoreDesktopToolEnableConfig::default();
        assert!(cfg.common.web_search);
        assert!(cfg.common.type_text);
        assert!(cfg.common.clipboard);
        assert!(cfg.common.click_screen);
        assert!(cfg.common.scroll_screen);
        assert!(cfg.common.drag_screen);
        assert!(cfg.common.system_control);
        assert!(cfg.press_hotkey);
    }

    #[test]
    fn build_desktop_tools_requires_tavily_key_when_web_search_enabled() {
        let err = build_core_desktop_tools(TEST_IDENTITY, &CoreDesktopToolsConfig::default())
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("web_search tool is enabled but tavily_api_key is missing")
        );

        let without_search = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    enabled_tools: CommonToolEnableConfig {
                        web_search: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(without_search.len(), 6);
        assert!(without_search.contains(TYPE_TEXT_TOOL_NAME));
        assert!(without_search.contains(CLIPBOARD_TOOL_NAME));
        assert!(without_search.contains(SCROLL_SCREEN_TOOL_NAME));
        assert!(without_search.contains(SYSTEM_CONTROL_TOOL_NAME));
        assert!(!without_search.contains(CLICK_SCREEN_TOOL_NAME));
        assert!(!without_search.contains(DRAG_SCREEN_TOOL_NAME));
        assert!(without_search.contains(WAIT_TOOL_NAME));
        assert!(without_search.contains(PRESS_HOTKEY_TOOL_NAME));
        assert!(!without_search.contains(WEB_SEARCH_TOOL_NAME));
        assert!(without_search.reports_busy_activity(TYPE_TEXT_TOOL_NAME));
        assert_eq!(
            without_search.names(),
            vec![
                TYPE_TEXT_TOOL_NAME,
                CLIPBOARD_TOOL_NAME,
                SCROLL_SCREEN_TOOL_NAME,
                SYSTEM_CONTROL_TOOL_NAME,
                WAIT_TOOL_NAME,
                PRESS_HOTKEY_TOOL_NAME,
            ]
        );

        let with_search = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    tavily_api_key: Some("tvly-123".to_string()),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(with_search.len(), 7);
        assert_eq!(
            with_search.names(),
            vec![
                WEB_SEARCH_TOOL_NAME,
                TYPE_TEXT_TOOL_NAME,
                CLIPBOARD_TOOL_NAME,
                SCROLL_SCREEN_TOOL_NAME,
                SYSTEM_CONTROL_TOOL_NAME,
                WAIT_TOOL_NAME,
                PRESS_HOTKEY_TOOL_NAME,
            ]
        );
    }

    #[test]
    fn build_desktop_tools_respects_enable_flags() {
        let cfg = CoreDesktopToolsConfig {
            common: CommonToolsConfig {
                tavily_api_key: Some("tvly-123".to_string()),
                enabled_tools: CommonToolEnableConfig {
                    web_search: false,
                    type_text: false,
                    clipboard: false,
                    click_screen: false,
                    scroll_screen: false,
                    drag_screen: false,
                    system_control: false,
                },
                ..Default::default()
            },
            press_hotkey: false,
        };

        let registry = build_core_desktop_tools(TEST_IDENTITY, &cfg).unwrap();
        assert_eq!(registry.names(), vec![WAIT_TOOL_NAME]);

        let no_control = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    tavily_api_key: Some("tvly-123".to_string()),
                    enabled_tools: CommonToolEnableConfig {
                        type_text: false,
                        clipboard: false,
                        scroll_screen: false,
                        system_control: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                press_hotkey: false,
            },
        )
        .unwrap();
        assert_eq!(
            no_control.names(),
            vec![WEB_SEARCH_TOOL_NAME, WAIT_TOOL_NAME]
        );
    }

    #[test]
    fn build_desktop_tools_bundle_always_init_snapshot_with_all_tools_disabled() {
        let cfg = CoreDesktopToolsConfig {
            common: CommonToolsConfig {
                enabled_tools: CommonToolEnableConfig {
                    web_search: false,
                    type_text: false,
                    clipboard: false,
                    click_screen: false,
                    scroll_screen: false,
                    drag_screen: false,
                    system_control: false,
                },
                ..Default::default()
            },
            press_hotkey: false,
        };

        let init_count = AtomicUsize::new(0);
        let bundle = build_desktop_tools_bundle_with(
            &cfg,
            None,
            true,
            || {
                init_count.fetch_add(1, Ordering::SeqCst);
                crate::platform::create_control_ports(TEST_IDENTITY)
            },
            crate::platform::create_system_control,
        )
        .unwrap();

        assert_eq!(init_count.load(Ordering::SeqCst), 1);
        assert!(bundle.snapshot_port.is_some());
        assert_eq!(bundle.registry.names(), vec![WAIT_TOOL_NAME]);
    }

    #[test]
    fn build_desktop_tools_bundle_custom_grounder_inits_control_ports_once() {
        let cfg = CoreDesktopToolsConfig {
            common: CommonToolsConfig {
                vlm: None,
                enabled_tools: CommonToolEnableConfig {
                    web_search: false,
                    type_text: false,
                    clipboard: false,
                    click_screen: true,
                    scroll_screen: true,
                    drag_screen: true,
                    system_control: false,
                },
                ..Default::default()
            },
            press_hotkey: true,
        };

        let init_count = AtomicUsize::new(0);
        let bundle = build_desktop_tools_bundle_with(
            &cfg,
            Some(Arc::new(StubGrounder)),
            true,
            || {
                init_count.fetch_add(1, Ordering::SeqCst);
                crate::platform::create_control_ports(TEST_IDENTITY)
            },
            crate::platform::create_system_control,
        )
        .unwrap();

        assert_eq!(init_count.load(Ordering::SeqCst), 1);
        assert!(bundle.snapshot_port.is_some());
        assert_eq!(
            bundle.registry.names(),
            vec![
                CLICK_SCREEN_TOOL_NAME,
                SCROLL_SCREEN_TOOL_NAME,
                DRAG_SCREEN_TOOL_NAME,
                WAIT_TOOL_NAME,
                PRESS_HOTKEY_TOOL_NAME,
            ]
        );
    }

    #[test]
    fn build_desktop_tools_registers_vlm_pointer_tools_and_rejects_invalid_vlm() {
        let vlm_cfg = vlm_client::VlmClientConfig {
            profile: vlm_client::GroundingProfile::Holo3_1,
            base_url: "http://127.0.0.1:8000/v1".to_string(),
            model: None,
            api_key: None,
            timeout: vlm_client::DEFAULT_VLM_TIMEOUT,
        };

        let with_vlm = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    vlm: Some(vlm_cfg),
                    enabled_tools: CommonToolEnableConfig {
                        web_search: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            with_vlm.names(),
            vec![
                TYPE_TEXT_TOOL_NAME,
                CLIPBOARD_TOOL_NAME,
                CLICK_SCREEN_TOOL_NAME,
                SCROLL_SCREEN_TOOL_NAME,
                DRAG_SCREEN_TOOL_NAME,
                SYSTEM_CONTROL_TOOL_NAME,
                WAIT_TOOL_NAME,
                PRESS_HOTKEY_TOOL_NAME,
            ]
        );

        let invalid_cfg = CoreDesktopToolsConfig {
            common: CommonToolsConfig {
                vlm: Some(vlm_client::VlmClientConfig {
                    profile: vlm_client::GroundingProfile::Holo3_1,
                    base_url: "not-a-url".to_string(),
                    model: None,
                    api_key: None,
                    timeout: vlm_client::DEFAULT_VLM_TIMEOUT,
                }),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(build_core_desktop_tools(TEST_IDENTITY, &invalid_cfg).is_err());
    }

    #[test]
    fn all_registered_desktop_tools_have_expected_behavior_and_scheduling() {
        let vlm_cfg = vlm_client::VlmClientConfig {
            profile: vlm_client::GroundingProfile::Holo3_1,
            base_url: "http://127.0.0.1:8000/v1".to_string(),
            model: None,
            api_key: None,
            timeout: vlm_client::DEFAULT_VLM_TIMEOUT,
        };
        let registry = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    tavily_api_key: Some("tvly-123".to_string()),
                    vlm: Some(vlm_cfg),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();

        let decls = registry.declarations();
        assert_eq!(decls.len(), 9);
        for decl in &decls {
            assert_eq!(
                registry.preferred_behavior(&decl.name),
                ToolBehavior::Blocking,
                "unexpected behavior for tool '{}'",
                decl.name
            );
            assert_eq!(
                registry.response_scheduling(&decl.name),
                Some(ToolResponseScheduling::WhenIdle),
                "unexpected scheduling for tool '{}'",
                decl.name
            );
        }

        let type_decl = decls
            .iter()
            .find(|d| d.name == TYPE_TEXT_TOOL_NAME)
            .unwrap();
        let type_props = type_decl.parameters["properties"].as_object().unwrap();
        assert!(type_props.contains_key("paste_shortcut"));
        assert!(type_props.contains_key("overwrite"));
        assert!(type_props.contains_key("submit"));
        assert!(type_props.contains_key("target"));
        assert!(type_props.contains_key("context"));

        let no_vlm_reg = build_core_desktop_tools(
            TEST_IDENTITY,
            &CoreDesktopToolsConfig {
                common: CommonToolsConfig {
                    vlm: None,
                    enabled_tools: CommonToolEnableConfig {
                        web_search: false,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
        let no_vlm_type_decl = no_vlm_reg
            .declarations()
            .into_iter()
            .find(|d| d.name == TYPE_TEXT_TOOL_NAME)
            .unwrap();
        let no_vlm_props = no_vlm_type_decl.parameters["properties"]
            .as_object()
            .unwrap();
        assert!(no_vlm_props.contains_key("overwrite"));
        assert!(no_vlm_props.contains_key("submit"));
        assert!(!no_vlm_props.contains_key("target"));
        assert!(!no_vlm_props.contains_key("context"));
    }
}
