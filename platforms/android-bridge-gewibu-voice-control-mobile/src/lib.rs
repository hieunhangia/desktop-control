use std::fmt;
use std::path::Path;
use std::sync::Arc;

use android_bridge_core::llm_grounding::MobileGroundingConfig;
use android_bridge_core::runtime::AndroidRuntimeCore;
use live_session::PlatformPromptProfile;
use session_runtime::{CoreSessionConfig, DEFAULT_VOICE_FX_PRESET, VoiceFxSettings};

pub mod avatar_engine;
#[cfg(target_os = "android")]
mod avatar_renderer;

use avatar_engine::{
    AvatarCatalogSummary, AvatarStatusSnapshot, MobileAvatarEngine,
};

uniffi::setup_scaffolding!();

#[path = "../../android-bridge-core/src/ffi_common.rs"]
pub mod ffi_common;
pub use ffi_common::*;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidAvatarModelEntry {
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidAvatarCatalogInfo {
    pub models: Vec<AndroidAvatarModelEntry>,
    pub has_required_idle_vrma: bool,
    pub action_clips: Vec<String>,
    pub error: Option<String>,
}

impl From<AvatarCatalogSummary> for AndroidAvatarCatalogInfo {
    fn from(summary: AvatarCatalogSummary) -> Self {
        Self {
            models: summary
                .models
                .into_iter()
                .map(|m| AndroidAvatarModelEntry {
                    label: m.label,
                    kind: m.kind,
                })
                .collect(),
            has_required_idle_vrma: summary.has_required_idle_vrma,
            action_clips: summary.action_clips,
            error: summary.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AndroidAvatarStatus {
    pub ready: bool,
    pub active_model_label: Option<String>,
    pub active_model_kind: Option<String>,
    pub has_required_idle_vrma: bool,
    pub error: Option<String>,
}

impl From<AvatarStatusSnapshot> for AndroidAvatarStatus {
    fn from(snap: AvatarStatusSnapshot) -> Self {
        Self {
            ready: snap.ready,
            active_model_label: snap.active_model_label,
            active_model_kind: snap.active_model_kind,
            has_required_idle_vrma: snap.has_required_idle_vrma,
            error: snap.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AndroidVoiceFxConfig {
    pub preset: String,
    pub pitch_semitones: Option<f32>,
    pub formant_brightness: Option<f32>,
    pub chest_cut_db: Option<f32>,
}

impl Default for AndroidVoiceFxConfig {
    fn default() -> Self {
        Self {
            preset: DEFAULT_VOICE_FX_PRESET.to_string(),
            pitch_semitones: None,
            formant_brightness: None,
            chest_cut_db: None,
        }
    }
}

impl From<&AndroidVoiceFxConfig> for VoiceFxSettings {
    fn from(cfg: &AndroidVoiceFxConfig) -> Self {
        Self {
            preset: cfg.preset.clone(),
            pitch_semitones: cfg.pitch_semitones,
            formant_brightness: cfg.formant_brightness,
            chest_cut_db: cfg.chest_cut_db,
        }
    }
}

#[derive(Clone, PartialEq, uniffi::Record)]
pub struct AndroidSessionConfig {
    pub gemini_api_key: String,
    pub gemini_ws_url: Option<String>,
    pub voice: Option<String>,
    pub thinking_level: Option<String>,
    pub media_resolution: Option<String>,
    pub voice_fx: AndroidVoiceFxConfig,
    pub max_tool_calls_per_turn: Option<u32>,
    pub enabled_tools: AndroidToolsEnableConfig,
    pub enable_session_resumption: bool,
    pub initial_screen_active: bool,
    pub greet_on_connect: bool,
    pub enable_audio: bool,
    pub tavily_api_key: Option<String>,
    pub grounding: Option<AndroidGroundingConfig>,
}

impl fmt::Debug for AndroidSessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AndroidSessionConfig")
            .field("gemini_api_key", &"[REDACTED]")
            .field("gemini_ws_url", &self.gemini_ws_url)
            .field("voice", &self.voice)
            .field("thinking_level", &self.thinking_level)
            .field("media_resolution", &self.media_resolution)
            .field("voice_fx", &self.voice_fx)
            .field("max_tool_calls_per_turn", &self.max_tool_calls_per_turn)
            .field("enabled_tools", &self.enabled_tools)
            .field("enable_session_resumption", &self.enable_session_resumption)
            .field("initial_screen_active", &self.initial_screen_active)
            .field("greet_on_connect", &self.greet_on_connect)
            .field("enable_audio", &self.enable_audio)
            .field(
                "tavily_api_key",
                &self.tavily_api_key.as_deref().map(|_| "[REDACTED]"),
            )
            .field("grounding", &self.grounding)
            .finish()
    }
}

impl Default for AndroidSessionConfig {
    fn default() -> Self {
        Self {
            gemini_api_key: String::new(),
            gemini_ws_url: None,
            voice: Some(variant_gewibu_voice_control::DEFAULT_VOICE.to_string()),
            thinking_level: Some("minimal".to_string()),
            media_resolution: Some("medium".to_string()),
            voice_fx: AndroidVoiceFxConfig::default(),
            max_tool_calls_per_turn: Some(live_session::DEFAULT_MAX_TOOL_CALLS_PER_TURN as u32),
            enabled_tools: AndroidToolsEnableConfig::default(),
            enable_session_resumption: true,
            initial_screen_active: true,
            greet_on_connect: true,
            enable_audio: true,
            tavily_api_key: None,
            grounding: None,
        }
    }
}

impl AndroidSessionConfig {
    /// Convert the optional mobile grounding configuration into [`MobileGroundingConfig`].
    pub fn to_grounding_config(&self) -> anyhow::Result<Option<MobileGroundingConfig>> {
        self.grounding
            .as_ref()
            .map(AndroidGroundingConfig::to_mobile_grounding_config)
            .transpose()
    }

    /// Convert this typed UniFFI config into the canonical [`CoreSessionConfig`].
    pub fn to_core_config(&self) -> anyhow::Result<CoreSessionConfig> {
        let voice = self
            .voice
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(variant_gewibu_voice_control::DEFAULT_VOICE)
            .to_string();
        Ok(CoreSessionConfig {
            gemini_api_key: self.gemini_api_key.clone(),
            gemini_ws_url: self.gemini_ws_url.clone(),
            voice: Some(voice),
            thinking_level: self.thinking_level.clone(),
            media_resolution: self.media_resolution.clone(),
            voice_fx: VoiceFxSettings::from(&self.voice_fx),
            max_tool_calls_per_turn: self.max_tool_calls_per_turn.map(|v| v as usize),
            enabled_tools: agent_tools::CommonToolEnableConfig {
                web_search: self.enabled_tools.web_search,
                type_text: self.enabled_tools.type_text,
                clipboard: self.enabled_tools.clipboard,
                click_screen: self.enabled_tools.click_screen,
                scroll_screen: self.enabled_tools.scroll_screen,
                drag_screen: self.enabled_tools.drag_screen,
                system_control: self.enabled_tools.system_control,
            },
            enable_session_resumption: self.enable_session_resumption,
            initial_screen_active: self.initial_screen_active,
            greet_on_connect: self.greet_on_connect,
            enable_audio: self.enable_audio,
            tavily_api_key: self.tavily_api_key.clone(),
            vlm: None,
            include_desktop_paste_hints: false,
        })
    }
}

#[derive(uniffi::Object)]
pub struct AndroidRuntime {
    core: AndroidRuntimeCore,
    avatar_engine: Arc<MobileAvatarEngine>,
}

#[uniffi::export]
impl AndroidRuntime {
    #[uniffi::constructor]
    pub fn new(host: Box<dyn AndroidHostCallback>) -> Result<Arc<Self>, BridgeError> {
        let adapter = Arc::new(HostCallbackAdapter(Arc::from(host)));
        let avatar_engine = Arc::new(MobileAvatarEngine::new());
        let core = AndroidRuntimeCore::with_hooks(
            adapter,
            PlatformPromptProfile::android(variant_gewibu_voice_control::PROMPT_PERSONA),
            Arc::clone(&avatar_engine) as Arc<dyn android_bridge_core::runtime::AndroidSessionHooks>,
        )
        .map_err(BridgeError::from)?;
        #[cfg(target_os = "android")]
        avatar_renderer::register_active_engine(&avatar_engine);
        Ok(Arc::new(Self {
            core,
            avatar_engine,
        }))
    }

    // UniFFI requires owned `String` parameters on exported methods.
    #[allow(clippy::needless_pass_by_value)]
    pub fn configure_avatar(
        &self,
        avatar_dir: String,
        selected_model: Option<String>,
    ) -> AndroidAvatarStatus {
        self.avatar_engine
            .configure(Path::new(&avatar_dir), selected_model.as_deref())
            .into()
    }

    // UniFFI requires owned `String` parameters on exported methods.
    #[allow(clippy::needless_pass_by_value)]
    pub fn list_avatar_models(&self, avatar_dir: String) -> AndroidAvatarCatalogInfo {
        MobileAvatarEngine::list_models(Path::new(&avatar_dir)).into()
    }

    pub fn get_avatar_status(&self) -> AndroidAvatarStatus {
        self.avatar_engine.status().into()
    }

    pub fn clear_avatar(&self) {
        self.avatar_engine.clear();
    }

    // UniFFI requires owned record parameters on exported methods.
    #[allow(clippy::needless_pass_by_value)]
    pub fn start_session(&self, config: AndroidSessionConfig) -> Result<(), BridgeError> {
        let core_cfg = config.to_core_config().map_err(BridgeError::from)?;
        let grounding = config.to_grounding_config().map_err(BridgeError::from)?;
        self.core
            .start_session(core_cfg, config.enabled_tools.device_control, grounding)
            .map_err(BridgeError::from)
    }

    pub fn stop_session(&self) {
        self.core.stop_session();
    }

    pub fn is_running(&self) -> bool {
        self.core.is_running()
    }

    pub fn set_mic_muted(&self, muted: bool) -> Result<(), BridgeError> {
        self.core.set_mic_muted(muted).map_err(BridgeError::from)
    }

    pub fn set_screen_active(&self, active: bool) -> Result<(), BridgeError> {
        self.core
            .set_screen_active(active)
            .map_err(BridgeError::from)
    }

    // UniFFI requires owned `String` parameters on exported methods.
    #[allow(clippy::needless_pass_by_value)]
    pub fn send_video_frame(&self, mime_type: String, data: Vec<u8>) -> Result<bool, BridgeError> {
        self.core
            .send_video_frame(mime_type, data)
            .map_err(BridgeError::from)
    }

    pub fn send_text(&self, text: String) -> Result<(), BridgeError> {
        self.core.send_text(text).map_err(BridgeError::from)
    }

    pub fn cancel_active_tools(&self) -> Result<(), BridgeError> {
        self.core.cancel_active_tools().map_err(BridgeError::from)
    }
}

#[cfg(target_os = "android")]
const ANDROID_LOG_TAG: &str = "gewibu-voice-control-mobile";

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_gehihi_android_bridge_NativeBridge_nativeInitAndroidContext(
    env: jni::JNIEnv<'_>,
    _class: jni::objects::JObject<'_>,
    app_context: jni::objects::JObject<'_>,
) -> jni::sys::jboolean {
    android_bridge_core::jni_init::init_android_context(
        env,
        app_context,
        ANDROID_LOG_TAG,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_fx_config_defaults_and_converts() {
        let default_fx = AndroidVoiceFxConfig::default();
        assert_eq!(default_fx.preset, DEFAULT_VOICE_FX_PRESET);
        assert_eq!(default_fx.pitch_semitones, None);
        assert_eq!(default_fx.formant_brightness, None);
        assert_eq!(default_fx.chest_cut_db, None);

        let custom = AndroidVoiceFxConfig {
            preset: "custom".to_string(),
            pitch_semitones: Some(2.5),
            formant_brightness: Some(0.4),
            chest_cut_db: Some(-3.0),
        };
        let converted = VoiceFxSettings::from(&custom);
        assert_eq!(converted.preset, "custom");
        assert_eq!(converted.pitch_semitones, Some(2.5));
        assert_eq!(converted.formant_brightness, Some(0.4));
        assert_eq!(converted.chest_cut_db, Some(-3.0));
    }

    #[test]
    fn session_config_missing_or_blank_voice_defaults_to_variant_default() {
        let none_voice = AndroidSessionConfig {
            gemini_api_key: "k".to_string(),
            voice: None,
            ..AndroidSessionConfig::default()
        };
        assert_eq!(
            none_voice.to_core_config().unwrap().voice.as_deref(),
            Some(variant_gewibu_voice_control::DEFAULT_VOICE)
        );

        let blank_voice = AndroidSessionConfig {
            gemini_api_key: "k".to_string(),
            voice: Some("  ".to_string()),
            ..AndroidSessionConfig::default()
        };
        assert_eq!(
            blank_voice.to_core_config().unwrap().voice.as_deref(),
            Some(variant_gewibu_voice_control::DEFAULT_VOICE)
        );
    }

    #[test]
    fn session_config_preserves_voice_fx_and_grounding_none() {
        let cfg = AndroidSessionConfig {
            voice_fx: AndroidVoiceFxConfig {
                preset: "anime_bright".to_string(),
                pitch_semitones: Some(1.5),
                formant_brightness: Some(0.2),
                chest_cut_db: Some(-2.0),
            },
            ..AndroidSessionConfig::default()
        };
        assert!(cfg.grounding.is_none());
        assert!(cfg.to_grounding_config().unwrap().is_none());
        let core = cfg.to_core_config().unwrap();
        assert!(core.vlm.is_none());
        assert_eq!(core.voice_fx.preset, "anime_bright");
        assert_eq!(core.voice_fx.pitch_semitones, Some(1.5));
        assert_eq!(core.voice_fx.formant_brightness, Some(0.2));
        assert_eq!(core.voice_fx.chest_cut_db, Some(-2.0));
    }

    #[test]
    fn session_config_debug_redacts_api_keys() {
        let with_keys = AndroidSessionConfig {
            gemini_api_key: "super-secret-android-gemini-key".to_string(),
            tavily_api_key: Some("super-secret-android-tavily-key".to_string()),
            grounding: Some(AndroidGroundingConfig {
                provider: "google-ai-studio".to_string(),
                base_url: None,
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("super-secret-android-grounding-key".to_string()),
                timeout_ms: None,
            }),
            ..AndroidSessionConfig::default()
        };
        let dbg = format!("{with_keys:?}");
        assert!(!dbg.contains("super-secret-android-gemini-key"));
        assert!(!dbg.contains("super-secret-android-tavily-key"));
        assert!(!dbg.contains("super-secret-android-grounding-key"));
        assert!(dbg.contains("gemini_api_key: \"[REDACTED]\""));
        assert!(dbg.contains("tavily_api_key: Some(\"[REDACTED]\")"));
        assert!(dbg.contains("api_key: Some(\"[REDACTED]\")"));

        let without_tavily = AndroidSessionConfig {
            tavily_api_key: None,
            ..with_keys
        };
        assert!(format!("{without_tavily:?}").contains("tavily_api_key: None"));
    }
}
