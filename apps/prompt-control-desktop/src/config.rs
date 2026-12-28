use std::fmt;
use std::time::Duration;

use agent_core::{
    DEFAULT_MAX_TOOL_CALLS_PER_TURN, MAX_MAX_TOOL_CALLS_PER_TURN, MIN_MAX_TOOL_CALLS_PER_TURN,
    SessionGuardConfig,
};
use agent_tools::{CommonToolEnableConfig, CommonToolsConfig};
use anyhow::{Context, Result, bail};
use desktop_platform::env::parse_bool_str;
use desktop_platform::platform::{DesktopPlatformIdentity, DisplayServer, detect_display_server};
use desktop_platform::tools::{CoreDesktopToolEnableConfig, CoreDesktopToolsConfig};
use llm_client::{DEFAULT_GROUNDING_TIMEOUT, DEFAULT_LLM_TIMEOUT, LlmClientConfig, LlmProvider};
use prompt_agent::{
    DEFAULT_MAX_STEPS, DEFAULT_MAX_TRAJECTORY_IMAGES, MAX_MAX_STEPS, MAX_MAX_TRAJECTORY_IMAGES,
    MIN_MAX_STEPS, MIN_MAX_TRAJECTORY_IMAGES, PromptAgentConfig, PromptAgentPlatform,
};
use vlm_client::{DEFAULT_VLM_TIMEOUT, GroundingProfile, VlmClientConfig};

#[allow(dead_code)]
pub const APP_NAME: &str = "prompt-control-desktop";
pub const WINDOW_TITLE: &str = "Prompt Control Desktop";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const WAYLAND_LAYER_NAMESPACE: &str = "prompt-control-desktop";
pub const PLATFORM_IDENTITY: DesktopPlatformIdentity = DesktopPlatformIdentity {
    eis_client_name: "prompt-control-desktop",
    state_dir: "prompt-control-desktop",
};

const DEFAULT_TOOL_TIMEOUT_MS: u64 = 45_000;

#[derive(Clone)]
pub enum DesktopGroundingConfig {
    Llm(LlmClientConfig),
    Vlm(VlmClientConfig),
}

impl fmt::Debug for DesktopGroundingConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Llm(cfg) => f.debug_tuple("Llm").field(cfg).finish(),
            Self::Vlm(cfg) => f.debug_tuple("Vlm").field(cfg).finish(),
        }
    }
}

#[derive(Clone)]
pub struct AppConfig {
    pub worker: LlmClientConfig,
    pub reflection: Option<LlmClientConfig>,
    pub grounding: Option<DesktopGroundingConfig>,
    pub tavily_api_key: Option<String>,
    pub enabled_tools: CoreDesktopToolEnableConfig,
    pub agent: PromptAgentConfig,
}

impl fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppConfig")
            .field("worker", &self.worker)
            .field("reflection", &self.reflection)
            .field("grounding", &self.grounding)
            .field(
                "tavily_api_key",
                &self.tavily_api_key.as_deref().map(|_| "[REDACTED]"),
            )
            .field("enabled_tools", &self.enabled_tools)
            .field("agent", &self.agent)
            .finish()
    }
}

impl AppConfig {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |key: &str| -> Option<String> { lookup_trimmed(&lookup, key) };

        let worker = parse_llm_group(&get, "PROMPT_LLM", DEFAULT_LLM_TIMEOUT, true)?
            .expect("required LLM group must return Some");

        let reflection = parse_llm_group(&get, "REFLECTION_LLM", DEFAULT_LLM_TIMEOUT, false)?;

        let grounding_llm_any = any_llm_group_set(&get, "GROUNDING_LLM");
        let vlm_any = any_vlm_group_set(&get);

        if grounding_llm_any && vlm_any {
            bail!(
                "cannot configure both GROUNDING_LLM_* and VLM_* simultaneously; choose only one grounding backend"
            );
        }

        let grounding = if grounding_llm_any {
            parse_llm_group(&get, "GROUNDING_LLM", DEFAULT_GROUNDING_TIMEOUT, true)?
                .map(DesktopGroundingConfig::Llm)
        } else if vlm_any {
            Some(DesktopGroundingConfig::Vlm(parse_vlm_group(&get)?))
        } else {
            None
        };

        let tavily_api_key = get("TAVILY_API_KEY");

        let web_search_default = tavily_api_key.is_some();
        let enabled_tools = CoreDesktopToolEnableConfig {
            common: CommonToolEnableConfig {
                web_search: parse_bool_env(
                    "TOOL_WEB_SEARCH_ENABLED",
                    get("TOOL_WEB_SEARCH_ENABLED"),
                    web_search_default,
                )?,
                type_text: parse_bool_env(
                    "TOOL_TYPE_TEXT_ENABLED",
                    get("TOOL_TYPE_TEXT_ENABLED"),
                    true,
                )?,
                clipboard: parse_bool_env(
                    "TOOL_CLIPBOARD_ENABLED",
                    get("TOOL_CLIPBOARD_ENABLED"),
                    true,
                )?,
                click_screen: parse_bool_env(
                    "TOOL_CLICK_SCREEN_ENABLED",
                    get("TOOL_CLICK_SCREEN_ENABLED"),
                    true,
                )?,
                scroll_screen: parse_bool_env(
                    "TOOL_SCROLL_SCREEN_ENABLED",
                    get("TOOL_SCROLL_SCREEN_ENABLED"),
                    true,
                )?,
                drag_screen: parse_bool_env(
                    "TOOL_DRAG_SCREEN_ENABLED",
                    get("TOOL_DRAG_SCREEN_ENABLED"),
                    true,
                )?,
                system_control: parse_bool_env(
                    "TOOL_SYSTEM_CONTROL_ENABLED",
                    get("TOOL_SYSTEM_CONTROL_ENABLED"),
                    true,
                )?,
            },
            press_hotkey: parse_bool_env(
                "TOOL_PRESS_HOTKEY_ENABLED",
                get("TOOL_PRESS_HOTKEY_ENABLED"),
                true,
            )?,
        };

        if enabled_tools.common.web_search && tavily_api_key.is_none() {
            bail!(
                "missing or empty required env var TAVILY_API_KEY while TOOL_WEB_SEARCH_ENABLED is enabled"
            );
        }

        let max_steps = parse_bounded_usize(
            "PROMPT_MAX_STEPS",
            get("PROMPT_MAX_STEPS"),
            DEFAULT_MAX_STEPS,
            MIN_MAX_STEPS,
            MAX_MAX_STEPS,
        )?;
        let max_trajectory_images = parse_bounded_usize(
            "PROMPT_MAX_TRAJECTORY_IMAGES",
            get("PROMPT_MAX_TRAJECTORY_IMAGES"),
            DEFAULT_MAX_TRAJECTORY_IMAGES,
            MIN_MAX_TRAJECTORY_IMAGES,
            MAX_MAX_TRAJECTORY_IMAGES,
        )?;
        let enable_reflection = parse_bool_env(
            "PROMPT_ENABLE_REFLECTION",
            get("PROMPT_ENABLE_REFLECTION"),
            true,
        )?;
        let max_tool_calls_per_turn = parse_bounded_usize(
            "AGENT_MAX_TOOL_CALLS_PER_TURN",
            get("AGENT_MAX_TOOL_CALLS_PER_TURN"),
            DEFAULT_MAX_TOOL_CALLS_PER_TURN,
            MIN_MAX_TOOL_CALLS_PER_TURN,
            MAX_MAX_TOOL_CALLS_PER_TURN,
        )?;
        let tool_execution_timeout = parse_timeout_ms(
            "PROMPT_TOOL_TIMEOUT_MS",
            get("PROMPT_TOOL_TIMEOUT_MS"),
            Duration::from_millis(DEFAULT_TOOL_TIMEOUT_MS),
        )?;

        let platform = detect_prompt_platform(detect_display_server());
        let agent = PromptAgentConfig {
            platform,
            max_steps,
            max_trajectory_images,
            enable_reflection,
            guard_config: SessionGuardConfig {
                max_tool_calls_per_turn,
                ..SessionGuardConfig::default()
            },
            tool_execution_timeout,
            ..PromptAgentConfig::default()
        };

        Ok(Self {
            worker,
            reflection,
            grounding,
            tavily_api_key,
            enabled_tools,
            agent,
        })
    }

    pub fn to_desktop_tools_config(&self) -> CoreDesktopToolsConfig {
        let vlm = match &self.grounding {
            Some(DesktopGroundingConfig::Vlm(cfg)) => Some(cfg.clone()),
            Some(DesktopGroundingConfig::Llm(_)) | None => None,
        };
        CoreDesktopToolsConfig {
            common: CommonToolsConfig {
                tavily_api_key: self.tavily_api_key.clone(),
                vlm,
                enabled_tools: self.enabled_tools.common.clone(),
                include_desktop_paste_hints: true,
            },
            press_hotkey: self.enabled_tools.press_hotkey,
        }
    }
}

pub fn format_startup_config_error(err: &anyhow::Error) -> String {
    let text = format!("{err:#}");
    if text.contains("TAVILY_API_KEY") {
        "Công cụ tìm kiếm web đang bật nhưng chưa cấu hình TAVILY_API_KEY trong .env. Vui lòng thêm TAVILY_API_KEY hoặc đặt TOOL_WEB_SEARCH_ENABLED=false.".to_string()
    } else if text.contains("GROUNDING_LLM_") && text.contains("VLM_") {
        "Chỉ được cấu hình một trong hai nhóm GROUNDING_LLM_* hoặc VLM_* trong .env.".to_string()
    } else {
        format!("Cấu hình chưa hợp lệ (kiểm tra tệp .env): {err}")
    }
}

fn detect_prompt_platform(display_server: DisplayServer) -> PromptAgentPlatform {
    match display_server {
        DisplayServer::Wayland => PromptAgentPlatform::LinuxWayland,
        DisplayServer::Windows => PromptAgentPlatform::Windows,
        DisplayServer::Unknown => PromptAgentPlatform::Generic,
    }
}

fn lookup_trimmed<F>(lookup: &F, key: &str) -> Option<String>
where
    F: Fn(&str) -> Option<String>,
{
    lookup(key).and_then(|v| {
        let trimmed = v.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn any_llm_group_set(get: &impl Fn(&str) -> Option<String>, prefix: &str) -> bool {
    ["PROVIDER", "MODEL", "BASE_URL", "API_KEY", "TIMEOUT_MS"]
        .iter()
        .any(|suffix| get(&format!("{prefix}_{suffix}")).is_some())
}

fn parse_llm_group(
    get: &impl Fn(&str) -> Option<String>,
    prefix: &str,
    default_timeout: Duration,
    required: bool,
) -> Result<Option<LlmClientConfig>> {
    if !required && !any_llm_group_set(get, prefix) {
        return Ok(None);
    }

    let provider_key = format!("{prefix}_PROVIDER");
    let model_key = format!("{prefix}_MODEL");
    let base_url_key = format!("{prefix}_BASE_URL");
    let api_key_key = format!("{prefix}_API_KEY");
    let timeout_key = format!("{prefix}_TIMEOUT_MS");

    let provider_raw = get(&provider_key)
        .with_context(|| format!("missing or empty required env var {provider_key}"))?;
    let provider = LlmProvider::parse(&provider_raw).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid {provider_key} value '{provider_raw}': expected openai-compatible, google-ai-studio, or gemini-platform-express"
        )
    })?;

    let model = get(&model_key)
        .with_context(|| format!("missing or empty required env var {model_key}"))?;
    let base_url = get(&base_url_key);
    let api_key = get(&api_key_key);
    let timeout = parse_timeout_ms(&timeout_key, get(&timeout_key), default_timeout)?;

    let cfg = LlmClientConfig {
        provider,
        base_url,
        model,
        api_key,
        timeout,
    };
    cfg.validate()
        .with_context(|| format!("invalid {prefix}_* LLM configuration"))?;
    Ok(Some(cfg))
}

fn any_vlm_group_set(get: &impl Fn(&str) -> Option<String>) -> bool {
    ["VLM_PROFILE", "VLM_BASE_URL", "VLM_MODEL", "VLM_API_KEY", "VLM_TIMEOUT_MS"]
        .iter()
        .any(|key| get(key).is_some())
}

fn parse_vlm_group(get: &impl Fn(&str) -> Option<String>) -> Result<VlmClientConfig> {
    let profile_str =
        get("VLM_PROFILE").context("missing or empty required env var VLM_PROFILE")?;
    let profile = GroundingProfile::parse(&profile_str).ok_or_else(|| {
        anyhow::anyhow!(
            "invalid VLM_PROFILE value '{profile_str}': expected lfm3-vl or holo3.1"
        )
    })?;
    let base_url =
        get("VLM_BASE_URL").context("missing or empty required env var VLM_BASE_URL")?;
    let model = get("VLM_MODEL");
    let api_key = get("VLM_API_KEY");
    let timeout = parse_timeout_ms("VLM_TIMEOUT_MS", get("VLM_TIMEOUT_MS"), DEFAULT_VLM_TIMEOUT)?;

    let vlm_cfg = VlmClientConfig {
        profile,
        base_url,
        model,
        api_key,
        timeout,
    };
    vlm_cfg.validate()?;
    Ok(vlm_cfg)
}

fn parse_bool_env(name: &str, value: Option<String>, default: bool) -> Result<bool> {
    let Some(raw) = value else {
        return Ok(default);
    };
    parse_bool_str(&raw).with_context(|| format!("invalid boolean value '{raw}' for env var {name}"))
}

fn parse_timeout_ms(name: &str, value: Option<String>, default: Duration) -> Result<Duration> {
    let Some(raw) = value else {
        return Ok(default);
    };
    let ms: u64 = raw
        .parse()
        .with_context(|| format!("invalid {name} value '{raw}': expected positive integer"))?;
    if ms == 0 {
        bail!("invalid {name} value '0': must be greater than zero");
    }
    Ok(Duration::from_millis(ms))
}

fn parse_bounded_usize(
    name: &str,
    value: Option<String>,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize> {
    let Some(raw) = value else {
        return Ok(default);
    };
    let parsed: usize = raw
        .parse()
        .with_context(|| format!("invalid {name} value '{raw}': expected integer in {min}..={max}"))?;
    if !(min..=max).contains(&parsed) {
        bail!("invalid {name} value '{parsed}': expected integer in {min}..={max}");
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn map_lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn parses_openai_compatible_worker_and_defaults() {
        let cfg = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "gpt-4.1-mini"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8080/v1"),
        ]))
        .unwrap();

        assert_eq!(cfg.worker.provider, LlmProvider::OpenAiCompatible);
        assert_eq!(cfg.worker.model, "gpt-4.1-mini");
        assert_eq!(
            cfg.worker.base_url.as_deref(),
            Some("http://127.0.0.1:8080/v1")
        );
        assert_eq!(cfg.worker.timeout, DEFAULT_LLM_TIMEOUT);
        assert!(cfg.reflection.is_none());
        assert!(cfg.grounding.is_none());
        assert!(cfg.tavily_api_key.is_none());
        assert!(!cfg.enabled_tools.common.web_search);
        assert!(cfg.enabled_tools.common.type_text);
        assert!(cfg.enabled_tools.press_hotkey);
        assert_eq!(cfg.agent.max_steps, 20);
        assert_eq!(cfg.agent.max_trajectory_images, 8);
        assert!(cfg.agent.enable_reflection);
        assert_eq!(cfg.agent.guard_config.max_tool_calls_per_turn, 50);
        assert_eq!(cfg.agent.tool_execution_timeout, Duration::from_millis(45_000));
    }

    #[test]
    fn parses_google_ai_studio_worker_and_optional_reflection_override() {
        let cfg = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "google-ai-studio"),
            ("PROMPT_LLM_MODEL", "gemini-2.5-pro"),
            ("PROMPT_LLM_API_KEY", "secret-worker-key"),
            ("PROMPT_LLM_TIMEOUT_MS", "90000"),
            ("REFLECTION_LLM_PROVIDER", "openai-compatible"),
            ("REFLECTION_LLM_MODEL", "qwen-vl"),
            ("REFLECTION_LLM_BASE_URL", "http://localhost:11434/v1"),
            ("REFLECTION_LLM_API_KEY", "secret-reflection-key"),
            ("REFLECTION_LLM_TIMEOUT_MS", "30000"),
            ("TAVILY_API_KEY", "tvly-secret-key"),
            ("PROMPT_MAX_STEPS", "12"),
            ("PROMPT_MAX_TRAJECTORY_IMAGES", "4"),
            ("PROMPT_ENABLE_REFLECTION", "false"),
            ("AGENT_MAX_TOOL_CALLS_PER_TURN", "25"),
            ("PROMPT_TOOL_TIMEOUT_MS", "15000"),
        ]))
        .unwrap();

        assert_eq!(cfg.worker.provider, LlmProvider::GoogleAiStudio);
        assert_eq!(cfg.worker.timeout, Duration::from_millis(90_000));
        let refl = cfg.reflection.as_ref().expect("reflection override");
        assert_eq!(refl.provider, LlmProvider::OpenAiCompatible);
        assert_eq!(refl.model, "qwen-vl");
        assert_eq!(refl.timeout, Duration::from_millis(30_000));
        assert!(cfg.enabled_tools.common.web_search);
        assert_eq!(cfg.agent.max_steps, 12);
        assert_eq!(cfg.agent.max_trajectory_images, 4);
        assert!(!cfg.agent.enable_reflection);
        assert_eq!(cfg.agent.guard_config.max_tool_calls_per_turn, 25);
        assert_eq!(cfg.agent.tool_execution_timeout, Duration::from_millis(15_000));

        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("secret-worker-key"));
        assert!(!dbg.contains("secret-reflection-key"));
        assert!(!dbg.contains("tvly-secret-key"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn partial_reflection_override_is_rejected() {
        let err = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "m"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8000/v1"),
            ("REFLECTION_LLM_MODEL", "only-model"),
        ]))
        .unwrap_err();
        assert!(err.to_string().contains("REFLECTION_LLM_PROVIDER"));
    }

    #[test]
    fn grounding_llm_and_vlm_are_mutually_exclusive() {
        let err = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "m"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8000/v1"),
            ("GROUNDING_LLM_PROVIDER", "google-ai-studio"),
            ("GROUNDING_LLM_MODEL", "gemini-2.5-flash"),
            ("GROUNDING_LLM_API_KEY", "gkey"),
            ("VLM_PROFILE", "holo3.1"),
            ("VLM_BASE_URL", "http://127.0.0.1:8001/v1"),
        ]))
        .unwrap_err();
        assert!(err.to_string().contains("GROUNDING_LLM_"));
        assert!(err.to_string().contains("VLM_"));

        let llm_ground = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "m"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8000/v1"),
            ("GROUNDING_LLM_PROVIDER", "gemini-platform-express"),
            ("GROUNDING_LLM_MODEL", "gemini-2.5-flash"),
            ("GROUNDING_LLM_API_KEY", "secret-grounding-key"),
        ]))
        .unwrap();
        assert!(matches!(
            llm_ground.grounding,
            Some(DesktopGroundingConfig::Llm(ref c))
                if c.provider == LlmProvider::GeminiPlatformExpress
                    && c.timeout == DEFAULT_GROUNDING_TIMEOUT
        ));
        assert!(!format!("{llm_ground:?}").contains("secret-grounding-key"));

        let vlm_ground = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "m"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8000/v1"),
            ("VLM_PROFILE", "lfm3-vl"),
            ("VLM_BASE_URL", "http://127.0.0.1:8002/v1"),
            ("VLM_API_KEY", "secret-vlm-key"),
        ]))
        .unwrap();
        assert!(matches!(
            vlm_ground.grounding,
            Some(DesktopGroundingConfig::Vlm(ref c))
                if c.profile == GroundingProfile::Lfm3Vl
                    && c.timeout == DEFAULT_VLM_TIMEOUT
        ));
        assert!(!format!("{vlm_ground:?}").contains("secret-vlm-key"));
    }

    #[test]
    fn explicit_web_search_true_without_tavily_key_errors() {
        let err = AppConfig::from_lookup(map_lookup(&[
            ("PROMPT_LLM_PROVIDER", "openai-compatible"),
            ("PROMPT_LLM_MODEL", "m"),
            ("PROMPT_LLM_BASE_URL", "http://127.0.0.1:8000/v1"),
            ("TOOL_WEB_SEARCH_ENABLED", "true"),
        ]))
        .unwrap_err();
        assert!(err.to_string().contains("TAVILY_API_KEY"));
    }

    #[test]
    fn missing_required_worker_vars_error() {
        let err = AppConfig::from_lookup(map_lookup(&[])).unwrap_err();
        assert!(err.to_string().contains("PROMPT_LLM_PROVIDER"));

        let err = AppConfig::from_lookup(map_lookup(&[("PROMPT_LLM_PROVIDER", "openai-compatible")]))
            .unwrap_err();
        assert!(err.to_string().contains("PROMPT_LLM_MODEL"));
    }

    #[test]
    fn detect_prompt_platform_maps_display_servers() {
        assert_eq!(
            detect_prompt_platform(DisplayServer::Wayland),
            PromptAgentPlatform::LinuxWayland
        );
        assert_eq!(
            detect_prompt_platform(DisplayServer::Windows),
            PromptAgentPlatform::Windows
        );
        assert_eq!(
            detect_prompt_platform(DisplayServer::Unknown),
            PromptAgentPlatform::Generic
        );
    }
}
