use agent_tools::{CommonToolEnableConfig, CommonToolsConfig};
use anyhow::Result;
use avatar_core::AvatarStateCommand;
use desktop_core::tools::{CoreDesktopToolsConfig, build_core_desktop_tools};
use live_session::ToolRegistry;
use tokio::sync::broadcast;

pub use agent_tools::avatar_state::{SET_AVATAR_STATE_TOOL_NAME, SetAvatarStateTool};
pub use desktop_core::tools::{
    DesktopToolPolicy, PRESS_HOTKEY_TOOL_NAME, PressHotkeyTool, policy,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopToolEnableConfig {
    pub common: CommonToolEnableConfig,
    pub press_hotkey: bool,
    pub set_avatar_state: bool,
}

impl Default for DesktopToolEnableConfig {
    fn default() -> Self {
        Self {
            common: CommonToolEnableConfig::default(),
            press_hotkey: true,
            set_avatar_state: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesktopToolsConfig {
    pub common: CommonToolsConfig,
    pub press_hotkey: bool,
    pub set_avatar_state: bool,
    pub available_animation_clips: Vec<String>,
}

impl Default for DesktopToolsConfig {
    fn default() -> Self {
        Self {
            common: CommonToolsConfig::default(),
            press_hotkey: true,
            set_avatar_state: true,
            available_animation_clips: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DesktopToolBundle {
    pub registry: ToolRegistry,
    pub avatar_state_tx: broadcast::Sender<AvatarStateCommand>,
}

impl DesktopToolBundle {
    pub fn subscribe_avatar_state(&self) -> broadcast::Receiver<AvatarStateCommand> {
        self.avatar_state_tx.subscribe()
    }
}

/// Build the desktop `ToolRegistry` containing all enabled common, core desktop, and avatar tools.
pub fn build_desktop_tools(config: &DesktopToolsConfig) -> Result<DesktopToolBundle> {
    let mut registry = build_core_desktop_tools(
        crate::platform::IDENTITY,
        &CoreDesktopToolsConfig {
            common: config.common.clone(),
            press_hotkey: config.press_hotkey,
        },
    )?;

    let (avatar_state_tx, _avatar_rx) = broadcast::channel(32);
    if config.set_avatar_state {
        registry.register(SetAvatarStateTool::with_clips(
            avatar_state_tx.clone(),
            config.available_animation_clips.clone(),
        ))?;
    }

    tracing::info!(tools = ?registry.names(), "Registered desktop agent tools");

    Ok(DesktopToolBundle {
        registry,
        avatar_state_tx,
    })
}

#[cfg(test)]
mod tests {
    use agent_tools::{
        CLICK_SCREEN_TOOL_NAME, CLIPBOARD_TOOL_NAME, DRAG_SCREEN_TOOL_NAME,
        SCROLL_SCREEN_TOOL_NAME, SYSTEM_CONTROL_TOOL_NAME, TYPE_TEXT_TOOL_NAME, WAIT_TOOL_NAME,
        WEB_SEARCH_TOOL_NAME,
    };
    use gemini_live::protocol::{FunctionResponseScheduling, ThinkingLevel};
    use live_session::LiveToolRegistryExt;

    use super::*;

    #[test]
    fn desktop_tool_enable_config_defaults_all_true() {
        let cfg = DesktopToolEnableConfig::default();
        assert!(cfg.press_hotkey);
        assert!(cfg.set_avatar_state);
    }

    #[test]
    fn build_desktop_tools_registers_set_avatar_state_with_silent_scheduling() {
        let bundle = build_desktop_tools(&DesktopToolsConfig {
            common: CommonToolsConfig {
                enabled_tools: CommonToolEnableConfig {
                    web_search: false,
                    ..Default::default()
                },
                ..Default::default()
            },
            available_animation_clips: vec!["wave".to_string()],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(bundle.registry.len(), 7);
        assert!(bundle.registry.contains(SET_AVATAR_STATE_TOOL_NAME));
        assert!(
            !bundle
                .registry
                .reports_busy_activity(SET_AVATAR_STATE_TOOL_NAME)
        );
        assert_eq!(
            bundle
                .registry
                .resolve_scheduling(SET_AVATAR_STATE_TOOL_NAME, None),
            Some(FunctionResponseScheduling::Silent)
        );
        assert_eq!(
            bundle
                .registry
                .resolve_scheduling(SET_AVATAR_STATE_TOOL_NAME, Some(ThinkingLevel::Minimal)),
            Some(FunctionResponseScheduling::Silent)
        );
        assert_eq!(
            bundle
                .registry
                .resolve_scheduling(SET_AVATAR_STATE_TOOL_NAME, Some(ThinkingLevel::Low)),
            None
        );
        assert_eq!(
            bundle.registry.names(),
            vec![
                TYPE_TEXT_TOOL_NAME,
                CLIPBOARD_TOOL_NAME,
                SCROLL_SCREEN_TOOL_NAME,
                SYSTEM_CONTROL_TOOL_NAME,
                WAIT_TOOL_NAME,
                PRESS_HOTKEY_TOOL_NAME,
                SET_AVATAR_STATE_TOOL_NAME,
            ]
        );

        let decl = bundle
            .registry
            .declarations_for(None)
            .into_iter()
            .find(|d| d.declaration.name == SET_AVATAR_STATE_TOOL_NAME)
            .unwrap();
        let wire = serde_json::to_value(decl).unwrap();
        assert_eq!(wire["behavior"], "NON_BLOCKING");
        let wire_str = wire.to_string();
        assert!(
            wire_str.contains("wave"),
            "expected clip name in declaration: {wire_str}"
        );
    }

    #[test]
    fn build_desktop_tools_set_avatar_state_disable_and_broadcast() {
        let cfg = DesktopToolsConfig {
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
            set_avatar_state: false,
            available_animation_clips: Vec::new(),
        };

        let bundle = build_desktop_tools(&cfg).unwrap();
        assert_eq!(bundle.registry.names(), vec![WAIT_TOOL_NAME]);

        let mut rx = bundle.subscribe_avatar_state();
        let cmd = AvatarStateCommand {
            emotion: avatar_core::AvatarEmotion::Happy,
            intensity: 0.5,
            gesture: avatar_core::AvatarGesture::None,
            duration_sec: avatar_core::DEFAULT_EMOTION_DURATION_SEC,
            animation_clip: None,
        };
        bundle.avatar_state_tx.send(cmd.clone()).unwrap();
        assert_eq!(rx.try_recv().unwrap(), cmd);

        let no_control = build_desktop_tools(&DesktopToolsConfig {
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
            set_avatar_state: true,
            available_animation_clips: Vec::new(),
        })
        .unwrap();
        assert_eq!(
            no_control.registry.names(),
            vec![
                WEB_SEARCH_TOOL_NAME,
                WAIT_TOOL_NAME,
                SET_AVATAR_STATE_TOOL_NAME,
            ]
        );
        assert!(!no_control.registry.contains(CLICK_SCREEN_TOOL_NAME));
        assert!(!no_control.registry.contains(DRAG_SCREEN_TOOL_NAME));
    }
}
