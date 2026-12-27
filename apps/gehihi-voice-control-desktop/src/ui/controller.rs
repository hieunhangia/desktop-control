use std::sync::Arc;

use desktop_core::controller::{CoreRuntimeConfig, NoopControllerHooks};
pub use desktop_core::controller::{
    ControllerCommand, CoreUiEvent, NoticeBanner, NoticeKind, RuntimeEvent, WakeCallback,
};
use live_session::ToolRegistry;

use crate::config::AppConfig;

pub type UiRuntimeEvent = RuntimeEvent<()>;
pub type RuntimeBridge = desktop_core::controller::RuntimeBridge<()>;

#[derive(Clone)]
pub struct RuntimeConfig {
    pub app_config: Option<AppConfig>,
    pub startup_error: Option<String>,
    pub tools: Arc<ToolRegistry>,
}

pub fn start_runtime_bridge(
    runtime_cfg: RuntimeConfig,
    wake: Option<WakeCallback>,
) -> anyhow::Result<RuntimeBridge> {
    let core_cfg = CoreRuntimeConfig {
        identity: crate::platform::IDENTITY,
        persona: variant_gehihi_voice_control::PROMPT_PERSONA,
        app_config: runtime_cfg.app_config.map(|c| c.0),
        startup_error: runtime_cfg.startup_error,
        tools: runtime_cfg.tools,
    };
    RuntimeBridge::start(core_cfg, NoopControllerHooks, wake)
}
