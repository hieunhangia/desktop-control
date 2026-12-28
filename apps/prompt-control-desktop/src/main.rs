#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod controller;
mod ui;

use std::sync::Arc;

use agent_core::ToolRegistry;
use agent_tools::{GroundingPlatformHint, LlmScreenGrounder, ScreenGrounder};
use desktop_platform::platform::init_dpi_awareness;
use desktop_platform::tools::build_desktop_tools_bundle;
use llm_client::LlmClient;
use prompt_agent::PromptAgentPlatform;
use tracing_subscriber::EnvFilter;

use crate::config::{
    AppConfig, DesktopGroundingConfig, PLATFORM_IDENTITY, format_startup_config_error,
};
use crate::controller::PromptRuntimeConfig;
use crate::ui::shell::run_adaptive_desktop;

#[cfg(debug_assertions)]
const DEFAULT_LOG_FILTER: &str = "info,prompt_control_desktop=debug,prompt_agent=debug,llm_client=debug,vlm_client=debug,agent_tools=debug,desktop_platform=debug,desktop_ui=debug,platform_desktop_common=debug,platform_wayland=debug,platform_windows=debug,tavily_client=debug";
#[cfg(not(debug_assertions))]
const DEFAULT_LOG_FILTER: &str = "info";

fn main() -> anyhow::Result<()> {
    init_dpi_awareness();
    dotenvy::dotenv().ok();

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG_FILTER));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let runtime_cfg = build_runtime_config();
    if let Err(err) = run_adaptive_desktop(runtime_cfg) {
        tracing::error!(error = %err, "Prompt Control Desktop UI exited with an error");
        return Err(err);
    }

    Ok(())
}

fn build_runtime_config() -> PromptRuntimeConfig {
    let cfg = match AppConfig::from_env() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::warn!(error = %err, "Startup configuration missing or invalid");
            return PromptRuntimeConfig {
                app_config: None,
                worker_client: None,
                reflection_client: None,
                startup_error: Some(format_startup_config_error(&err)),
                startup_warning: None,
                tools: Arc::new(ToolRegistry::new()),
                snapshot_port: None,
            };
        }
    };

    let worker_client = match LlmClient::new(&cfg.worker) {
        Ok(client) => client,
        Err(err) => {
            tracing::warn!(error = %err, "Failed to initialize Worker LLM client");
            return PromptRuntimeConfig {
                app_config: Some(cfg),
                worker_client: None,
                reflection_client: None,
                startup_error: Some(format!("Không thể khởi tạo Worker LLM: {err}")),
                startup_warning: None,
                tools: Arc::new(ToolRegistry::new()),
                snapshot_port: None,
            };
        }
    };

    let reflection_client = match &cfg.reflection {
        Some(refl_cfg) => match LlmClient::new(refl_cfg) {
            Ok(client) => Some(client),
            Err(err) => {
                tracing::warn!(error = %err, "Failed to initialize Reflection LLM client");
                return PromptRuntimeConfig {
                    app_config: Some(cfg),
                    worker_client: None,
                    reflection_client: None,
                    startup_error: Some(format!("Không thể khởi tạo Reflection LLM: {err}")),
                    startup_warning: None,
                    tools: Arc::new(ToolRegistry::new()),
                    snapshot_port: None,
                };
            }
        },
        None => None,
    };

    let mut startup_warning: Option<String> = None;
    let custom_grounder: Option<Arc<dyn ScreenGrounder>> = match &cfg.grounding {
        Some(DesktopGroundingConfig::Llm(llm_cfg)) => {
            let platform_hint = match cfg.agent.platform {
                PromptAgentPlatform::Android => GroundingPlatformHint::Mobile,
                PromptAgentPlatform::LinuxWayland
                | PromptAgentPlatform::Windows
                | PromptAgentPlatform::Generic => GroundingPlatformHint::Desktop,
            };
            match LlmClient::new(llm_cfg) {
                Ok(client) => Some(Arc::new(LlmScreenGrounder::new(client, platform_hint))),
                Err(err) => {
                    tracing::warn!(error = %err, "Failed to initialize LLM screen grounder");
                    startup_warning = Some(format!(
                        "Không thể khởi tạo Grounding LLM ({err}); click/drag bị tạm tắt."
                    ));
                    None
                }
            }
        }
        Some(DesktopGroundingConfig::Vlm(_)) | None => None,
    };

    let tools_cfg = cfg.to_desktop_tools_config();
    match build_desktop_tools_bundle(PLATFORM_IDENTITY, &tools_cfg, custom_grounder, true) {
        Ok(bundle) => {
            tracing::info!(tools = ?bundle.registry.names(), "Initialized desktop tool registry");
            PromptRuntimeConfig {
                app_config: Some(cfg),
                worker_client: Some(worker_client),
                reflection_client,
                startup_error: None,
                startup_warning,
                tools: Arc::new(bundle.registry),
                snapshot_port: bundle.snapshot_port,
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, "Failed to initialize desktop tools bundle");
            PromptRuntimeConfig {
                app_config: Some(cfg),
                worker_client: None,
                reflection_client: None,
                startup_error: Some(format!(
                    "Không thể khởi tạo một số công cụ: {err}"
                )),
                startup_warning,
                tools: Arc::new(ToolRegistry::new()),
                snapshot_port: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_log_filter_parses_cleanly() {
        assert!(EnvFilter::try_new(DEFAULT_LOG_FILTER).is_ok());
    }
}
