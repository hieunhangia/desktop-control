use std::time::Duration;

use agent_core::{BoxFuture, DEFAULT_TOOL_EXECUTION_TIMEOUT, GuardBlockReason, SessionGuardConfig};
use platform_ports::{DEFAULT_VLM_JPEG_QUALITY, DEFAULT_VLM_MAX_DIMENSION};

pub const DEFAULT_MAX_STEPS: usize = 20;
pub const MIN_MAX_STEPS: usize = 1;
pub const MAX_MAX_STEPS: usize = 200;

pub const DEFAULT_MAX_TRAJECTORY_IMAGES: usize = 8;
pub const MIN_MAX_TRAJECTORY_IMAGES: usize = 1;
pub const MAX_MAX_TRAJECTORY_IMAGES: usize = 32;

pub const DEFAULT_MAX_FORMAT_RETRIES: usize = 2;
pub const MAX_MAX_FORMAT_RETRIES: usize = 5;

pub const DEFAULT_WORKER_MAX_TOKENS: u32 = 2048;
pub const DEFAULT_REFLECTION_MAX_TOKENS: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptAgentPlatform {
    LinuxWayland,
    Windows,
    Android,
    #[default]
    Generic,
}

impl PromptAgentPlatform {
    pub fn as_prompt_label(self) -> &'static str {
        match self {
            Self::LinuxWayland => "Linux (Wayland)",
            Self::Windows => "Windows",
            Self::Android => "Android",
            Self::Generic => "Generic",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PromptAgentConfig {
    pub platform: PromptAgentPlatform,
    pub max_steps: usize,
    pub max_trajectory_images: usize,
    pub enable_reflection: bool,
    pub max_format_retries: usize,
    pub worker_temperature: Option<f32>,
    pub worker_max_tokens: Option<u32>,
    pub reflection_max_tokens: Option<u32>,
    pub screenshot_max_dimension: u32,
    pub screenshot_jpeg_quality: u8,
    pub guard_config: SessionGuardConfig,
    pub tool_execution_timeout: Duration,
}

impl Default for PromptAgentConfig {
    fn default() -> Self {
        Self {
            platform: PromptAgentPlatform::Generic,
            max_steps: DEFAULT_MAX_STEPS,
            max_trajectory_images: DEFAULT_MAX_TRAJECTORY_IMAGES,
            enable_reflection: true,
            max_format_retries: DEFAULT_MAX_FORMAT_RETRIES,
            worker_temperature: Some(0.0),
            worker_max_tokens: Some(DEFAULT_WORKER_MAX_TOKENS),
            reflection_max_tokens: Some(DEFAULT_REFLECTION_MAX_TOKENS),
            screenshot_max_dimension: DEFAULT_VLM_MAX_DIMENSION,
            screenshot_jpeg_quality: DEFAULT_VLM_JPEG_QUALITY,
            guard_config: SessionGuardConfig::default(),
            tool_execution_timeout: DEFAULT_TOOL_EXECUTION_TIMEOUT,
        }
    }
}

impl PromptAgentConfig {
    pub fn sanitized(self) -> Self {
        Self {
            platform: self.platform,
            max_steps: self.max_steps.clamp(MIN_MAX_STEPS, MAX_MAX_STEPS),
            max_trajectory_images: self
                .max_trajectory_images
                .clamp(MIN_MAX_TRAJECTORY_IMAGES, MAX_MAX_TRAJECTORY_IMAGES),
            enable_reflection: self.enable_reflection,
            max_format_retries: self.max_format_retries.clamp(0, MAX_MAX_FORMAT_RETRIES),
            worker_temperature: self.worker_temperature,
            worker_max_tokens: self.worker_max_tokens,
            reflection_max_tokens: self.reflection_max_tokens,
            screenshot_max_dimension: self.screenshot_max_dimension.max(1),
            screenshot_jpeg_quality: self.screenshot_jpeg_quality.clamp(1, 100),
            guard_config: self.guard_config.sanitized(),
            tool_execution_timeout: self.tool_execution_timeout,
        }
    }
}

pub trait ContextProvider: Send + Sync {
    fn current_context<'a>(&'a self) -> BoxFuture<'a, Option<String>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptAgentEvent {
    TaskStarted {
        instruction: String,
    },
    StepStarted {
        step: usize,
        max_steps: usize,
    },
    Reflection {
        step: usize,
        text: String,
    },
    AssistantMessage {
        step: usize,
        text: String,
    },
    ToolStarted {
        step: usize,
        tool: String,
        status_text: String,
    },
    ToolFinished {
        step: usize,
        tool: String,
        failed: bool,
        verified: Option<bool>,
        summary: String,
    },
    NoteSaved {
        step: usize,
        note: String,
    },
    GuardrailBlocked {
        step: usize,
        tool: String,
        reason: GuardBlockReason,
        hard_stop: bool,
        message: String,
    },
    TaskFinished(PromptTaskOutcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptTaskOutcome {
    Completed {
        summary: String,
        steps_used: usize,
    },
    Failed {
        reason: String,
        steps_used: usize,
    },
    Cancelled {
        steps_used: usize,
    },
    MaxStepsReached {
        steps_used: usize,
        last_message: Option<String>,
    },
    StoppedByGuardrail {
        reason: GuardBlockReason,
        message: String,
        steps_used: usize,
    },
    Error {
        message: String,
        steps_used: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_sanitizes_numeric_bounds() {
        let low = PromptAgentConfig {
            max_steps: 0,
            max_trajectory_images: 0,
            max_format_retries: 0,
            screenshot_max_dimension: 0,
            screenshot_jpeg_quality: 0,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(low.max_steps, MIN_MAX_STEPS);
        assert_eq!(low.max_trajectory_images, MIN_MAX_TRAJECTORY_IMAGES);
        assert_eq!(low.max_format_retries, 0);
        assert_eq!(low.screenshot_max_dimension, 1);
        assert_eq!(low.screenshot_jpeg_quality, 1);

        let high = PromptAgentConfig {
            max_steps: 999,
            max_trajectory_images: 100,
            max_format_retries: 99,
            screenshot_jpeg_quality: 255,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(high.max_steps, MAX_MAX_STEPS);
        assert_eq!(high.max_trajectory_images, MAX_MAX_TRAJECTORY_IMAGES);
        assert_eq!(high.max_format_retries, MAX_MAX_FORMAT_RETRIES);
        assert_eq!(high.screenshot_jpeg_quality, 100);
    }

    #[test]
    fn platform_labels_are_non_empty() {
        for p in [
            PromptAgentPlatform::LinuxWayland,
            PromptAgentPlatform::Windows,
            PromptAgentPlatform::Android,
            PromptAgentPlatform::Generic,
        ] {
            assert!(!p.as_prompt_label().is_empty());
        }
    }
}
