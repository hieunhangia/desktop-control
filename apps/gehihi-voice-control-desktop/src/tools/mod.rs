use anyhow::Result;
use desktop_core::tools::{
    CoreDesktopToolEnableConfig, CoreDesktopToolsConfig, build_core_desktop_tools,
};
use live_session::ToolRegistry;

pub use desktop_core::tools::{
    DesktopToolPolicy, PRESS_HOTKEY_TOOL_NAME, PressHotkeyTool, policy,
};

pub type DesktopToolEnableConfig = CoreDesktopToolEnableConfig;
pub type DesktopToolsConfig = CoreDesktopToolsConfig;

/// Build the desktop `ToolRegistry` containing all enabled common and desktop-only tools.
pub fn build_desktop_tools(config: &DesktopToolsConfig) -> Result<ToolRegistry> {
    let registry = build_core_desktop_tools(crate::platform::IDENTITY, config)?;
    tracing::info!(tools = ?registry.names(), "Registered desktop agent tools");
    Ok(registry)
}
