use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use tokio::sync::{broadcast, watch};
use voice_audio::engine::AudioEngineConfig;
use voice_audio::voice_fx::VoiceFxConfig;

use crate::avatar::{
    AvatarConfig, AvatarStateCommand, LipSyncAnalyzer, LipSyncSample, VrmaLibrary,
};
use crate::config::AppConfig;
use crate::platform::{GlobalCursorSample, GlobalCursorTracker, ScreenCaptureConfig};
use desktop_core::config::CoreDesktopConfig;
use desktop_core::controller::{ActiveSessionHooks, CoreRuntimeConfig, SessionControllerHooks};
pub use desktop_core::controller::{
    ControllerCommand, CoreUiEvent, NoticeBanner, NoticeKind, RuntimeEvent, WakeCallback,
};
use live_session::{StartSessionOptions, ToolRegistry};
use session_runtime::{LiveVoiceSessionEvent, LiveVoiceSessionOptions};

#[derive(Debug, Clone)]
pub enum GewibuExtEvent {
    OutputLipSync {
        run_id: u64,
        sample: LipSyncSample,
    },
    AvatarCommand {
        run_id: u64,
        command: AvatarStateCommand,
    },
    CursorSample(GlobalCursorSample),
}

pub type UiRuntimeEvent = RuntimeEvent<GewibuExtEvent>;
pub type RuntimeBridge = desktop_core::controller::RuntimeBridge<GewibuExtEvent>;

#[derive(Clone)]
pub struct RuntimeConfig {
    pub app_config: Option<AppConfig>,
    pub avatar_config: AvatarConfig,
    pub voice_fx_config: VoiceFxConfig,
    pub startup_error: Option<String>,
    pub tools: Arc<ToolRegistry>,
    pub avatar_state_tx: Option<broadcast::Sender<AvatarStateCommand>>,
    pub preloaded_vrma: Option<(PathBuf, Arc<VrmaLibrary>)>,
}

struct LipSyncBridge {
    sample_rate: u32,
    analyzer: LipSyncAnalyzer,
    active: bool,
}

impl LipSyncBridge {
    fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            analyzer: LipSyncAnalyzer::new(sample_rate),
            active: false,
        }
    }

    fn process_window(&mut self, sample_rate: u32, samples: &[f32]) -> Option<LipSyncSample> {
        if sample_rate != self.sample_rate {
            self.sample_rate = sample_rate;
            self.analyzer = LipSyncAnalyzer::new(sample_rate);
        }
        let sample = self.analyzer.analyze(samples);
        if !sample.is_silent() {
            self.active = true;
            Some(sample)
        } else if self.active {
            self.active = false;
            Some(LipSyncSample::silent())
        } else {
            None
        }
    }

    fn reset(&mut self) -> Option<LipSyncSample> {
        if self.active {
            self.active = false;
            Some(LipSyncSample::silent())
        } else {
            None
        }
    }
}

pub struct GewibuControllerHooks {
    voice_fx_config: VoiceFxConfig,
    avatar_state_tx: Option<broadcast::Sender<AvatarStateCommand>>,
}

pub struct GewibuActiveHooks {
    lip_sync: LipSyncBridge,
    cursor_tracker: GlobalCursorTracker,
    cursor_rx: watch::Receiver<Option<GlobalCursorSample>>,
    cursor_closed: bool,
    avatar_state_rx: Option<broadcast::Receiver<AvatarStateCommand>>,
}

impl SessionControllerHooks for GewibuControllerHooks {
    type ExtEvent = GewibuExtEvent;
    type ActiveExt = GewibuActiveHooks;

    fn audio_engine_config(&self) -> AudioEngineConfig {
        AudioEngineConfig {
            voice_fx: self.voice_fx_config.clone(),
            emit_playback_reference: true,
            ..Default::default()
        }
    }

    fn on_audio_ready(&self) -> (ScreenCaptureConfig, Self::ActiveExt) {
        let cursor_tracker = GlobalCursorTracker::start();
        let cursor_rx = cursor_tracker.subscribe();
        let external_cursor_sink = if !cursor_tracker.has_native_global_poller() {
            Some(cursor_tracker.external_sender())
        } else {
            None
        };
        let screen_cfg = ScreenCaptureConfig {
            cursor_sink: external_cursor_sink,
            ..Default::default()
        };
        let active_ext = GewibuActiveHooks {
            lip_sync: LipSyncBridge::new(voice_audio::CAPTURE_SAMPLE_RATE),
            cursor_tracker,
            cursor_rx,
            cursor_closed: false,
            avatar_state_rx: self.avatar_state_tx.as_ref().map(|tx| tx.subscribe()),
        };
        (screen_cfg, active_ext)
    }

    fn build_live_session_options(
        &self,
        app_cfg: &CoreDesktopConfig,
        audio_cfg: AudioEngineConfig,
        mic_muted: bool,
        session_options: StartSessionOptions,
        tools: Arc<ToolRegistry>,
    ) -> LiveVoiceSessionOptions {
        LiveVoiceSessionOptions {
            gemini: gemini_live::client::GeminiSessionConfig::from(app_cfg),
            audio: audio_cfg,
            enable_audio: true,
            initial_mic_muted: mic_muted,
            emit_playback_reference: true,
            session_options,
            tools,
        }
    }
}

async fn recv_broadcast_opt<T: Clone>(
    rx: &mut Option<broadcast::Receiver<T>>,
) -> Result<T, broadcast::error::RecvError> {
    match rx {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn watch_changed_opt(
    rx: &mut watch::Receiver<Option<GlobalCursorSample>>,
    closed: bool,
) -> Result<(), watch::error::RecvError> {
    if closed {
        std::future::pending().await
    } else {
        rx.changed().await
    }
}

impl ActiveSessionHooks for GewibuActiveHooks {
    type ExtEvent = GewibuExtEvent;

    fn on_session_ready(&mut self, _run_id: u64) -> Option<Self::ExtEvent> {
        let initial_sample = *self.cursor_rx.borrow_and_update();
        initial_sample.map(GewibuExtEvent::CursorSample)
    }

    fn on_playback_changed(&mut self, run_id: u64, playing: bool) -> Option<Self::ExtEvent> {
        if !playing {
            self.lip_sync
                .reset()
                .map(|sample| GewibuExtEvent::OutputLipSync { run_id, sample })
        } else {
            None
        }
    }

    fn on_interrupted(&mut self, run_id: u64) -> Option<Self::ExtEvent> {
        self.lip_sync
            .reset()
            .map(|sample| GewibuExtEvent::OutputLipSync { run_id, sample })
    }

    fn on_other_live_event(
        &mut self,
        run_id: u64,
        event: LiveVoiceSessionEvent,
    ) -> Option<Self::ExtEvent> {
        match event {
            LiveVoiceSessionEvent::PlaybackReferenceChunk {
                sample_rate,
                samples,
            } => self
                .lip_sync
                .process_window(sample_rate, &samples)
                .map(|sample| GewibuExtEvent::OutputLipSync { run_id, sample }),
            _ => None,
        }
    }

    fn next_event(
        &mut self,
        run_id: u64,
        ready: bool,
    ) -> Pin<Box<dyn Future<Output = Option<Self::ExtEvent>> + Send + '_>> {
        Box::pin(async move {
            tokio::select! {
                avatar_cmd = recv_broadcast_opt(&mut self.avatar_state_rx) => match avatar_cmd {
                    Ok(command) => Some(GewibuExtEvent::AvatarCommand { run_id, command }),
                    Err(broadcast::error::RecvError::Lagged(lagged)) => {
                        tracing::debug!(lagged, "avatar_state broadcast receiver lagged");
                        None
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        self.avatar_state_rx = None;
                        None
                    }
                },
                changed = watch_changed_opt(&mut self.cursor_rx, self.cursor_closed) => {
                    if changed.is_ok() {
                        let sample_opt = *self.cursor_rx.borrow_and_update();
                        if ready {
                            sample_opt.map(GewibuExtEvent::CursorSample)
                        } else {
                            None
                        }
                    } else {
                        self.cursor_closed = true;
                        None
                    }
                }
            }
        })
    }

    fn stop_blocking(self) {
        self.cursor_tracker.stop();
    }
}

pub fn start_runtime_bridge(
    runtime_cfg: RuntimeConfig,
    wake: Option<WakeCallback>,
) -> anyhow::Result<RuntimeBridge> {
    let core_cfg = CoreRuntimeConfig {
        identity: crate::platform::IDENTITY,
        persona: variant_gewibu_voice_control::PROMPT_PERSONA,
        app_config: runtime_cfg.app_config.map(|c| c.core),
        startup_error: runtime_cfg.startup_error,
        tools: runtime_cfg.tools,
    };
    let hooks = GewibuControllerHooks {
        voice_fx_config: runtime_cfg.voice_fx_config,
        avatar_state_tx: runtime_cfg.avatar_state_tx,
    };
    RuntimeBridge::start(core_cfg, hooks, wake)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lip_sync_bridge_emits_speech_and_deduplicates_silence() {
        let mut bridge = LipSyncBridge::new(16_000);
        let voiced: Vec<f32> = (0..320)
            .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 16_000.0).sin())
            .collect();

        let speech = bridge
            .process_window(16_000, &voiced)
            .expect("voiced window should emit lip-sync sample");
        assert!(!speech.is_silent());

        let zeros = vec![0.0f32; 320];
        assert_eq!(
            bridge.process_window(16_000, &zeros),
            Some(LipSyncSample::silent())
        );
        assert_eq!(bridge.process_window(16_000, &zeros), None);
    }

    #[test]
    fn lip_sync_bridge_reset_emits_silent_only_when_active() {
        let mut bridge = LipSyncBridge::new(16_000);
        assert_eq!(bridge.reset(), None);

        let voiced: Vec<f32> = (0..320)
            .map(|i| 0.4 * (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 16_000.0).sin())
            .collect();
        let speech = bridge
            .process_window(16_000, &voiced)
            .expect("voiced window should activate bridge");
        assert!(!speech.is_silent());

        assert_eq!(bridge.reset(), Some(LipSyncSample::silent()));
        assert_eq!(bridge.reset(), None);
    }
}
