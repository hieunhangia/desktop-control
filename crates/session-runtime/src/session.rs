use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use bytes::Bytes;
use gemini_live::client::GeminiSessionConfig;
use live_session::{
    ServerActivity, ServerActivityState, SessionEvent, SessionHandle, SessionUiSnapshot,
    SessionUiState, StartSessionOptions, ToolRegistry, spawn_session,
};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use voice_audio::engine::{AudioEngineConfig, AudioEvent, CaptureEvent, VoiceAudioEngine};

const AUDIO_CHANNEL_CAPACITY: usize = 64;
const EVENT_CHANNEL_CAPACITY: usize = 128;

/// Already-started native audio engine and its channels, allowing Desktop callers to
/// initialize audio before OS capture dialogs and attach it to [`LiveVoiceSession`].
pub struct PrestartedAudio {
    pub engine: VoiceAudioEngine,
    pub capture_rx: mpsc::Receiver<CaptureEvent>,
    pub event_rx: mpsc::Receiver<AudioEvent>,
}

fn should_forward_capture_audio(ready: bool, reconnecting: bool) -> bool {
    ready && !reconnecting
}

/// Options controlling a [`LiveVoiceSession`].
#[derive(Clone)]
pub struct LiveVoiceSessionOptions {
    pub gemini: GeminiSessionConfig,
    pub audio: AudioEngineConfig,
    pub enable_audio: bool,
    pub initial_mic_muted: bool,
    /// When `true`, forwards `PlaybackReferenceChunk` for lip-sync analysis (Desktop now; Android 3D Avatar later).
    #[cfg(feature = "playback-reference")]
    pub emit_playback_reference: bool,
    pub session_options: StartSessionOptions,
    pub tools: Arc<ToolRegistry>,
}

impl LiveVoiceSessionOptions {
    pub fn new(
        gemini: GeminiSessionConfig,
        audio: AudioEngineConfig,
        enable_audio: bool,
        initial_mic_muted: bool,
        session_options: StartSessionOptions,
        tools: Arc<ToolRegistry>,
    ) -> Self {
        Self {
            gemini,
            audio,
            enable_audio,
            initial_mic_muted,
            #[cfg(feature = "playback-reference")]
            emit_playback_reference: false,
            session_options,
            tools,
        }
    }
}

/// Unified event stream emitted by [`LiveVoiceSession`].
#[derive(Debug, Clone)]
pub enum LiveVoiceSessionEvent {
    Ready {
        model: String,
        voice: String,
        web_search_enabled: bool,
    },
    UiStateChanged(SessionUiSnapshot),
    Activity(ServerActivity),
    ToolError {
        tool: String,
        message: String,
    },
    PlaybackChanged(bool),
    BargeInChanged(bool),
    #[cfg(feature = "playback-reference")]
    PlaybackReferenceChunk {
        sample_rate: u32,
        samples: Vec<f32>,
    },
    Interrupted,
    TurnComplete,
    GoAway {
        time_left: Option<String>,
    },
    AudioError(String),
    Error(String),
    Stopped,
}

async fn stop_audio_engine(audio: &Arc<Mutex<Option<VoiceAudioEngine>>>) {
    let engine = audio.lock().ok().and_then(|mut guard| guard.take());
    if let Some(engine) = engine {
        let _ = tokio::task::spawn_blocking(move || engine.stop()).await;
    }
}

/// Owns a running `live-session` paired with an optional `VoiceAudioEngine` and a shared [`SessionUiState`].
pub struct LiveVoiceSession {
    handle: SessionHandle,
    audio: Arc<Mutex<Option<VoiceAudioEngine>>>,
    ui_state: Arc<Mutex<SessionUiState>>,
    audio_capture_task: Option<JoinHandle<()>>,
    audio_event_task: Option<JoinHandle<()>>,
    pump_task: JoinHandle<()>,
    session_task: JoinHandle<()>,
}

impl LiveVoiceSession {
    /// Start a live Gemini session + optional native voice audio engine on the current Tokio runtime.
    pub fn start(opts: LiveVoiceSessionOptions) -> Result<(Self, mpsc::Receiver<LiveVoiceSessionEvent>)> {
        let prestarted = if opts.enable_audio {
            let (capture_tx, capture_rx) = mpsc::channel::<CaptureEvent>(AUDIO_CHANNEL_CAPACITY);
            let (audio_event_tx, audio_event_rx) =
                mpsc::channel::<AudioEvent>(AUDIO_CHANNEL_CAPACITY);
            #[cfg(feature = "playback-reference")]
            let mut audio_cfg = opts.audio.clone();
            #[cfg(not(feature = "playback-reference"))]
            let audio_cfg = opts.audio.clone();
            #[cfg(feature = "playback-reference")]
            {
                audio_cfg.emit_playback_reference = opts.emit_playback_reference;
            }
            let engine = VoiceAudioEngine::start(audio_cfg, capture_tx, audio_event_tx)?;
            Some(PrestartedAudio {
                engine,
                capture_rx,
                event_rx: audio_event_rx,
            })
        } else {
            None
        };
        Self::start_with_audio(opts, prestarted)
    }

    /// Start a live Gemini session attaching an optional pre-started [`VoiceAudioEngine`].
    pub fn start_with_audio(
        opts: LiveVoiceSessionOptions,
        prestarted: Option<PrestartedAudio>,
    ) -> Result<(Self, mpsc::Receiver<LiveVoiceSessionEvent>)> {
        let (audio_arc, capture_rx, audio_event_rx) = match prestarted {
            Some(pre) => {
                pre.engine.set_mic_muted(opts.initial_mic_muted);
                (
                    Arc::new(Mutex::new(Some(pre.engine))),
                    Some(pre.capture_rx),
                    Some(pre.event_rx),
                )
            }
            None => (Arc::new(Mutex::new(None)), None, None),
        };

        let mut initial_ui = SessionUiState {
            mic_muted: opts.initial_mic_muted,
            screen_active: opts.session_options.initial_screen_active,
            ..SessionUiState::default()
        };
        initial_ui.on_connect_started();
        let ui_state = Arc::new(Mutex::new(initial_ui));

        let session_ready = Arc::new(AtomicBool::new(false));
        let session_reconnecting = Arc::new(AtomicBool::new(false));

        let (out_tx, out_rx) = mpsc::channel::<LiveVoiceSessionEvent>(EVENT_CHANNEL_CAPACITY);
        let (handle, mut session_rx, session_task) =
            spawn_session(opts.gemini, opts.tools, opts.session_options);

        let audio_capture_task = capture_rx.map(|mut rx| {
            let cap_handle = handle.clone();
            let cap_ready = Arc::clone(&session_ready);
            let cap_reconnecting = Arc::clone(&session_reconnecting);
            tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    if !should_forward_capture_audio(
                        cap_ready.load(Ordering::Acquire),
                        cap_reconnecting.load(Ordering::Acquire),
                    ) {
                        continue;
                    }
                    match ev {
                        CaptureEvent::Chunk(pcm) => {
                            let _ = cap_handle.try_send_audio_pcm(pcm);
                        }
                        CaptureEvent::StreamEnded => {
                            if cap_handle.send_audio_stream_end().await.is_err() {
                                break;
                            }
                        }
                    }
                }
            })
        });

        let audio_event_task = audio_event_rx.map(|mut rx| {
            let ev_tx = out_tx.clone();
            let ev_ui = Arc::clone(&ui_state);
            #[cfg(feature = "playback-reference")]
            let emit_ref = opts.emit_playback_reference;
            tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    match ev {
                        #[cfg(feature = "playback-reference")]
                        AudioEvent::PlaybackReferenceChunk {
                            sample_rate,
                            samples,
                        } => {
                            if emit_ref {
                                let _ = ev_tx.try_send(
                                    LiveVoiceSessionEvent::PlaybackReferenceChunk {
                                        sample_rate,
                                        samples,
                                    },
                                );
                            }
                        }
                        AudioEvent::PlaybackStateChanged(playing) => {
                            let snap = ev_ui.lock().ok().map(|mut st| {
                                st.on_playback_changed(playing);
                                st.snapshot()
                            });
                            let _ = ev_tx.send(LiveVoiceSessionEvent::PlaybackChanged(playing)).await;
                            if let Some(snap) = snap {
                                let _ = ev_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                            }
                        }
                        AudioEvent::BargeInStateChanged(active) => {
                            let snap = ev_ui.lock().ok().map(|mut st| {
                                st.on_barge_in_changed(active);
                                st.snapshot()
                            });
                            let _ = ev_tx.send(LiveVoiceSessionEvent::BargeInChanged(active)).await;
                            if let Some(snap) = snap {
                                let _ = ev_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                            }
                        }
                        AudioEvent::Error(message) => {
                            let _ = ev_tx.send(LiveVoiceSessionEvent::AudioError(message)).await;
                        }
                    }
                }
            })
        });

        let pump_audio = Arc::clone(&audio_arc);
        let pump_ui = Arc::clone(&ui_state);
        let pump_ready = Arc::clone(&session_ready);
        let pump_reconnecting = Arc::clone(&session_reconnecting);
        let pump_tx = out_tx;
        let audio_capture_abort = audio_capture_task.as_ref().map(JoinHandle::abort_handle);
        let audio_event_abort = audio_event_task.as_ref().map(JoinHandle::abort_handle);

        let pump_task = tokio::spawn(async move {
            while let Some(event) = session_rx.recv().await {
                match event {
                    SessionEvent::Ready {
                        model,
                        voice,
                        web_search_enabled,
                    } => {
                        pump_ready.store(true, Ordering::Release);
                        let snap = pump_ui.lock().ok().map(|mut st| {
                            st.on_ready();
                            st.snapshot()
                        });
                        let _ = pump_tx
                            .send(LiveVoiceSessionEvent::Ready {
                                model,
                                voice,
                                web_search_enabled,
                            })
                            .await;
                        if let Some(snap) = snap {
                            let _ = pump_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                        }
                    }
                    SessionEvent::AudioOutput { pcm_data, .. } => {
                        if let Ok(guard) = pump_audio.lock()
                            && let Some(engine) = guard.as_ref()
                        {
                            engine.enqueue_pcm24k(pcm_data);
                        }
                    }
                    SessionEvent::Activity(activity) => {
                        pump_reconnecting.store(
                            activity.state == ServerActivityState::Reconnecting,
                            Ordering::Release,
                        );
                        let snap = pump_ui.lock().ok().map(|mut st| {
                            st.on_server_activity(activity.clone());
                            st.snapshot()
                        });
                        let _ = pump_tx.send(LiveVoiceSessionEvent::Activity(activity)).await;
                        if let Some(snap) = snap {
                            let _ = pump_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                        }
                    }
                    SessionEvent::ToolError { tool, message } => {
                        let _ = pump_tx
                            .send(LiveVoiceSessionEvent::ToolError { tool, message })
                            .await;
                    }
                    SessionEvent::Interrupted => {
                        if let Ok(guard) = pump_audio.lock()
                            && let Some(engine) = guard.as_ref()
                        {
                            engine.interrupt_playback();
                        }
                        let snap = pump_ui.lock().ok().map(|mut st| {
                            st.on_interrupted();
                            st.snapshot()
                        });
                        let _ = pump_tx.send(LiveVoiceSessionEvent::Interrupted).await;
                        if let Some(snap) = snap {
                            let _ = pump_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                        }
                    }
                    SessionEvent::TurnComplete => {
                        #[cfg(feature = "voice-fx")]
                        if let Ok(guard) = pump_audio.lock()
                            && let Some(engine) = guard.as_ref()
                        {
                            engine.flush_playback_fx();
                        }
                        let snap = pump_ui.lock().ok().map(|mut st| {
                            st.on_turn_complete();
                            st.snapshot()
                        });
                        let _ = pump_tx.send(LiveVoiceSessionEvent::TurnComplete).await;
                        if let Some(snap) = snap {
                            let _ = pump_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
                        }
                    }
                    SessionEvent::GoAway { time_left } => {
                        let _ = pump_tx
                            .send(LiveVoiceSessionEvent::GoAway { time_left })
                            .await;
                    }
                    SessionEvent::Error { message } => {
                        let _ = pump_tx.send(LiveVoiceSessionEvent::Error(message)).await;
                    }
                    SessionEvent::Stopped => break,
                }
            }

            stop_audio_engine(&pump_audio).await;
            if let Some(abort) = audio_capture_abort {
                abort.abort();
            }
            if let Some(abort) = audio_event_abort {
                abort.abort();
            }
            let snap = pump_ui.lock().ok().map(|mut st| {
                st.on_stopped();
                st.snapshot()
            });
            if let Some(snap) = snap {
                let _ = pump_tx.send(LiveVoiceSessionEvent::UiStateChanged(snap)).await;
            }
            let _ = pump_tx.send(LiveVoiceSessionEvent::Stopped).await;
        });

        Ok((
            Self {
                handle,
                audio: audio_arc,
                ui_state,
                audio_capture_task,
                audio_event_task,
                pump_task,
                session_task,
            },
            out_rx,
        ))
    }

    pub fn set_mic_muted(&self, muted: bool) -> Result<SessionUiSnapshot> {
        {
            let guard = self
                .audio
                .lock()
                .map_err(|_| anyhow::anyhow!("Audio engine lock poisoned"))?;
            let Some(engine) = guard.as_ref() else {
                anyhow::bail!("Audio engine is not active");
            };
            engine.set_mic_muted(muted);
        }
        let mut st = self.ui_state.lock().unwrap_or_else(|e| e.into_inner());
        st.on_mic_muted_changed(muted);
        Ok(st.snapshot())
    }

    pub fn set_screen_active_state(&self, active: bool) -> SessionUiSnapshot {
        let mut st = self.ui_state.lock().unwrap_or_else(|e| e.into_inner());
        st.on_screen_active_changed(active);
        st.snapshot()
    }

    pub async fn set_screen_active(&self, active: bool) -> Result<SessionUiSnapshot> {
        let snap = self.set_screen_active_state(active);
        self.handle.send_screen_state(active).await?;
        Ok(snap)
    }

    pub fn try_send_video_frame(&self, mime_type: &'static str, data: Bytes) -> bool {
        self.handle.try_send_video_frame(mime_type, data)
    }

    pub async fn send_text(&self, text: String) -> Result<()> {
        self.handle.send_text(text).await
    }

    pub async fn cancel_active_tools(&self) -> Result<()> {
        self.handle.cancel_active_tools().await
    }

    pub fn session_handle(&self) -> SessionHandle {
        self.handle.clone()
    }

    pub fn request_stop(&self) {
        if let Ok(mut st) = self.ui_state.lock() {
            st.on_stopping();
        }
        self.handle.request_stop();
    }

    /// Gracefully stop the session and audio engine within `timeout`, aborting tasks if needed.
    pub async fn stop(mut self, timeout: Duration) {
        self.request_stop();
        if let Some(t) = self.audio_capture_task.take() {
            t.abort();
        }
        if let Some(t) = self.audio_event_task.take() {
            t.abort();
        }

        let engine = self.audio.lock().ok().and_then(|mut guard| guard.take());
        let audio_stop = async move {
            if let Some(engine) = engine {
                let _ = tokio::task::spawn_blocking(move || engine.stop()).await;
            }
        };

        let _ = tokio::time::timeout(timeout, async {
            tokio::join!(audio_stop, &mut self.session_task, &mut self.pump_task)
        })
        .await;

        self.session_task.abort();
        self.pump_task.abort();
    }
}

impl Drop for LiveVoiceSession {
    fn drop(&mut self) {
        self.handle.request_stop();
        if let Some(t) = self.audio_capture_task.take() {
            t.abort();
        }
        if let Some(t) = self.audio_event_task.take() {
            t.abort();
        }
        self.pump_task.abort();
        self.session_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_forward_capture_audio_requires_ready_and_not_reconnecting() {
        assert!(!should_forward_capture_audio(false, false));
        assert!(!should_forward_capture_audio(false, true));
        assert!(!should_forward_capture_audio(true, true));
        assert!(should_forward_capture_audio(true, false));
    }
}
