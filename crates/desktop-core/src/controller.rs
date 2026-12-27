use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use bytes::Bytes;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::config::CoreDesktopConfig;
use crate::platform::{
    DesktopPlatformIdentity, ScreenCaptureConfig, ScreenCaptureEngine, ScreenEvent,
    create_screen_off_sentinel_jpeg,
};
use live_session::state::{ServerActivity, ServerActivityState};
use live_session::{PlatformPromptProfile, StartSessionOptions, ToolRegistry};
use session_runtime::{
    LiveVoiceSession, LiveVoiceSessionEvent, LiveVoiceSessionOptions, PrestartedAudio,
};
use voice_audio::engine::{AudioEngineConfig, AudioEvent, CaptureEvent, VoiceAudioEngine};

const _: () = assert!(
    crate::platform::MAX_VIDEO_FRAME_BYTES == live_session::runner::MAX_VIDEO_FRAME_BYTES
);
const MEDIA_CHANNEL_CAPACITY: usize = 64;
const SESSION_JOIN_TIMEOUT: Duration = Duration::from_secs(3);
const MEDIA_STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeBanner {
    pub kind: NoticeKind,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum ControllerCommand {
    Start { run_id: u64, mic_muted: bool },
    Stop { run_id: u64 },
    SetMicMuted(bool),
    SendText { run_id: u64, text: String },
    CancelActiveTools { run_id: u64 },
}

#[derive(Debug, Clone)]
pub enum CoreUiEvent {
    SessionReady {
        run_id: u64,
    },
    Activity {
        run_id: u64,
        activity: ServerActivity,
    },
    Interrupted {
        run_id: u64,
    },
    TurnComplete {
        run_id: u64,
    },
    PlaybackChanged {
        run_id: u64,
        playing: bool,
    },
    BargeInChanged {
        run_id: u64,
        active: bool,
    },
    ScreenStateChanged {
        run_id: u64,
        active: bool,
    },
    Notice {
        run_id: Option<u64>,
        notice: NoticeBanner,
    },
    Stopped {
        run_id: u64,
    },
}

#[derive(Debug, Clone)]
pub enum RuntimeEvent<Ext = ()> {
    Core(CoreUiEvent),
    Extension(Ext),
}

#[derive(Clone)]
pub struct CoreRuntimeConfig {
    pub identity: DesktopPlatformIdentity,
    pub persona: live_session::PromptPersona,
    pub app_config: Option<CoreDesktopConfig>,
    pub startup_error: Option<String>,
    pub tools: Arc<ToolRegistry>,
}

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;

/// Format a concise Vietnamese notice when Gemini sends a `GoAway` pre-refresh warning.
pub fn format_go_away_notice(time_left: Option<&str>) -> String {
    match time_left.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!("Phiên kết nối sắp tự làm mới... (còn {t})"),
        None => "Phiên kết nối sắp tự làm mới...".to_string(),
    }
}

pub async fn recv_opt<T>(rx: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    match rx {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

pub trait SessionControllerHooks: Send + Sync + 'static {
    type ExtEvent: Send + 'static;
    type ActiveExt: ActiveSessionHooks<ExtEvent = Self::ExtEvent> + Send + 'static;

    fn audio_engine_config(&self) -> AudioEngineConfig {
        AudioEngineConfig::default()
    }

    fn on_audio_ready(&self) -> (ScreenCaptureConfig, Self::ActiveExt);

    fn build_live_session_options(
        &self,
        app_cfg: &CoreDesktopConfig,
        audio_cfg: AudioEngineConfig,
        mic_muted: bool,
        session_options: StartSessionOptions,
        tools: Arc<ToolRegistry>,
    ) -> LiveVoiceSessionOptions {
        LiveVoiceSessionOptions::new(
            gemini_live::client::GeminiSessionConfig::from(app_cfg),
            audio_cfg,
            true,
            mic_muted,
            session_options,
            tools,
        )
    }
}

pub trait ActiveSessionHooks: Send + 'static {
    type ExtEvent: Send + 'static;

    fn on_session_ready(&mut self, _run_id: u64) -> Option<Self::ExtEvent> {
        None
    }

    fn on_playback_changed(&mut self, _run_id: u64, _playing: bool) -> Option<Self::ExtEvent> {
        None
    }

    fn on_interrupted(&mut self, _run_id: u64) -> Option<Self::ExtEvent> {
        None
    }

    fn on_other_live_event(
        &mut self,
        _run_id: u64,
        _event: LiveVoiceSessionEvent,
    ) -> Option<Self::ExtEvent> {
        None
    }

    fn next_event(
        &mut self,
        _run_id: u64,
        _ready: bool,
    ) -> Pin<Box<dyn Future<Output = Option<Self::ExtEvent>> + Send + '_>> {
        Box::pin(std::future::pending())
    }

    fn stop_blocking(self);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopControllerHooks;

#[derive(Debug, Default, Clone, Copy)]
pub struct NoopActiveHooks;

impl SessionControllerHooks for NoopControllerHooks {
    type ExtEvent = ();
    type ActiveExt = NoopActiveHooks;

    fn on_audio_ready(&self) -> (ScreenCaptureConfig, Self::ActiveExt) {
        (ScreenCaptureConfig::default(), NoopActiveHooks)
    }
}

impl ActiveSessionHooks for NoopActiveHooks {
    type ExtEvent = ();

    fn stop_blocking(self) {}
}

/// Framework-agnostic handle owning the background Tokio runtime and controller loop.
pub struct RuntimeBridge<Ext: Send + 'static = ()> {
    runtime: Option<tokio::runtime::Runtime>,
    cmd_tx: Option<mpsc::UnboundedSender<ControllerCommand>>,
    event_rx: mpsc::UnboundedReceiver<RuntimeEvent<Ext>>,
    join: Option<JoinHandle<()>>,
}

impl<Ext: Send + 'static> RuntimeBridge<Ext> {
    /// Starts the background Tokio runtime and spawns `run_controller_loop`.
    pub fn start<H>(
        core_cfg: CoreRuntimeConfig,
        hooks: H,
        wake: Option<WakeCallback>,
    ) -> anyhow::Result<Self>
    where
        H: SessionControllerHooks<ExtEvent = Ext>,
    {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("desktop-runtime")
            .build()
            .context("failed to start background Tokio runtime")?;
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<ControllerCommand>();
        let (event_tx, event_rx) = mpsc::unbounded_channel::<RuntimeEvent<Ext>>();
        let join = runtime.spawn(run_controller_loop(core_cfg, hooks, cmd_rx, event_tx, wake));
        Ok(Self {
            runtime: Some(runtime),
            cmd_tx: Some(cmd_tx),
            event_rx,
            join: Some(join),
        })
    }

    pub fn command_sender(&self) -> Option<mpsc::UnboundedSender<ControllerCommand>> {
        self.cmd_tx.clone()
    }

    pub fn drain_events(&mut self) -> Vec<RuntimeEvent<Ext>> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            events.push(ev);
        }
        events
    }

    pub fn shutdown(&mut self) {
        drop(self.cmd_tx.take());
        if let (Some(rt), Some(join)) = (self.runtime.take(), self.join.take()) {
            let _ = rt.block_on(async { tokio::time::timeout(Duration::from_secs(6), join).await });
            rt.shutdown_timeout(Duration::from_secs(2));
        } else if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

impl<Ext: Send + 'static> Drop for RuntimeBridge<Ext> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub async fn run_controller_loop<H>(
    core_cfg: CoreRuntimeConfig,
    hooks: H,
    mut cmd_rx: mpsc::UnboundedReceiver<ControllerCommand>,
    event_tx: mpsc::UnboundedSender<RuntimeEvent<H::ExtEvent>>,
    wake: Option<WakeCallback>,
) where
    H: SessionControllerHooks,
{
    let mut active: Option<ActiveRuntime<H::ActiveExt>> = None;
    let mut pending_start: Option<(u64, bool)> = None;

    loop {
        if let Some((run_id, mic_muted)) = pending_start.take() {
            if let Some(prev) = active.take() {
                teardown_active(prev).await;
            }
            match start_runtime(
                &core_cfg,
                &hooks,
                &mut cmd_rx,
                &event_tx,
                wake.as_ref(),
                run_id,
                mic_muted,
            )
            .await
            {
                StartOutcome::Started(rt) => active = Some(*rt),
                StartOutcome::Restart(next_id, next_muted) => {
                    pending_start = Some((next_id, next_muted));
                }
                StartOutcome::Done => {}
                StartOutcome::ChannelClosed => break,
            }
            continue;
        }

        let Some(rt) = active.as_mut() else {
            match cmd_rx.recv().await {
                None => break,
                Some(ControllerCommand::Start { run_id, mic_muted }) => {
                    pending_start = Some((run_id, mic_muted));
                }
                Some(ControllerCommand::Stop { run_id }) => {
                    if matches!(
                        emit_core_event(&event_tx, wake.as_ref(), CoreUiEvent::Stopped { run_id }),
                        RuntimeStep::Exit
                    ) {
                        break;
                    }
                }
                Some(ControllerCommand::SetMicMuted(_))
                | Some(ControllerCommand::SendText { .. })
                | Some(ControllerCommand::CancelActiveTools { .. }) => {}
            }
            continue;
        };

        let step = tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                None => RuntimeStep::Exit,
                Some(ControllerCommand::Stop { run_id: stop_id }) => {
                    if stop_id == rt.run_id {
                        RuntimeStep::StopCurrent
                    } else {
                        RuntimeStep::Continue
                    }
                }
                Some(ControllerCommand::SetMicMuted(muted)) => {
                    let _ = rt.live.set_mic_muted(muted);
                    RuntimeStep::Continue
                }
                Some(ControllerCommand::SendText { run_id, text }) => {
                    if run_id != rt.run_id {
                        RuntimeStep::Continue
                    } else {
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            RuntimeStep::Continue
                        } else if rt.ready && !rt.is_reconnecting {
                            if let Err(err) = rt.live.send_text(trimmed.to_string()).await {
                                tracing::warn!(
                                    error = %err,
                                    run_id,
                                    "Failed to send text command to Gemini session"
                                );
                                emit_core_event(
                                    &event_tx,
                                    wake.as_ref(),
                                    CoreUiEvent::Notice {
                                        run_id: Some(rt.run_id),
                                        notice: NoticeBanner {
                                            kind: NoticeKind::Error,
                                            message: "Không thể gửi tin nhắn tới trợ lý. Vui lòng thử lại.".to_string(),
                                        },
                                    },
                                )
                            } else {
                                RuntimeStep::Continue
                            }
                        } else {
                            emit_core_event(
                                &event_tx,
                                wake.as_ref(),
                                CoreUiEvent::Notice {
                                    run_id: Some(rt.run_id),
                                    notice: NoticeBanner {
                                        kind: NoticeKind::Info,
                                        message: "Đang kết nối tới trợ lý, vui lòng chờ giây lát rồi gửi lại.".to_string(),
                                    },
                                },
                            )
                        }
                    }
                }
                Some(ControllerCommand::Start { run_id, mic_muted }) => {
                    RuntimeStep::Restart(run_id, mic_muted)
                }
                Some(ControllerCommand::CancelActiveTools { run_id }) => {
                    if run_id == rt.run_id {
                        let _ = rt.live.cancel_active_tools().await;
                    }
                    RuntimeStep::Continue
                }
            },
            screen_ev = recv_opt(&mut rt.screen_rx) => match screen_ev {
                Some(ScreenEvent::Frame(frame)) => {
                    if rt.ready && !rt.is_reconnecting {
                        rt.live.try_send_video_frame(frame.mime_type, frame.data);
                    }
                    RuntimeStep::Continue
                }
                Some(ScreenEvent::StateChanged { active: screen_active }) => {
                    let step = emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::ScreenStateChanged {
                            run_id: rt.run_id,
                            active: screen_active,
                        },
                    );
                    if matches!(step, RuntimeStep::Exit) {
                        step
                    } else {
                        if rt.ready {
                            let _ = rt.live.set_screen_active(screen_active).await;
                        }
                        if !screen_active && rt.ready && !rt.is_reconnecting {
                            if rt.screen_off_sentinel.is_none()
                                && let Ok(sentinel) = create_screen_off_sentinel_jpeg()
                            {
                                rt.screen_off_sentinel = Some(sentinel);
                            }
                            if let Some(sentinel) = rt.screen_off_sentinel.clone() {
                                rt.live.try_send_video_frame("image/jpeg", sentinel);
                            }
                        }
                        RuntimeStep::Continue
                    }
                }
                Some(ScreenEvent::Error(msg)) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::Notice {
                            run_id: Some(rt.run_id),
                            notice: NoticeBanner {
                                kind: NoticeKind::Warning,
                                message: msg,
                            },
                        },
                    )
                }
                None => {
                    rt.screen_rx = None;
                    RuntimeStep::Continue
                }
            },
            live_ev = rt.live_rx.recv() => match live_ev {
                Some(LiveVoiceSessionEvent::Ready { .. }) => {
                    rt.ready = true;
                    let step = emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::SessionReady { run_id: rt.run_id },
                    );
                    if matches!(step, RuntimeStep::Exit) {
                        step
                    } else if let Some(ext_ev) = rt.ext.on_session_ready(rt.run_id) {
                        emit_ext_event(&event_tx, wake.as_ref(), ext_ev)
                    } else {
                        RuntimeStep::Continue
                    }
                }
                Some(LiveVoiceSessionEvent::UiStateChanged(_)) => RuntimeStep::Continue,
                Some(LiveVoiceSessionEvent::Activity(activity)) => {
                    rt.is_reconnecting = activity.state == ServerActivityState::Reconnecting;
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::Activity {
                            run_id: rt.run_id,
                            activity,
                        },
                    )
                }
                Some(LiveVoiceSessionEvent::ToolError { message, .. }) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::Notice {
                            run_id: Some(rt.run_id),
                            notice: NoticeBanner {
                                kind: NoticeKind::Warning,
                                message,
                            },
                        },
                    )
                }
                Some(LiveVoiceSessionEvent::PlaybackChanged(playing)) => {
                    let step = emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::PlaybackChanged {
                            run_id: rt.run_id,
                            playing,
                        },
                    );
                    if matches!(step, RuntimeStep::Exit) {
                        step
                    } else if let Some(ext_ev) = rt.ext.on_playback_changed(rt.run_id, playing) {
                        emit_ext_event(&event_tx, wake.as_ref(), ext_ev)
                    } else {
                        RuntimeStep::Continue
                    }
                }
                Some(LiveVoiceSessionEvent::BargeInChanged(active_barge)) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::BargeInChanged {
                            run_id: rt.run_id,
                            active: active_barge,
                        },
                    )
                }
                Some(LiveVoiceSessionEvent::Interrupted) => {
                    if let Some(ext_ev) = rt.ext.on_interrupted(rt.run_id)
                        && matches!(
                            emit_ext_event(&event_tx, wake.as_ref(), ext_ev),
                            RuntimeStep::Exit
                        )
                    {
                        RuntimeStep::Exit
                    } else {
                        emit_core_event(
                            &event_tx,
                            wake.as_ref(),
                            CoreUiEvent::Interrupted { run_id: rt.run_id },
                        )
                    }
                }
                Some(LiveVoiceSessionEvent::TurnComplete) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::TurnComplete { run_id: rt.run_id },
                    )
                }
                Some(LiveVoiceSessionEvent::GoAway { time_left }) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::Notice {
                            run_id: Some(rt.run_id),
                            notice: NoticeBanner {
                                kind: NoticeKind::Warning,
                                message: format_go_away_notice(time_left.as_deref()),
                            },
                        },
                    )
                }
                Some(LiveVoiceSessionEvent::AudioError(message))
                | Some(LiveVoiceSessionEvent::Error(message)) => {
                    emit_core_event(
                        &event_tx,
                        wake.as_ref(),
                        CoreUiEvent::Notice {
                            run_id: Some(rt.run_id),
                            notice: NoticeBanner {
                                kind: NoticeKind::Error,
                                message,
                            },
                        },
                    )
                }
                Some(LiveVoiceSessionEvent::Stopped) | None => RuntimeStep::StopCurrent,
                #[allow(unreachable_patterns)]
                Some(other) => {
                    if let Some(ext_ev) = rt.ext.on_other_live_event(rt.run_id, other) {
                        emit_ext_event(&event_tx, wake.as_ref(), ext_ev)
                    } else {
                        RuntimeStep::Continue
                    }
                }
            },
            ext_ev = rt.ext.next_event(rt.run_id, rt.ready) => {
                if let Some(ev) = ext_ev {
                    emit_ext_event(&event_tx, wake.as_ref(), ev)
                } else {
                    RuntimeStep::Continue
                }
            }
        };

        match step {
            RuntimeStep::Continue => {}
            RuntimeStep::StopCurrent => {
                if let Some(prev) = active.take() {
                    let stopped_id = prev.run_id;
                    teardown_active(prev).await;
                    if matches!(
                        emit_core_event(
                            &event_tx,
                            wake.as_ref(),
                            CoreUiEvent::Stopped { run_id: stopped_id },
                        ),
                        RuntimeStep::Exit
                    ) {
                        break;
                    }
                }
            }
            RuntimeStep::Restart(next_id, next_muted) => {
                pending_start = Some((next_id, next_muted));
            }
            RuntimeStep::Exit => {
                if let Some(prev) = active.take() {
                    teardown_active(prev).await;
                }
                break;
            }
        }
    }
}

fn emit_core_event<Ext: Send + 'static>(
    event_tx: &mpsc::UnboundedSender<RuntimeEvent<Ext>>,
    wake: Option<&WakeCallback>,
    ev: CoreUiEvent,
) -> RuntimeStep {
    if event_tx.send(RuntimeEvent::Core(ev)).is_ok() {
        if let Some(cb) = wake {
            cb();
        }
        RuntimeStep::Continue
    } else {
        RuntimeStep::Exit
    }
}

fn emit_ext_event<Ext: Send + 'static>(
    event_tx: &mpsc::UnboundedSender<RuntimeEvent<Ext>>,
    wake: Option<&WakeCallback>,
    ev: Ext,
) -> RuntimeStep {
    if event_tx.send(RuntimeEvent::Extension(ev)).is_ok() {
        if let Some(cb) = wake {
            cb();
        }
        RuntimeStep::Continue
    } else {
        RuntimeStep::Exit
    }
}

enum RuntimeStep {
    Continue,
    StopCurrent,
    Restart(u64, bool),
    Exit,
}

enum StartOutcome<ExtHooks> {
    Started(Box<ActiveRuntime<ExtHooks>>),
    Restart(u64, bool),
    Done,
    ChannelClosed,
}

struct ActiveRuntime<ExtHooks> {
    run_id: u64,
    ready: bool,
    is_reconnecting: bool,
    live: LiveVoiceSession,
    live_rx: mpsc::Receiver<LiveVoiceSessionEvent>,
    screen: Option<ScreenCaptureEngine>,
    screen_rx: Option<mpsc::Receiver<ScreenEvent>>,
    screen_off_sentinel: Option<Bytes>,
    ext: ExtHooks,
}

fn spawn_stop_pending_audio(audio_join: JoinHandle<anyhow::Result<VoiceAudioEngine>>) {
    tokio::spawn(async move {
        if let Ok(Ok(engine)) = audio_join.await {
            let _ = tokio::task::spawn_blocking(move || engine.stop()).await;
        }
    });
}

fn emit_startup_error_and_stopped<Ext: Send + 'static, ExtHooks>(
    event_tx: &mpsc::UnboundedSender<RuntimeEvent<Ext>>,
    wake: Option<&WakeCallback>,
    run_id: u64,
    message: String,
) -> StartOutcome<ExtHooks> {
    if matches!(
        emit_core_event(
            event_tx,
            wake,
            CoreUiEvent::Notice {
                run_id: Some(run_id),
                notice: NoticeBanner {
                    kind: NoticeKind::Error,
                    message,
                },
            },
        ),
        RuntimeStep::Exit
    ) {
        return StartOutcome::ChannelClosed;
    }
    if matches!(
        emit_core_event(event_tx, wake, CoreUiEvent::Stopped { run_id }),
        RuntimeStep::Exit
    ) {
        return StartOutcome::ChannelClosed;
    }
    StartOutcome::Done
}

async fn start_runtime<H>(
    core_cfg: &CoreRuntimeConfig,
    hooks: &H,
    cmd_rx: &mut mpsc::UnboundedReceiver<ControllerCommand>,
    event_tx: &mpsc::UnboundedSender<RuntimeEvent<H::ExtEvent>>,
    wake: Option<&WakeCallback>,
    run_id: u64,
    mut mic_muted: bool,
) -> StartOutcome<H::ActiveExt>
where
    H: SessionControllerHooks,
{
    tracing::debug!(run_id, "start_runtime: start");
    let Some(app_cfg) = core_cfg.app_config.as_ref() else {
        let message = core_cfg.startup_error.clone().unwrap_or_else(|| {
            "Chưa tìm thấy cấu hình kết nối. Vui lòng kiểm tra lại tệp .env trước khi bấm Bắt đầu."
                .to_string()
        });
        return emit_startup_error_and_stopped(event_tx, wake, run_id, message);
    };

    let (capture_tx, capture_rx) = mpsc::channel::<CaptureEvent>(MEDIA_CHANNEL_CAPACITY);
    let (audio_tx, audio_rx) = mpsc::channel::<AudioEvent>(MEDIA_CHANNEL_CAPACITY);
    let audio_cfg = hooks.audio_engine_config();
    let mut audio_join = tokio::task::spawn_blocking(move || {
        VoiceAudioEngine::start(audio_cfg, capture_tx, audio_tx)
    });

    let audio = loop {
        tokio::select! {
            res = &mut audio_join => {
                match res {
                    Ok(Ok(engine)) => break engine,
                    Ok(Err(err)) => {
                        return emit_startup_error_and_stopped(
                            event_tx,
                            wake,
                            run_id,
                            err.to_string(),
                        );
                    }
                    Err(join_err) => {
                        return emit_startup_error_and_stopped(
                            event_tx,
                            wake,
                            run_id,
                            format!("Không thể khởi tạo thiết bị âm thanh: {join_err}"),
                        );
                    }
                }
            }
            cmd = cmd_rx.recv() => match cmd {
                None => {
                    spawn_stop_pending_audio(audio_join);
                    return StartOutcome::ChannelClosed;
                }
                Some(ControllerCommand::SetMicMuted(m)) => {
                    mic_muted = m;
                }
                Some(ControllerCommand::Stop { run_id: stop_id }) if stop_id == run_id => {
                    spawn_stop_pending_audio(audio_join);
                    if matches!(
                        emit_core_event(event_tx, wake, CoreUiEvent::Stopped { run_id }),
                        RuntimeStep::Exit
                    ) {
                        return StartOutcome::ChannelClosed;
                    }
                    return StartOutcome::Done;
                }
                Some(ControllerCommand::Start { run_id: new_id, mic_muted: new_muted }) => {
                    spawn_stop_pending_audio(audio_join);
                    if matches!(
                        emit_core_event(event_tx, wake, CoreUiEvent::Stopped { run_id }),
                        RuntimeStep::Exit
                    ) {
                        return StartOutcome::ChannelClosed;
                    }
                    return StartOutcome::Restart(new_id, new_muted);
                }
                Some(_) => {}
            }
        }
    };

    audio.set_mic_muted(mic_muted);
    tracing::debug!(run_id, "start_runtime: audio ready");

    let (screen_cfg, ext) = hooks.on_audio_ready();
    let (screen_cancel_tx, screen_cancel_rx) = tokio::sync::watch::channel(false);
    let (screen_tx, screen_rx) = mpsc::channel::<ScreenEvent>(MEDIA_CHANNEL_CAPACITY);
    let identity = core_cfg.identity;
    let mut screen_join = tokio::task::spawn_blocking(move || {
        ScreenCaptureEngine::start_cancellable(identity, screen_cfg, screen_tx, Some(screen_cancel_rx))
    });

    let screen_result = loop {
        tokio::select! {
            res = &mut screen_join => break res,
            cmd = cmd_rx.recv() => match cmd {
                None => {
                    stop_pending_screen_and_audio(audio, ext, screen_cancel_tx, screen_join).await;
                    return StartOutcome::ChannelClosed;
                }
                Some(ControllerCommand::SetMicMuted(m)) => {
                    audio.set_mic_muted(m);
                    mic_muted = m;
                }
                Some(ControllerCommand::Stop { run_id: stop_id }) if stop_id == run_id => {
                    stop_pending_screen_and_audio(audio, ext, screen_cancel_tx, screen_join).await;
                    if matches!(
                        emit_core_event(event_tx, wake, CoreUiEvent::Stopped { run_id }),
                        RuntimeStep::Exit
                    ) {
                        return StartOutcome::ChannelClosed;
                    }
                    return StartOutcome::Done;
                }
                Some(ControllerCommand::Start { run_id: new_id, mic_muted: new_muted }) => {
                    stop_pending_screen_and_audio(audio, ext, screen_cancel_tx, screen_join).await;
                    if matches!(
                        emit_core_event(event_tx, wake, CoreUiEvent::Stopped { run_id }),
                        RuntimeStep::Exit
                    ) {
                        return StartOutcome::ChannelClosed;
                    }
                    return StartOutcome::Restart(new_id, new_muted);
                }
                Some(_) => {}
            }
        }
    };

    let (screen, initial_screen_active) = match screen_result {
        Ok(Ok(engine)) => {
            if matches!(
                emit_core_event(
                    event_tx,
                    wake,
                    CoreUiEvent::ScreenStateChanged {
                        run_id,
                        active: true,
                    },
                ),
                RuntimeStep::Exit
            ) {
                let _ = tokio::time::timeout(
                    MEDIA_STOP_TIMEOUT,
                    tokio::task::spawn_blocking(move || {
                        ext.stop_blocking();
                        engine.stop();
                        audio.stop();
                    }),
                )
                .await;
                return StartOutcome::ChannelClosed;
            }
            (Some(engine), true)
        }
        err_res => {
            let message = match err_res {
                Ok(Err(err)) => err.to_string(),
                Err(join_err) => format!("Chưa bật được chia sẻ màn hình: {join_err}"),
                Ok(Ok(_)) => unreachable!(),
            };
            let notice_step = emit_core_event(
                event_tx,
                wake,
                CoreUiEvent::Notice {
                    run_id: Some(run_id),
                    notice: NoticeBanner {
                        kind: NoticeKind::Warning,
                        message,
                    },
                },
            );
            let screen_step = if matches!(notice_step, RuntimeStep::Exit) {
                RuntimeStep::Exit
            } else {
                emit_core_event(
                    event_tx,
                    wake,
                    CoreUiEvent::ScreenStateChanged {
                        run_id,
                        active: false,
                    },
                )
            };
            if matches!(screen_step, RuntimeStep::Exit) {
                let _ = tokio::time::timeout(
                    MEDIA_STOP_TIMEOUT,
                    tokio::task::spawn_blocking(move || {
                        ext.stop_blocking();
                        audio.stop();
                    }),
                )
                .await;
                return StartOutcome::ChannelClosed;
            }
            (None, false)
        }
    };

    tracing::debug!(run_id, initial_screen_active, "start_runtime: screen ready");

    let tool_policy: Arc<dyn live_session::ToolPolicy> =
        Arc::new(crate::tools::policy::DesktopToolPolicy::new());
    let mut session_options =
        StartSessionOptions::new(PlatformPromptProfile::desktop_auto(core_cfg.persona));
    session_options.initial_screen_active = initial_screen_active;
    session_options.greet_on_connect = true;
    session_options.guard_config = app_cfg.session_guard;
    session_options.tool_policy = Some(tool_policy);
    let live_opts = hooks.build_live_session_options(
        app_cfg,
        hooks.audio_engine_config(),
        mic_muted,
        session_options,
        Arc::clone(&core_cfg.tools),
    );
    let (live, live_rx) = match LiveVoiceSession::start_with_audio(
        live_opts,
        Some(PrestartedAudio {
            engine: audio,
            capture_rx,
            event_rx: audio_rx,
        }),
    ) {
        Ok(pair) => pair,
        Err(err) => {
            let _ = tokio::time::timeout(
                MEDIA_STOP_TIMEOUT,
                tokio::task::spawn_blocking(move || {
                    ext.stop_blocking();
                    if let Some(screen) = screen {
                        screen.stop();
                    }
                }),
            )
            .await;
            return emit_startup_error_and_stopped(
                event_tx,
                wake,
                run_id,
                format!("Không thể khởi tạo phiên kết nối: {err}"),
            );
        }
    };
    tracing::debug!(run_id, "start_runtime: session spawned");

    let screen_rx_opt = if screen.is_some() {
        Some(screen_rx)
    } else {
        None
    };

    StartOutcome::Started(Box::new(ActiveRuntime {
        run_id,
        ready: false,
        is_reconnecting: false,
        live,
        live_rx,
        screen,
        screen_rx: screen_rx_opt,
        screen_off_sentinel: None,
        ext,
    }))
}

async fn stop_pending_screen_and_audio<ExtHooks: ActiveSessionHooks>(
    audio: VoiceAudioEngine,
    ext: ExtHooks,
    screen_cancel_tx: tokio::sync::watch::Sender<bool>,
    screen_join: JoinHandle<anyhow::Result<ScreenCaptureEngine>>,
) {
    let _ = screen_cancel_tx.send(true);
    let cleanup = async move {
        let _ = tokio::task::spawn_blocking(move || {
            ext.stop_blocking();
            audio.stop();
        })
        .await;
        if let Ok(Ok(screen)) = screen_join.await {
            let _ = tokio::task::spawn_blocking(move || screen.stop()).await;
        }
    };
    if tokio::time::timeout(MEDIA_STOP_TIMEOUT, cleanup)
        .await
        .is_err()
    {
        tracing::warn!("timed out stopping pending screen/audio during startup abort");
    }
}

async fn teardown_active<ExtHooks: ActiveSessionHooks>(rt: ActiveRuntime<ExtHooks>) {
    let run_id = rt.run_id;
    tracing::debug!(run_id, "teardown_active: start");
    rt.live.request_stop();

    let screen = rt.screen;
    let ext = rt.ext;
    let media_stop = async move {
        let handle = tokio::task::spawn_blocking(move || {
            ext.stop_blocking();
            if let Some(screen) = screen {
                screen.stop();
            }
        });
        if tokio::time::timeout(MEDIA_STOP_TIMEOUT, handle)
            .await
            .is_err()
        {
            tracing::warn!(run_id, "teardown_active: timed out waiting for media stop");
        }
    };

    tokio::join!(rt.live.stop(SESSION_JOIN_TIMEOUT), media_stop);
    tracing::debug!(run_id, "teardown_active: done");
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    const TEST_IDENTITY: DesktopPlatformIdentity = DesktopPlatformIdentity {
        eis_client_name: "desktop-core-test",
        state_dir: "desktop-core-test",
    };

    const TEST_PERSONA: live_session::PromptPersona = live_session::PromptPersona {
        initial_greeting_trigger: "hello",
        base_system_instruction: "test assistant",
        desktop_screen_active_base_guidance: "",
        android_screen_active_base_guidance: "",
        screen_inactive_guidance: "",
        shared_security_and_policy_guidance: "",
        desktop_agent_execution_guidance: "",
        android_agent_execution_guidance: "",
        tool_speech_flow_blocking_guidance: "",
        tool_speech_flow_non_blocking_guidance: "",
        tool_reliability_guidance: "",
    };

    #[test]
    fn format_go_away_notice_handles_some_and_none() {
        assert_eq!(
            format_go_away_notice(Some("30s")),
            "Phiên kết nối sắp tự làm mới... (còn 30s)"
        );
        assert_eq!(
            format_go_away_notice(Some("  ")),
            "Phiên kết nối sắp tự làm mới..."
        );
        assert_eq!(
            format_go_away_notice(None),
            "Phiên kết nối sắp tự làm mới..."
        );
    }

    #[tokio::test]
    async fn recv_opt_stays_pending_when_none_and_receives_until_closed() {
        let mut none_rx: Option<mpsc::Receiver<u32>> = None;
        let timed = tokio::time::timeout(Duration::from_millis(20), recv_opt(&mut none_rx)).await;
        assert!(timed.is_err(), "recv_opt(&mut None) must stay pending");

        let (tx, rx) = mpsc::channel::<u32>(4);
        let mut some_rx = Some(rx);
        tx.send(42).await.unwrap();
        assert_eq!(recv_opt(&mut some_rx).await, Some(42));
        drop(tx);
        assert_eq!(recv_opt(&mut some_rx).await, None);
    }

    #[test]
    fn runtime_bridge_handles_missing_config_emits_notice_stopped_and_wakes() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_clone = Arc::clone(&wake_count);
        let wake: WakeCallback = Arc::new(move || {
            wake_clone.fetch_add(1, Ordering::Relaxed);
        });

        let core_cfg = CoreRuntimeConfig {
            identity: TEST_IDENTITY,
            persona: TEST_PERSONA,
            app_config: None,
            startup_error: Some("missing config".to_string()),
            tools: Arc::new(ToolRegistry::new()),
        };

        let mut bridge =
            RuntimeBridge::start(core_cfg, NoopControllerHooks, Some(wake)).expect("start bridge");
        let cmd_tx = bridge.command_sender().expect("command sender");
        cmd_tx
            .send(ControllerCommand::Start {
                run_id: 1,
                mic_muted: false,
            })
            .expect("send start");

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_notice = false;
        let mut saw_stopped = false;
        while Instant::now() < deadline && !(saw_notice && saw_stopped) {
            for ev in bridge.drain_events() {
                match ev {
                    RuntimeEvent::Core(CoreUiEvent::Notice {
                        run_id: Some(1),
                        notice,
                    }) if notice.kind == NoticeKind::Error => {
                        saw_notice = true;
                    }
                    RuntimeEvent::Core(CoreUiEvent::Stopped { run_id: 1 }) => {
                        saw_stopped = true;
                    }
                    _ => {}
                }
            }
            if !(saw_notice && saw_stopped) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        assert!(saw_notice, "expected error Notice event for run_id 1");
        assert!(saw_stopped, "expected Stopped event for run_id 1");
        assert!(
            wake_count.load(Ordering::Relaxed) >= 2,
            "expected at least 2 wakeups"
        );

        bridge.shutdown();
    }

    #[test]
    fn runtime_bridge_stop_while_idle_emits_stopped() {
        let core_cfg = CoreRuntimeConfig {
            identity: TEST_IDENTITY,
            persona: TEST_PERSONA,
            app_config: None,
            startup_error: None,
            tools: Arc::new(ToolRegistry::new()),
        };

        let mut bridge =
            RuntimeBridge::start(core_cfg, NoopControllerHooks, None).expect("start bridge");
        let cmd_tx = bridge.command_sender().expect("command sender");
        cmd_tx
            .send(ControllerCommand::Stop { run_id: 7 })
            .expect("send stop");

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_stopped = false;
        while Instant::now() < deadline && !saw_stopped {
            for ev in bridge.drain_events() {
                if matches!(ev, RuntimeEvent::Core(CoreUiEvent::Stopped { run_id: 7 })) {
                    saw_stopped = true;
                }
            }
            if !saw_stopped {
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        assert!(saw_stopped, "expected Stopped event for idle run_id 7");
        bridge.shutdown();
    }
}
