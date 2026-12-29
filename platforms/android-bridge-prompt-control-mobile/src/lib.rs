use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use agent_core::{DEFAULT_MAX_TOOL_CALLS_PER_TURN, DEFAULT_TOOL_EXECUTION_TIMEOUT, SessionGuardConfig};
use agent_tools::{CommonToolEnableConfig, CommonToolsConfig, PostActionFrameSpec};
use android_device_core::host::{AndroidDeviceHost, CoreSnapshotData};
use llm_client::{DEFAULT_GROUNDING_TIMEOUT, DEFAULT_LLM_TIMEOUT};
use platform_ports::{
    BrightnessInfo, ClickNodeResult, InstalledAppInfo, LaunchedAppInfo, SystemStatus,
    UiTreeSnapshot, VolumeInfo,
};
use prompt_agent::{
    DEFAULT_MAX_STEPS, DEFAULT_MAX_TRAJECTORY_IMAGES, PromptAgentConfig, PromptAgentEvent,
    PromptAgentPlatform, PromptTaskOutcome,
};

pub mod runtime;

use runtime::{PromptAndroidRuntimeCore, PromptMobileTaskParams};

uniffi::setup_scaffolding!();

#[path = "../../android-device-core/src/ffi_device_types.rs"]
pub mod ffi_device_types;
pub use ffi_device_types::*;

#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptTaskConfig {
    pub worker: AndroidLlmConfig,
    pub reflection: Option<AndroidLlmConfig>,
    pub grounding: Option<AndroidLlmConfig>,
    pub tavily_api_key: Option<String>,
    pub enabled_tools: AndroidToolsEnableConfig,
    pub max_steps: Option<u32>,
    pub max_trajectory_images: Option<u32>,
    pub enable_reflection: bool,
    pub max_tool_calls_per_turn: Option<u32>,
    pub tool_timeout_ms: Option<u64>,
}

impl fmt::Debug for PromptTaskConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PromptTaskConfig")
            .field("worker", &self.worker)
            .field("reflection", &self.reflection)
            .field("grounding", &self.grounding)
            .field(
                "tavily_api_key",
                &self.tavily_api_key.as_deref().map(|_| "[REDACTED]"),
            )
            .field("enabled_tools", &self.enabled_tools)
            .field("max_steps", &self.max_steps)
            .field("max_trajectory_images", &self.max_trajectory_images)
            .field("enable_reflection", &self.enable_reflection)
            .field("max_tool_calls_per_turn", &self.max_tool_calls_per_turn)
            .field("tool_timeout_ms", &self.tool_timeout_ms)
            .finish()
    }
}

impl PromptTaskConfig {
    /// Validate and convert this UniFFI task config into [`PromptMobileTaskParams`].
    pub fn to_task_params(&self) -> anyhow::Result<PromptMobileTaskParams> {
        let worker = self
            .worker
            .to_llm_client_config(DEFAULT_LLM_TIMEOUT)
            .map_err(|e| anyhow::anyhow!("invalid worker config: {e:#}"))?;
        let reflection = self
            .reflection
            .as_ref()
            .map(|c| {
                c.to_llm_client_config(DEFAULT_LLM_TIMEOUT)
                    .map_err(|e| anyhow::anyhow!("invalid reflection config: {e:#}"))
            })
            .transpose()?;
        let grounding = self
            .grounding
            .as_ref()
            .map(|c| {
                c.to_llm_client_config(DEFAULT_GROUNDING_TIMEOUT)
                    .map_err(|e| anyhow::anyhow!("invalid grounding config: {e:#}"))
            })
            .transpose()?;

        let tool_execution_timeout = match self.tool_timeout_ms {
            Some(0) => anyhow::bail!("tool_timeout_ms must be greater than zero"),
            Some(ms) => Duration::from_millis(ms),
            None => DEFAULT_TOOL_EXECUTION_TIMEOUT,
        };

        let tools_cfg = CommonToolsConfig {
            tavily_api_key: self
                .tavily_api_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            vlm: None,
            enabled_tools: CommonToolEnableConfig {
                web_search: self.enabled_tools.web_search,
                type_text: self.enabled_tools.type_text,
                clipboard: self.enabled_tools.clipboard,
                click_screen: self.enabled_tools.click_screen,
                scroll_screen: self.enabled_tools.scroll_screen,
                drag_screen: self.enabled_tools.drag_screen,
                system_control: self.enabled_tools.system_control,
            },
            include_desktop_paste_hints: false,
            post_action_frame: PostActionFrameSpec::HIGH_DETAIL,
        };

        let max_steps = match self.max_steps {
            Some(0) => anyhow::bail!("max_steps must be greater than zero"),
            Some(v) => v as usize,
            None => DEFAULT_MAX_STEPS,
        };
        let max_trajectory_images = match self.max_trajectory_images {
            Some(0) => anyhow::bail!("max_trajectory_images must be greater than zero"),
            Some(v) => v as usize,
            None => DEFAULT_MAX_TRAJECTORY_IMAGES,
        };
        let max_tool_calls_per_turn = match self.max_tool_calls_per_turn {
            Some(0) => anyhow::bail!("max_tool_calls_per_turn must be greater than zero"),
            Some(v) => v as usize,
            None => DEFAULT_MAX_TOOL_CALLS_PER_TURN,
        };

        let agent_cfg = PromptAgentConfig {
            platform: PromptAgentPlatform::Android,
            max_steps,
            max_trajectory_images,
            enable_reflection: self.enable_reflection,
            guard_config: SessionGuardConfig {
                max_tool_calls_per_turn,
                ..SessionGuardConfig::default()
            },
            tool_execution_timeout,
            ..PromptAgentConfig::default()
        };

        Ok(PromptMobileTaskParams {
            worker,
            reflection,
            grounding,
            tools_cfg,
            device_control_enabled: self.enabled_tools.device_control,
            agent_cfg,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PromptBridgeEvent {
    TaskStarted {
        instruction: String,
    },
    StepStarted {
        step: u32,
        max_steps: u32,
    },
    Reflection {
        step: u32,
        text: String,
    },
    AssistantMessage {
        step: u32,
        text: String,
    },
    ToolStarted {
        step: u32,
        tool: String,
        status_text: String,
    },
    ToolFinished {
        step: u32,
        tool: String,
        failed: bool,
        verified: Option<bool>,
        summary: String,
    },
    NoteSaved {
        step: u32,
        note: String,
    },
    GuardrailBlocked {
        step: u32,
        tool: String,
        reason: String,
        hard_stop: bool,
        message: String,
    },
    TaskCompleted {
        summary: String,
        steps_used: u32,
    },
    TaskFailed {
        reason: String,
        steps_used: u32,
    },
    TaskCancelled {
        steps_used: u32,
    },
    TaskMaxStepsReached {
        steps_used: u32,
        last_message: Option<String>,
    },
    TaskStoppedByGuardrail {
        reason: String,
        message: String,
        steps_used: u32,
    },
    TaskError {
        message: String,
        steps_used: u32,
    },
}

impl From<PromptAgentEvent> for PromptBridgeEvent {
    fn from(event: PromptAgentEvent) -> Self {
        match event {
            PromptAgentEvent::TaskStarted { instruction } => Self::TaskStarted { instruction },
            PromptAgentEvent::StepStarted { step, max_steps } => Self::StepStarted {
                step: step as u32,
                max_steps: max_steps as u32,
            },
            PromptAgentEvent::Reflection { step, text } => Self::Reflection {
                step: step as u32,
                text,
            },
            PromptAgentEvent::AssistantMessage { step, text } => Self::AssistantMessage {
                step: step as u32,
                text,
            },
            PromptAgentEvent::ToolStarted {
                step,
                tool,
                status_text,
            } => Self::ToolStarted {
                step: step as u32,
                tool,
                status_text,
            },
            PromptAgentEvent::ToolFinished {
                step,
                tool,
                failed,
                verified,
                summary,
            } => Self::ToolFinished {
                step: step as u32,
                tool,
                failed,
                verified,
                summary,
            },
            PromptAgentEvent::NoteSaved { step, note } => Self::NoteSaved {
                step: step as u32,
                note,
            },
            PromptAgentEvent::GuardrailBlocked {
                step,
                tool,
                reason,
                hard_stop,
                message,
            } => Self::GuardrailBlocked {
                step: step as u32,
                tool,
                reason: reason.as_str().to_string(),
                hard_stop,
                message,
            },
            PromptAgentEvent::TaskFinished(outcome) => match outcome {
                PromptTaskOutcome::Completed {
                    summary,
                    steps_used,
                } => Self::TaskCompleted {
                    summary,
                    steps_used: steps_used as u32,
                },
                PromptTaskOutcome::Failed { reason, steps_used } => Self::TaskFailed {
                    reason,
                    steps_used: steps_used as u32,
                },
                PromptTaskOutcome::Cancelled { steps_used } => Self::TaskCancelled {
                    steps_used: steps_used as u32,
                },
                PromptTaskOutcome::MaxStepsReached {
                    steps_used,
                    last_message,
                } => Self::TaskMaxStepsReached {
                    steps_used: steps_used as u32,
                    last_message,
                },
                PromptTaskOutcome::StoppedByGuardrail {
                    reason,
                    message,
                    steps_used,
                } => Self::TaskStoppedByGuardrail {
                    reason: reason.as_str().to_string(),
                    message,
                    steps_used: steps_used as u32,
                },
                PromptTaskOutcome::Error {
                    message,
                    steps_used,
                } => Self::TaskError {
                    message,
                    steps_used: steps_used as u32,
                },
            },
        }
    }
}

#[uniffi::export(callback_interface)]
pub trait PromptHostCallback: Send + Sync {
    fn tap(&self, x: f64, y: f64, button: String, double_click: bool) -> Result<(), BridgeError>;
    fn scroll(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        direction: String,
        ticks: u32,
    ) -> Result<(), BridgeError>;
    fn drag(&self, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> Result<(), BridgeError>;
    fn capture_snapshot(
        &self,
        max_dimension: u32,
        jpeg_quality: u8,
    ) -> Result<AndroidSnapshotData, BridgeError>;
    fn type_text(&self, text: String) -> Result<(), BridgeError>;
    fn clipboard_get(&self) -> Result<Option<String>, BridgeError>;
    fn clipboard_set(&self, text: String) -> Result<(), BridgeError>;
    fn clipboard_clear(&self) -> Result<(), BridgeError>;
    fn get_brightness(&self) -> Result<AndroidBrightnessInfo, BridgeError>;
    fn set_brightness(&self, percent: u8) -> Result<AndroidBrightnessInfo, BridgeError>;
    fn get_volume(&self) -> Result<AndroidVolumeInfo, BridgeError>;
    fn set_volume(&self, percent: u8) -> Result<AndroidVolumeInfo, BridgeError>;
    fn set_mute(&self, muted: Option<bool>) -> Result<AndroidVolumeInfo, BridgeError>;
    fn media_action(&self, action: String) -> Result<(), BridgeError>;
    fn get_system_status(&self) -> Result<AndroidSystemStatus, BridgeError>;
    fn device_navigate(&self, action: String) -> Result<(), BridgeError>;
    fn device_open_app(&self, query: String) -> Result<AndroidLaunchedAppInfo, BridgeError>;
    fn device_list_apps(
        &self,
        filter: Option<String>,
        limit: u32,
    ) -> Result<Vec<AndroidInstalledAppInfo>, BridgeError>;
    fn device_open_settings(&self, target: String) -> Result<(), BridgeError>;
    fn device_inspect_ui(
        &self,
        query: Option<String>,
        max_nodes: u32,
    ) -> Result<AndroidUiTreeSnapshot, BridgeError>;
    fn device_click_node(
        &self,
        snapshot_id: Option<u64>,
        node_id: Option<u32>,
        query: Option<String>,
        long_click: bool,
    ) -> Result<AndroidClickNodeResult, BridgeError>;
    fn on_event(&self, event: PromptBridgeEvent);
}

struct PromptHostAdapter(Arc<dyn PromptHostCallback>);

impl AndroidDeviceHost for PromptHostAdapter {
    fn tap(&self, x: f64, y: f64, button: String, double_click: bool) -> anyhow::Result<()> {
        self.0
            .tap(x, y, button, double_click)
            .map_err(Into::into)
    }

    fn scroll(
        &self,
        x: Option<f64>,
        y: Option<f64>,
        direction: String,
        ticks: u32,
    ) -> anyhow::Result<()> {
        self.0
            .scroll(x, y, direction, ticks)
            .map_err(Into::into)
    }

    fn drag(&self, from_x: f64, from_y: f64, to_x: f64, to_y: f64) -> anyhow::Result<()> {
        self.0.drag(from_x, from_y, to_x, to_y).map_err(Into::into)
    }

    fn capture_snapshot(
        &self,
        max_dimension: u32,
        jpeg_quality: u8,
    ) -> anyhow::Result<CoreSnapshotData> {
        self.0
            .capture_snapshot(max_dimension, jpeg_quality)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn type_text(&self, text: String) -> anyhow::Result<()> {
        self.0.type_text(text).map_err(Into::into)
    }

    fn clipboard_get(&self) -> anyhow::Result<Option<String>> {
        self.0.clipboard_get().map_err(Into::into)
    }

    fn clipboard_set(&self, text: String) -> anyhow::Result<()> {
        self.0.clipboard_set(text).map_err(Into::into)
    }

    fn clipboard_clear(&self) -> anyhow::Result<()> {
        self.0.clipboard_clear().map_err(Into::into)
    }

    fn get_brightness(&self) -> anyhow::Result<BrightnessInfo> {
        self.0
            .get_brightness()
            .map(Into::into)
            .map_err(Into::into)
    }

    fn set_brightness(&self, percent: u8) -> anyhow::Result<BrightnessInfo> {
        self.0
            .set_brightness(percent)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn get_volume(&self) -> anyhow::Result<VolumeInfo> {
        self.0.get_volume().map(Into::into).map_err(Into::into)
    }

    fn set_volume(&self, percent: u8) -> anyhow::Result<VolumeInfo> {
        self.0
            .set_volume(percent)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn set_mute(&self, muted: Option<bool>) -> anyhow::Result<VolumeInfo> {
        self.0.set_mute(muted).map(Into::into).map_err(Into::into)
    }

    fn media_action(&self, action: String) -> anyhow::Result<()> {
        self.0.media_action(action).map_err(Into::into)
    }

    fn get_system_status(&self) -> anyhow::Result<SystemStatus> {
        self.0
            .get_system_status()
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_navigate(&self, action: String) -> anyhow::Result<()> {
        self.0.device_navigate(action).map_err(Into::into)
    }

    fn device_open_app(&self, query: String) -> anyhow::Result<LaunchedAppInfo> {
        self.0
            .device_open_app(query)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_list_apps(
        &self,
        filter: Option<String>,
        limit: u32,
    ) -> anyhow::Result<Vec<InstalledAppInfo>> {
        let apps = self.0.device_list_apps(filter, limit)?;
        Ok(apps.into_iter().map(Into::into).collect())
    }

    fn device_open_settings(&self, target: String) -> anyhow::Result<()> {
        self.0.device_open_settings(target).map_err(Into::into)
    }

    fn device_inspect_ui(
        &self,
        query: Option<String>,
        max_nodes: u32,
    ) -> anyhow::Result<UiTreeSnapshot> {
        self.0
            .device_inspect_ui(query, max_nodes)
            .map(Into::into)
            .map_err(Into::into)
    }

    fn device_click_node(
        &self,
        snapshot_id: Option<u64>,
        node_id: Option<u32>,
        query: Option<String>,
        long_click: bool,
    ) -> anyhow::Result<ClickNodeResult> {
        self.0
            .device_click_node(snapshot_id, node_id, query, long_click)
            .map(Into::into)
            .map_err(Into::into)
    }
}

#[derive(uniffi::Object)]
pub struct PromptAndroidRuntime {
    core: PromptAndroidRuntimeCore,
}

#[uniffi::export]
impl PromptAndroidRuntime {
    #[uniffi::constructor]
    pub fn new(host: Box<dyn PromptHostCallback>) -> Result<Arc<Self>, BridgeError> {
        let host_arc: Arc<dyn PromptHostCallback> = Arc::from(host);
        let adapter = Arc::new(PromptHostAdapter(Arc::clone(&host_arc)));
        let event_host = Arc::clone(&host_arc);
        let core = PromptAndroidRuntimeCore::new(
            adapter,
            Arc::new(move |event| event_host.on_event(event.into())),
        )
        .map_err(BridgeError::from)?;
        Ok(Arc::new(Self { core }))
    }

    // UniFFI requires owned record parameters on exported methods.
    #[allow(clippy::needless_pass_by_value)]
    pub fn run_task(
        &self,
        instruction: String,
        config: PromptTaskConfig,
    ) -> Result<(), BridgeError> {
        let params = config.to_task_params().map_err(BridgeError::from)?;
        self.core
            .run_task(instruction, params)
            .map_err(BridgeError::from)
    }

    pub fn cancel_task(&self) {
        self.core.cancel_task();
    }

    pub fn is_running(&self) -> bool {
        self.core.is_running()
    }
}

#[cfg(target_os = "android")]
const ANDROID_LOG_TAG: &str = "prompt-control-mobile";

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_bridge_NativeBridge_nativeInitAndroidContext(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JObject<'_>,
    _app_context: jni::objects::JObject<'_>,
) -> jni::sys::jboolean {
    android_device_core::jni_init::init_android_logging_and_tls(ANDROID_LOG_TAG);
    jni::sys::JNI_TRUE
}

#[cfg(test)]
mod tests {
    use agent_core::GuardBlockReason;

    use super::*;

    fn sample_config() -> PromptTaskConfig {
        PromptTaskConfig {
            worker: AndroidLlmConfig {
                provider: "google-ai-studio".to_string(),
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("secret-worker-key".to_string()),
                timeout_ms: Some(15_000),
            },
            reflection: Some(AndroidLlmConfig {
                provider: "openai-compatible".to_string(),
                base_url: Some("http://127.0.0.1:8080/v1".to_string()),
                model: "reflector".to_string(),
                api_key: Some("secret-reflection-key".to_string()),
                timeout_ms: None,
            }),
            grounding: Some(AndroidLlmConfig {
                provider: "gemini-platform-express".to_string(),
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("secret-grounding-key".to_string()),
                timeout_ms: None,
            }),
            tavily_api_key: Some("secret-tavily-key".to_string()),
            enabled_tools: AndroidToolsEnableConfig::default(),
            max_steps: Some(12),
            max_trajectory_images: Some(4),
            enable_reflection: true,
            max_tool_calls_per_turn: Some(25),
            tool_timeout_ms: Some(30_000),
        }
    }

    #[test]
    fn prompt_task_config_debug_redacts_all_secrets() {
        let cfg = sample_config();
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("secret-worker-key"));
        assert!(!dbg.contains("secret-reflection-key"));
        assert!(!dbg.contains("secret-grounding-key"));
        assert!(!dbg.contains("secret-tavily-key"));
        assert!(dbg.contains("Some(\"[REDACTED]\")"));
    }

    #[test]
    fn prompt_task_config_validates_timeouts_and_tavily() {
        let valid = sample_config().to_task_params().unwrap();
        assert_eq!(valid.agent_cfg.platform, PromptAgentPlatform::Android);
        assert_eq!(valid.agent_cfg.max_steps, 12);
        assert_eq!(valid.agent_cfg.max_trajectory_images, 4);
        assert_eq!(valid.agent_cfg.guard_config.max_tool_calls_per_turn, 25);
        assert_eq!(
            valid.agent_cfg.tool_execution_timeout,
            Duration::from_millis(30_000)
        );
        assert!(valid.device_control_enabled);
        assert_eq!(
            valid.tools_cfg.post_action_frame,
            PostActionFrameSpec::HIGH_DETAIL
        );

        let mut zero_worker = sample_config();
        zero_worker.worker.timeout_ms = Some(0);
        assert!(
            zero_worker
                .to_task_params()
                .err()
                .unwrap()
                .to_string()
                .contains("timeout_ms")
        );

        let mut zero_tool = sample_config();
        zero_tool.tool_timeout_ms = Some(0);
        assert!(
            zero_tool
                .to_task_params()
                .err()
                .unwrap()
                .to_string()
                .contains("tool_timeout_ms")
        );

        // Missing tavily_api_key with web_search enabled fails eagerly in run_task.
        struct NoopHost;
        impl AndroidDeviceHost for NoopHost {
            fn tap(&self, _x: f64, _y: f64, _b: String, _d: bool) -> anyhow::Result<()> {
                Ok(())
            }
            fn scroll(
                &self,
                _x: Option<f64>,
                _y: Option<f64>,
                _d: String,
                _t: u32,
            ) -> anyhow::Result<()> {
                Ok(())
            }
            fn drag(&self, _fx: f64, _fy: f64, _tx: f64, _ty: f64) -> anyhow::Result<()> {
                Ok(())
            }
            fn capture_snapshot(&self, _m: u32, _q: u8) -> anyhow::Result<CoreSnapshotData> {
                anyhow::bail!("unused")
            }
            fn type_text(&self, _t: String) -> anyhow::Result<()> {
                Ok(())
            }
            fn clipboard_get(&self) -> anyhow::Result<Option<String>> {
                Ok(None)
            }
            fn clipboard_set(&self, _t: String) -> anyhow::Result<()> {
                Ok(())
            }
            fn clipboard_clear(&self) -> anyhow::Result<()> {
                Ok(())
            }
            fn get_brightness(&self) -> anyhow::Result<BrightnessInfo> {
                anyhow::bail!("unused")
            }
            fn set_brightness(&self, _p: u8) -> anyhow::Result<BrightnessInfo> {
                anyhow::bail!("unused")
            }
            fn get_volume(&self) -> anyhow::Result<VolumeInfo> {
                anyhow::bail!("unused")
            }
            fn set_volume(&self, _p: u8) -> anyhow::Result<VolumeInfo> {
                anyhow::bail!("unused")
            }
            fn set_mute(&self, _m: Option<bool>) -> anyhow::Result<VolumeInfo> {
                anyhow::bail!("unused")
            }
            fn media_action(&self, _a: String) -> anyhow::Result<()> {
                Ok(())
            }
            fn get_system_status(&self) -> anyhow::Result<SystemStatus> {
                anyhow::bail!("unused")
            }
            fn device_navigate(&self, _a: String) -> anyhow::Result<()> {
                Ok(())
            }
            fn device_open_app(&self, _q: String) -> anyhow::Result<LaunchedAppInfo> {
                anyhow::bail!("unused")
            }
            fn device_list_apps(
                &self,
                _f: Option<String>,
                _l: u32,
            ) -> anyhow::Result<Vec<InstalledAppInfo>> {
                Ok(vec![])
            }
            fn device_open_settings(&self, _t: String) -> anyhow::Result<()> {
                Ok(())
            }
            fn device_inspect_ui(
                &self,
                _q: Option<String>,
                _m: u32,
            ) -> anyhow::Result<UiTreeSnapshot> {
                anyhow::bail!("unused")
            }
            fn device_click_node(
                &self,
                _s: Option<u64>,
                _n: Option<u32>,
                _q: Option<String>,
                _l: bool,
            ) -> anyhow::Result<ClickNodeResult> {
                anyhow::bail!("unused")
            }
        }

        let core = PromptAndroidRuntimeCore::new(Arc::new(NoopHost), Arc::new(|_| {})).unwrap();
        let mut missing_tavily = sample_config();
        missing_tavily.tavily_api_key = None;
        let params = missing_tavily.to_task_params().unwrap();
        assert_eq!(params.tools_cfg.tavily_api_key, None);
        let err = core.run_task("search something".to_string(), params).unwrap_err();
        assert!(err.to_string().contains("tavily_api_key"));
        assert!(!core.is_running());

        // Whitespace-only tavily_api_key normalizes to None and fails cleanly when web_search is enabled.
        let mut blank_tavily = sample_config();
        blank_tavily.tavily_api_key = Some("   ".to_string());
        let blank_params = blank_tavily.to_task_params().unwrap();
        assert_eq!(blank_params.tools_cfg.tavily_api_key, None);
        let err_blank = core
            .run_task("search something".to_string(), blank_params)
            .unwrap_err();
        assert!(err_blank.to_string().contains("tavily_api_key"));
        assert!(!core.is_running());

        // Whitespace-only tavily_api_key is ignored when web_search is disabled.
        let mut blank_disabled = sample_config();
        blank_disabled.tavily_api_key = Some("   ".to_string());
        blank_disabled.enabled_tools.web_search = false;
        let blank_disabled_params = blank_disabled.to_task_params().unwrap();
        assert_eq!(blank_disabled_params.tools_cfg.tavily_api_key, None);
    }

    #[test]
    fn prompt_bridge_event_maps_all_variants() {
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskStarted {
                instruction: "hi".to_string()
            }),
            PromptBridgeEvent::TaskStarted {
                instruction: "hi".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::StepStarted {
                step: 1,
                max_steps: 5
            }),
            PromptBridgeEvent::StepStarted {
                step: 1,
                max_steps: 5
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::Reflection {
                step: 2,
                text: "ok".to_string()
            }),
            PromptBridgeEvent::Reflection {
                step: 2,
                text: "ok".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::AssistantMessage {
                step: 2,
                text: "msg".to_string()
            }),
            PromptBridgeEvent::AssistantMessage {
                step: 2,
                text: "msg".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::ToolStarted {
                step: 2,
                tool: "device_control".to_string(),
                status_text: "busy".to_string()
            }),
            PromptBridgeEvent::ToolStarted {
                step: 2,
                tool: "device_control".to_string(),
                status_text: "busy".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::ToolFinished {
                step: 2,
                tool: "device_control".to_string(),
                failed: false,
                verified: Some(true),
                summary: "ok".to_string()
            }),
            PromptBridgeEvent::ToolFinished {
                step: 2,
                tool: "device_control".to_string(),
                failed: false,
                verified: Some(true),
                summary: "ok".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::NoteSaved {
                step: 2,
                note: "memo".to_string()
            }),
            PromptBridgeEvent::NoteSaved {
                step: 2,
                note: "memo".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::GuardrailBlocked {
                step: 3,
                tool: "click_screen".to_string(),
                reason: GuardBlockReason::BudgetExhausted,
                hard_stop: true,
                message: "budget".to_string()
            }),
            PromptBridgeEvent::GuardrailBlocked {
                step: 3,
                tool: "click_screen".to_string(),
                reason: "budget_exhausted".to_string(),
                hard_stop: true,
                message: "budget".to_string()
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(
                PromptTaskOutcome::Completed {
                    summary: "done".to_string(),
                    steps_used: 3
                }
            )),
            PromptBridgeEvent::TaskCompleted {
                summary: "done".to_string(),
                steps_used: 3
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(PromptTaskOutcome::Failed {
                reason: "no".to_string(),
                steps_used: 2
            })),
            PromptBridgeEvent::TaskFailed {
                reason: "no".to_string(),
                steps_used: 2
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(
                PromptTaskOutcome::Cancelled { steps_used: 1 }
            )),
            PromptBridgeEvent::TaskCancelled { steps_used: 1 }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(
                PromptTaskOutcome::MaxStepsReached {
                    steps_used: 5,
                    last_message: Some("last".to_string())
                }
            )),
            PromptBridgeEvent::TaskMaxStepsReached {
                steps_used: 5,
                last_message: Some("last".to_string())
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(
                PromptTaskOutcome::StoppedByGuardrail {
                    reason: GuardBlockReason::ScreenStagnant,
                    message: "stuck".to_string(),
                    steps_used: 4
                }
            )),
            PromptBridgeEvent::TaskStoppedByGuardrail {
                reason: "screen_stagnant".to_string(),
                message: "stuck".to_string(),
                steps_used: 4
            }
        );
        assert_eq!(
            PromptBridgeEvent::from(PromptAgentEvent::TaskFinished(PromptTaskOutcome::Error {
                message: "err".to_string(),
                steps_used: 1
            })),
            PromptBridgeEvent::TaskError {
                message: "err".to_string(),
                steps_used: 1
            }
        );
    }
}
