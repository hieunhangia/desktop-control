pub mod dsp;
pub mod echo_guard;
pub mod engine;
#[cfg(feature = "voice-fx")]
pub mod voice_fx;

pub use dsp::{
    CAPTURE_APM_FRAME_SAMPLES, CAPTURE_CHUNK_SAMPLES, CAPTURE_SAMPLE_RATE, PLAYBACK_SAMPLE_RATE,
};
pub use echo_guard::{EchoGuard, EchoGuardConfig, EchoGuardDecision};
pub use engine::{AudioEngineConfig, AudioEvent, VoiceAudioEngine};
#[cfg(feature = "voice-fx")]
pub use voice_fx::{VoiceFxConfig, VoiceFxPreset, VoiceFxProcessor};
