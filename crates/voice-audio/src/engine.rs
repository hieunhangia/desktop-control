use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Result, anyhow};
use bytes::Bytes;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tokio::sync::mpsc;
use tracing::{debug, warn};
#[cfg(feature = "voice-fx")]
use tracing::info;

use crate::dsp::{
    CAPTURE_APM_FRAME_SAMPLES, CAPTURE_CHUNK_SAMPLES, CAPTURE_SAMPLE_RATE, LinearResampler,
    PLAYBACK_SAMPLE_RATE, VoiceProcessor, compute_rms, f32_to_pcm16_le, pcm16_le_to_f32,
};
use crate::echo_guard::{EchoGuard, EchoGuardConfig};
#[cfg(feature = "voice-fx")]
use crate::voice_fx::{VoiceFxConfig, VoiceFxProcessor};

const PLAYBACK_RB_CAPACITY: usize = PLAYBACK_SAMPLE_RATE as usize * 10;
const RENDER_REF_RB_CAPACITY: usize = CAPTURE_SAMPLE_RATE as usize / 2;
#[cfg(feature = "playback-reference")]
const PLAYBACK_MONITOR_WINDOW_SAMPLES: usize = CAPTURE_APM_FRAME_SAMPLES * 2;
#[cfg(feature = "voice-fx")]
const PLAYBACK_FX_CHANNEL_CAPACITY: usize = 128;
const DSP_IDLE_SLEEP: Duration = Duration::from_millis(5);

/// Determine whether transitioning out of audio sending should emit `CaptureEvent::StreamEnded`.
/// Emits only when the user explicitly mutes the mic or when an active barge-in utterance ends;
/// never fires spuriously when speaker playback begins gating idle microphone input.
fn should_emit_audio_stream_end(
    was_sending: bool,
    mic_muted: bool,
    barge_in_released: bool,
) -> bool {
    was_sending && (mic_muted || barge_in_released)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureEvent {
    Chunk(Bytes),
    StreamEnded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioEvent {
    #[cfg(feature = "playback-reference")]
    PlaybackReferenceChunk {
        sample_rate: u32,
        samples: Vec<f32>,
    },
    PlaybackStateChanged(bool),
    BargeInStateChanged(bool),
    Error(String),
}

#[derive(Debug, Clone)]
pub struct AudioEngineConfig {
    pub echo_guard: EchoGuardConfig,
    pub playback_lead_ms: u32,
    #[cfg(feature = "voice-fx")]
    pub voice_fx: VoiceFxConfig,
    #[cfg(feature = "playback-reference")]
    pub emit_playback_reference: bool,
}

impl Default for AudioEngineConfig {
    fn default() -> Self {
        Self {
            echo_guard: EchoGuardConfig::default(),
            playback_lead_ms: 30,
            #[cfg(feature = "voice-fx")]
            voice_fx: VoiceFxConfig::default(),
            #[cfg(feature = "playback-reference")]
            emit_playback_reference: false,
        }
    }
}

/// Maps low-level audio device/stream errors into calm, plain Vietnamese guidance.
pub fn format_audio_error_vietnamese(context: &str, err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("permission")
        || lower.contains("access denied")
        || lower.contains("unauthorized")
    {
        return format!(
            "Chưa có quyền dùng thiết bị âm thanh ({context}). Bạn hãy kiểm tra lại quyền micro trong cài đặt máy nhé."
        );
    }
    if lower.contains("busy")
        || lower.contains("in use")
        || lower.contains("already open")
        || lower.contains("resource")
    {
        return format!(
            "Thiết bị âm thanh đang được ứng dụng khác sử dụng ({context}). Bạn thử đóng ứng dụng kia rồi bật lại nhé."
        );
    }
    if lower.contains("no input")
        || lower.contains("no output")
        || lower.contains("not found")
        || lower.contains("unavailable")
        || lower.contains("no device")
        || lower.contains("disconnected")
    {
        return format!(
            "Không tìm thấy micro hoặc loa ({context}). Bạn kiểm tra lại dây cắm hoặc thiết bị âm thanh rồi thử lại nhé."
        );
    }
    format!(
        "Âm thanh đang gặp trục trặc nhỏ ({context}). Bạn thử kiểm tra lại micro, loa rồi bắt đầu lại nhé."
    )
}

/// Returns `true` for non-fatal, transient stream notices that do not interrupt audio I/O.
pub fn is_recoverable_stream_error(kind: cpal::ErrorKind) -> bool {
    matches!(
        kind,
        cpal::ErrorKind::Xrun
            | cpal::ErrorKind::DeviceChanged
            | cpal::ErrorKind::RealtimeDenied
    )
}

/// Maps a `cpal::ErrorKind` (falling back to raw error text) into plain Vietnamese guidance.
pub fn format_cpal_error_kind_vietnamese(
    context: &str,
    kind: cpal::ErrorKind,
    raw_err: &str,
) -> String {
    match kind {
        cpal::ErrorKind::PermissionDenied => format!(
            "Chưa có quyền dùng thiết bị âm thanh ({context}). Bạn hãy kiểm tra lại quyền micro trong cài đặt máy nhé."
        ),
        cpal::ErrorKind::DeviceBusy => format!(
            "Thiết bị âm thanh đang được ứng dụng khác sử dụng ({context}). Bạn thử đóng ứng dụng kia rồi bật lại nhé."
        ),
        cpal::ErrorKind::DeviceNotAvailable => format!(
            "Không tìm thấy micro hoặc loa ({context}). Bạn kiểm tra lại dây cắm hoặc thiết bị âm thanh rồi thử lại nhé."
        ),
        _ => format_audio_error_vietnamese(context, raw_err),
    }
}

fn make_stream_error_callback(
    context: &'static str,
    stream_label: &'static str,
    controls: Arc<SharedControls>,
    event_tx: mpsc::Sender<AudioEvent>,
) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err: cpal::Error| {
        if !controls.running.load(Ordering::Acquire) {
            debug!(
                kind = ?err.kind(),
                "ignoring {stream_label} stream error during shutdown: {err}"
            );
            return;
        }
        if is_recoverable_stream_error(err.kind()) {
            debug!(
                kind = ?err.kind(),
                "transient {stream_label} stream notice: {err}"
            );
            return;
        }
        warn!(kind = ?err.kind(), "{stream_label} stream error: {err}");
        let _ = event_tx.try_send(AudioEvent::Error(format_cpal_error_kind_vietnamese(
            context,
            err.kind(),
            &err.to_string(),
        )));
    }
}

struct SharedControls {
    running: AtomicBool,
    mic_muted: AtomicBool,
    is_playing: AtomicBool,
    interrupt_epoch: AtomicU64,
    #[cfg(feature = "voice-fx")]
    fx_reset_epoch: AtomicU64,
    playback_gain_bits: AtomicU32,
}

impl SharedControls {
    fn new() -> Self {
        Self {
            running: AtomicBool::new(true),
            mic_muted: AtomicBool::new(false),
            is_playing: AtomicBool::new(false),
            interrupt_epoch: AtomicU64::new(0),
            #[cfg(feature = "voice-fx")]
            fx_reset_epoch: AtomicU64::new(0),
            playback_gain_bits: AtomicU32::new(1.0f32.to_bits()),
        }
    }
}

#[cfg(feature = "voice-fx")]
enum PlaybackIngestCmd {
    Pcm24k { epoch: u64, bytes: Bytes },
    Flush { epoch: u64 },
}

#[cfg(not(feature = "voice-fx"))]
struct DirectPlaybackIngest {
    prod: HeapProd<f32>,
    scratch: Vec<f32>,
}

/// Thread-safe native audio engine bridging `cpal` streams with the Tokio session & UI.
pub struct VoiceAudioEngine {
    controls: Arc<SharedControls>,
    #[cfg(feature = "voice-fx")]
    fx_cmd_tx: Option<std::sync::mpsc::SyncSender<PlaybackIngestCmd>>,
    #[cfg(not(feature = "voice-fx"))]
    playback_prod: std::sync::Mutex<DirectPlaybackIngest>,
    io_stop_tx: Option<std::sync::mpsc::SyncSender<()>>,
    #[cfg(feature = "voice-fx")]
    fx_thread: Option<JoinHandle<()>>,
    io_thread: Option<JoinHandle<()>>,
    dsp_thread: Option<JoinHandle<()>>,
}

impl VoiceAudioEngine {
    /// Starts the native `cpal` input/output streams and dedicated DSP (and optional playback FX) threads.
    pub fn start(
        config: AudioEngineConfig,
        capture_tx: mpsc::Sender<CaptureEvent>,
        event_tx: mpsc::Sender<AudioEvent>,
    ) -> Result<Self> {
        let controls = Arc::new(SharedControls::new());

        let playback_rb = HeapRb::<f32>::new(PLAYBACK_RB_CAPACITY);
        let (playback_prod, playback_cons) = playback_rb.split();

        let render_ref_rb = HeapRb::<f32>::new(RENDER_REF_RB_CAPACITY);
        let (render_ref_prod, render_ref_cons) = render_ref_rb.split();

        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<Result<(u32, HeapCons<f32>)>>(1);
        let (io_stop_tx, io_stop_rx) = std::sync::mpsc::sync_channel::<()>(1);
        #[cfg(feature = "voice-fx")]
        let (fx_cmd_tx, fx_cmd_rx) =
            std::sync::mpsc::sync_channel::<PlaybackIngestCmd>(PLAYBACK_FX_CHANNEL_CAPACITY);

        let io_controls = Arc::clone(&controls);
        let io_event_tx = event_tx.clone();
        let lead_ms = config.playback_lead_ms;

        let io_thread = thread::Builder::new()
            .name("audio-io".to_string())
            .spawn(move || {
                run_audio_io_thread(
                    io_controls,
                    playback_cons,
                    render_ref_prod,
                    lead_ms,
                    io_event_tx,
                    &init_tx,
                    &io_stop_rx,
                );
            })
            .map_err(|e| anyhow!(format_audio_error_vietnamese("khởi tạo luồng âm thanh", &e.to_string())))?;

        let (device_in_rate, capture_cons) = match init_rx.recv() {
            Ok(Ok(info)) => info,
            Ok(Err(err)) => {
                controls.running.store(false, Ordering::Release);
                drop(io_stop_tx);
                let _ = io_thread.join();
                return Err(err);
            }
            Err(_) => {
                controls.running.store(false, Ordering::Release);
                drop(io_stop_tx);
                let _ = io_thread.join();
                return Err(anyhow!(format_audio_error_vietnamese(
                    "khởi tạo thiết bị âm thanh",
                    "no device"
                )));
            }
        };

        let dsp_controls = Arc::clone(&controls);
        #[cfg(feature = "playback-reference")]
        let emit_playback_reference = config.emit_playback_reference;
        let dsp_thread = match thread::Builder::new()
            .name("audio-dsp".to_string())
            .spawn(move || {
                run_audio_dsp_thread(
                    &dsp_controls,
                    device_in_rate,
                    capture_cons,
                    render_ref_cons,
                    config.echo_guard,
                    #[cfg(feature = "playback-reference")]
                    emit_playback_reference,
                    &capture_tx,
                    &event_tx,
                );
            }) {
            Ok(handle) => handle,
            Err(e) => {
                controls.running.store(false, Ordering::Release);
                let _ = io_stop_tx.try_send(());
                drop(io_stop_tx);
                let _ = io_thread.join();
                return Err(anyhow!(format_audio_error_vietnamese(
                    "khởi tạo bộ lọc âm thanh",
                    &e.to_string()
                )));
            }
        };

        #[cfg(feature = "voice-fx")]
        let fx_thread = {
            if config.voice_fx.is_active() {
                info!(
                    preset = config.voice_fx.preset.as_str(),
                    pitch_semitones = config.voice_fx.pitch_semitones,
                    formant_brightness = config.voice_fx.formant_brightness,
                    chest_cut_db = config.voice_fx.chest_cut_db,
                    "Voice FX enabled on 24 kHz playback path"
                );
            }

            let fx_controls = Arc::clone(&controls);
            let fx_config = config.voice_fx;
            match thread::Builder::new()
                .name("audio-fx".to_string())
                .spawn(move || {
                    run_audio_fx_thread(&fx_controls, playback_prod, fx_config, &fx_cmd_rx);
                }) {
                Ok(handle) => handle,
                Err(e) => {
                    controls.running.store(false, Ordering::Release);
                    drop(fx_cmd_tx);
                    let _ = io_stop_tx.try_send(());
                    drop(io_stop_tx);
                    let _ = io_thread.join();
                    let _ = dsp_thread.join();
                    return Err(anyhow!(format_audio_error_vietnamese(
                        "khởi tạo bộ xử lý giọng nói",
                        &e.to_string()
                    )));
                }
            }
        };

        Ok(Self {
            controls,
            #[cfg(feature = "voice-fx")]
            fx_cmd_tx: Some(fx_cmd_tx),
            #[cfg(not(feature = "voice-fx"))]
            playback_prod: std::sync::Mutex::new(DirectPlaybackIngest {
                prod: playback_prod,
                scratch: Vec::with_capacity(2048),
            }),
            io_stop_tx: Some(io_stop_tx),
            #[cfg(feature = "voice-fx")]
            fx_thread: Some(fx_thread),
            io_thread: Some(io_thread),
            dsp_thread: Some(dsp_thread),
        })
    }

    /// Enqueues 24 kHz mono little-endian PCM16 bytes for speaker playback without blocking.
    pub fn enqueue_pcm24k(&self, pcm_bytes: Bytes) {
        if pcm_bytes.is_empty() {
            return;
        }
        #[cfg(feature = "voice-fx")]
        {
            let Some(tx) = self.fx_cmd_tx.as_ref() else {
                return;
            };
            let epoch = self.controls.fx_reset_epoch.load(Ordering::Acquire);
            if let Err(err) = tx.try_send(PlaybackIngestCmd::Pcm24k {
                epoch,
                bytes: pcm_bytes,
            }) {
                debug!(?err, "audio-fx channel unavailable during enqueue_pcm24k");
            }
        }
        #[cfg(not(feature = "voice-fx"))]
        {
            if let Ok(mut ingest) = self.playback_prod.lock() {
                ingest.scratch.clear();
                pcm16_le_to_f32(&pcm_bytes, &mut ingest.scratch);
                let DirectPlaybackIngest { prod, scratch } = &mut *ingest;
                let pushed = prod.push_slice(scratch);
                if pushed < scratch.len() {
                    debug!(
                        dropped = scratch.len() - pushed,
                        "playback ring buffer full, dropped samples"
                    );
                }
            }
        }
    }

    /// Flushes any trailing samples buffered in the voice FX processor at turn completion.
    #[cfg(feature = "voice-fx")]
    pub fn flush_playback_fx(&self) {
        let Some(tx) = self.fx_cmd_tx.as_ref() else {
            return;
        };
        let epoch = self.controls.fx_reset_epoch.load(Ordering::Acquire);
        if let Err(err) = tx.try_send(PlaybackIngestCmd::Flush { epoch }) {
            debug!(?err, "audio-fx channel unavailable during flush_playback_fx");
        }
    }

    /// Immediately flushes queued speaker playback and resets echo-guard barge-in state.
    pub fn interrupt_playback(&self) {
        #[cfg(feature = "voice-fx")]
        self.controls.fx_reset_epoch.fetch_add(1, Ordering::AcqRel);
        self.controls.interrupt_epoch.fetch_add(1, Ordering::AcqRel);
        self.controls
            .playback_gain_bits
            .store(1.0f32.to_bits(), Ordering::Release);
        self.controls.is_playing.store(false, Ordering::Release);
    }

    pub fn set_mic_muted(&self, muted: bool) {
        self.controls.mic_muted.store(muted, Ordering::Release);
    }

    /// Stops all audio streams and joins background threads cleanly.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.controls.running.store(false, Ordering::Release);
        #[cfg(feature = "voice-fx")]
        drop(self.fx_cmd_tx.take());
        if let Some(tx) = self.io_stop_tx.take() {
            let _ = tx.try_send(());
            drop(tx);
        }
        #[cfg(feature = "voice-fx")]
        if let Some(handle) = self.fx_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.io_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.dsp_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VoiceAudioEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(feature = "voice-fx")]
fn run_audio_fx_thread(
    controls: &Arc<SharedControls>,
    mut prod: HeapProd<f32>,
    voice_fx_cfg: VoiceFxConfig,
    cmd_rx: &std::sync::mpsc::Receiver<PlaybackIngestCmd>,
) {
    let mut fx = VoiceFxProcessor::new(PLAYBACK_SAMPLE_RATE, voice_fx_cfg);
    let mut local_fx_epoch = controls.fx_reset_epoch.load(Ordering::Acquire);
    let mut raw_scratch: Vec<f32> = Vec::with_capacity(2048);
    let mut fx_scratch: Vec<f32> = Vec::with_capacity(2048);

    while let Ok(cmd) = cmd_rx.recv() {
        let epoch = controls.fx_reset_epoch.load(Ordering::Acquire);
        if epoch != local_fx_epoch {
            fx.reset();
            local_fx_epoch = epoch;
        }

        match cmd {
            PlaybackIngestCmd::Pcm24k {
                epoch: cmd_epoch,
                bytes,
            } => {
                if cmd_epoch != local_fx_epoch {
                    continue;
                }
                raw_scratch.clear();
                pcm16_le_to_f32(&bytes, &mut raw_scratch);
                let to_push = if fx.is_active() {
                    fx_scratch.clear();
                    fx.process(&raw_scratch, &mut fx_scratch);
                    fx_scratch.as_slice()
                } else {
                    raw_scratch.as_slice()
                };

                let pushed = prod.push_slice(to_push);
                if pushed < to_push.len() {
                    debug!(
                        dropped = to_push.len() - pushed,
                        "playback ring buffer full, dropped samples"
                    );
                }
            }
            PlaybackIngestCmd::Flush { epoch: cmd_epoch } => {
                if cmd_epoch != local_fx_epoch || !fx.is_active() {
                    continue;
                }
                fx_scratch.clear();
                fx.flush(&mut fx_scratch);
                if !fx_scratch.is_empty() {
                    let pushed = prod.push_slice(&fx_scratch);
                    if pushed < fx_scratch.len() {
                        debug!(
                            dropped = fx_scratch.len() - pushed,
                            "playback ring buffer full during FX flush, dropped samples"
                        );
                    }
                }
            }
        }
    }
}

fn run_audio_io_thread(
    controls: Arc<SharedControls>,
    playback_cons: HeapCons<f32>,
    render_ref_prod: HeapProd<f32>,
    playback_lead_ms: u32,
    event_tx: mpsc::Sender<AudioEvent>,
    init_tx: &std::sync::mpsc::SyncSender<Result<(u32, HeapCons<f32>)>>,
    stop_rx: &std::sync::mpsc::Receiver<()>,
) {
    let setup = setup_streams(
        controls,
        playback_cons,
        render_ref_prod,
        playback_lead_ms,
        event_tx,
    );

    match setup {
        Ok((in_rate, capture_cons, _in_stream, _out_stream)) => {
            let _ = init_tx.send(Ok((in_rate, capture_cons)));
            // Park until VoiceAudioEngine::stop/Drop signals shutdown so !Send streams stay on this thread.
            let _ = stop_rx.recv();
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
        }
    }
}

fn setup_streams(
    controls: Arc<SharedControls>,
    playback_cons: HeapCons<f32>,
    render_ref_prod: HeapProd<f32>,
    playback_lead_ms: u32,
    event_tx: mpsc::Sender<AudioEvent>,
) -> Result<(u32, HeapCons<f32>, cpal::Stream, cpal::Stream)> {
    let host = cpal::default_host();

    let input_device = host
        .default_input_device()
        .ok_or_else(|| anyhow!(format_audio_error_vietnamese("micro", "no input device")))?;
    let output_device = host
        .default_output_device()
        .ok_or_else(|| anyhow!(format_audio_error_vietnamese("loa", "no output device")))?;

    let in_supported = input_device.default_input_config().map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "cấu hình micro",
            e.kind(),
            &e.to_string()
        ))
    })?;
    let out_supported = output_device.default_output_config().map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "cấu hình loa",
            e.kind(),
            &e.to_string()
        ))
    })?;

    let in_format = in_supported.sample_format();
    let in_config: StreamConfig = in_supported.into();
    let in_rate = in_config.sample_rate;
    let in_channels = in_config.channels as usize;

    let out_format = out_supported.sample_format();
    let out_config: StreamConfig = out_supported.into();
    let out_rate = out_config.sample_rate;
    let out_channels = out_config.channels as usize;

    let capture_rb_cap = (in_rate as usize / 2).max(CAPTURE_SAMPLE_RATE as usize / 2);
    let capture_rb = HeapRb::<f32>::new(capture_rb_cap);
    let (capture_prod, capture_cons) = capture_rb.split();

    let in_err_tx = event_tx.clone();
    let in_stream = build_input_stream(
        &input_device,
        &in_config,
        in_format,
        in_channels,
        Arc::clone(&controls),
        capture_prod,
        in_err_tx,
    )?;

    let out_stream = build_output_stream(OutputStreamParams {
        device: &output_device,
        config: &out_config,
        format: out_format,
        channels: out_channels,
        out_rate,
        lead_ms: playback_lead_ms,
        controls,
        playback_cons,
        render_ref_prod,
        event_tx,
    })?;

    in_stream.play().map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "bật micro",
            e.kind(),
            &e.to_string()
        ))
    })?;
    out_stream.play().map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "bật loa",
            e.kind(),
            &e.to_string()
        ))
    })?;

    Ok((in_rate, capture_cons, in_stream, out_stream))
}

fn build_input_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    channels: usize,
    controls: Arc<SharedControls>,
    mut prod: HeapProd<f32>,
    event_tx: mpsc::Sender<AudioEvent>,
) -> Result<cpal::Stream> {
    let err_fn = make_stream_error_callback("micro", "input", controls, event_tx);

    let stream = match format {
        SampleFormat::F32 => device.build_input_stream(
            *config,
            move |data: &[f32], _| push_input_samples(data, channels, &mut prod),
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            *config,
            move |data: &[i16], _| push_input_samples(data, channels, &mut prod),
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            *config,
            move |data: &[u16], _| push_input_samples(data, channels, &mut prod),
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            *config,
            move |data: &[i32], _| push_input_samples(data, channels, &mut prod),
            err_fn,
            None,
        ),
        other => {
            return Err(anyhow!(format_audio_error_vietnamese(
                "định dạng micro",
                &format!("unsupported sample format {other:?}")
            )));
        }
    };

    stream.map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "mở micro",
            e.kind(),
            &e.to_string()
        ))
    })
}

fn push_input_samples<T: Sample>(data: &[T], channels: usize, prod: &mut HeapProd<f32>)
where
    f32: FromSample<T>,
{
    let ch = channels.max(1);
    let mut buf = [0.0f32; 256];
    let mut count = 0usize;

    for frame in data.chunks_exact(ch) {
        let mut sum = 0.0f32;
        for &s in frame {
            sum += f32::from_sample(s);
        }
        buf[count] = sum / ch as f32;
        count += 1;
        if count == buf.len() {
            let _ = prod.push_slice(&buf[..count]);
            count = 0;
        }
    }
    if count > 0 {
        let _ = prod.push_slice(&buf[..count]);
    }
}

struct OutputRenderState {
    controls: Arc<SharedControls>,
    playback_cons: HeapCons<f32>,
    render_ref_prod: HeapProd<f32>,
    resampler_out: LinearResampler,
    resampler_ref: LinearResampler,
    lead_samples: usize,
    was_playing: bool,
    local_epoch: u64,
    out_scratch: Vec<f32>,
    ref_scratch: Vec<f32>,
    out_cursor: usize,
}

impl OutputRenderState {
    fn new(
        controls: Arc<SharedControls>,
        playback_cons: HeapCons<f32>,
        render_ref_prod: HeapProd<f32>,
        out_rate: u32,
        lead_ms: u32,
    ) -> Self {
        let lead_samples = ((PLAYBACK_SAMPLE_RATE as usize * lead_ms as usize) / 1000).max(1);
        let local_epoch = controls.interrupt_epoch.load(Ordering::Acquire);
        Self {
            controls,
            playback_cons,
            render_ref_prod,
            resampler_out: LinearResampler::new(PLAYBACK_SAMPLE_RATE, out_rate),
            resampler_ref: LinearResampler::new(out_rate, CAPTURE_SAMPLE_RATE),
            lead_samples,
            was_playing: false,
            local_epoch,
            out_scratch: Vec::with_capacity(4096),
            ref_scratch: Vec::with_capacity(1024),
            out_cursor: 0,
        }
    }

    fn fill_output<T>(&mut self, data: &mut [T], channels: usize)
    where
        T: Sample + FromSample<f32>,
    {
        let ch = channels.max(1);
        let total_frames = data.len() / ch;
        if total_frames == 0 {
            return;
        }

        let epoch = self.controls.interrupt_epoch.load(Ordering::Acquire);
        if epoch != self.local_epoch {
            self.local_epoch = epoch;
            self.playback_cons.clear();
            self.resampler_out.reset();
            self.resampler_ref.reset();
            self.out_scratch.clear();
            self.out_cursor = 0;
            self.was_playing = false;
            self.controls.is_playing.store(false, Ordering::Release);
        }

        if !self.was_playing && self.playback_cons.occupied_len() >= self.lead_samples {
            self.was_playing = true;
            self.controls.is_playing.store(true, Ordering::Release);
        }

        let mut mono_played = [0.0f32; 256];
        let mut frame_offset = 0usize;
        while frame_offset < total_frames {
            let chunk_frames = (total_frames - frame_offset).min(256);

            if !self.was_playing {
                mono_played[..chunk_frames].fill(0.0);
                let start = frame_offset * ch;
                let end = (frame_offset + chunk_frames) * ch;
                for sample in &mut data[start..end] {
                    *sample = Sample::EQUILIBRIUM;
                }
            } else {
                while (self.out_scratch.len() - self.out_cursor) < chunk_frames {
                    if self.out_cursor > 0 {
                        let remaining = self.out_scratch.len() - self.out_cursor;
                        self.out_scratch.copy_within(self.out_cursor.., 0);
                        self.out_scratch.truncate(remaining);
                        self.out_cursor = 0;
                    }

                    let mut in_24k = [0.0f32; 256];
                    let popped = self.playback_cons.pop_slice(&mut in_24k);
                    if popped == 0 {
                        break;
                    }
                    self.resampler_out
                        .process(&in_24k[..popped], &mut self.out_scratch);
                }

                let available = (self.out_scratch.len() - self.out_cursor).min(chunk_frames);
                let gain =
                    f32::from_bits(self.controls.playback_gain_bits.load(Ordering::Relaxed));

                for (i, played_slot) in mono_played[..available].iter_mut().enumerate() {
                    let s = (self.out_scratch[self.out_cursor + i] * gain).clamp(-1.0, 1.0);
                    *played_slot = s;
                    let converted = T::from_sample(s);
                    let base = (frame_offset + i) * ch;
                    for c in 0..ch {
                        data[base + c] = converted;
                    }
                }
                self.out_cursor += available;

                if available < chunk_frames {
                    mono_played[available..chunk_frames].fill(0.0);
                    let start = (frame_offset + available) * ch;
                    let end = (frame_offset + chunk_frames) * ch;
                    for sample in &mut data[start..end] {
                        *sample = Sample::EQUILIBRIUM;
                    }
                    self.was_playing = false;
                    self.controls.is_playing.store(false, Ordering::Release);
                }
            }

            self.ref_scratch.clear();
            self.resampler_ref
                .process(&mono_played[..chunk_frames], &mut self.ref_scratch);
            let _ = self.render_ref_prod.push_slice(&self.ref_scratch);

            frame_offset += chunk_frames;
        }
    }
}

struct OutputStreamParams<'a> {
    device: &'a cpal::Device,
    config: &'a StreamConfig,
    format: SampleFormat,
    channels: usize,
    out_rate: u32,
    lead_ms: u32,
    controls: Arc<SharedControls>,
    playback_cons: HeapCons<f32>,
    render_ref_prod: HeapProd<f32>,
    event_tx: mpsc::Sender<AudioEvent>,
}

fn build_output_stream(params: OutputStreamParams<'_>) -> Result<cpal::Stream> {
    let OutputStreamParams {
        device,
        config,
        format,
        channels,
        out_rate,
        lead_ms,
        controls,
        playback_cons,
        render_ref_prod,
        event_tx,
    } = params;
    let err_controls = Arc::clone(&controls);
    let mut state = OutputRenderState::new(
        controls,
        playback_cons,
        render_ref_prod,
        out_rate,
        lead_ms,
    );

    let err_fn = make_stream_error_callback("loa", "output", err_controls, event_tx);

    let stream = match format {
        SampleFormat::F32 => device.build_output_stream(
            *config,
            move |data: &mut [f32], _| state.fill_output(data, channels),
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            *config,
            move |data: &mut [i16], _| state.fill_output(data, channels),
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            *config,
            move |data: &mut [u16], _| state.fill_output(data, channels),
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream(
            *config,
            move |data: &mut [i32], _| state.fill_output(data, channels),
            err_fn,
            None,
        ),
        other => {
            return Err(anyhow!(format_audio_error_vietnamese(
                "định dạng loa",
                &format!("unsupported sample format {other:?}")
            )));
        }
    };

    stream.map_err(|e| {
        anyhow!(format_cpal_error_kind_vietnamese(
            "mở loa",
            e.kind(),
            &e.to_string()
        ))
    })
}

fn compact_cursor(buf: &mut Vec<f32>, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    if *cursor >= buf.len() {
        buf.clear();
    } else {
        let remaining = buf.len() - *cursor;
        buf.copy_within(*cursor.., 0);
        buf.truncate(remaining);
    }
    *cursor = 0;
}

#[allow(clippy::too_many_arguments)]
fn run_audio_dsp_thread(
    controls: &Arc<SharedControls>,
    device_in_rate: u32,
    mut capture_cons: HeapCons<f32>,
    mut render_ref_cons: HeapCons<f32>,
    echo_guard_cfg: EchoGuardConfig,
    #[cfg(feature = "playback-reference")] emit_playback_reference: bool,
    capture_tx: &mpsc::Sender<CaptureEvent>,
    event_tx: &mpsc::Sender<AudioEvent>,
) {
    let mut processor = VoiceProcessor::new();
    let mut echo_guard = EchoGuard::new(echo_guard_cfg);
    let mut capture_resampler = LinearResampler::new(device_in_rate, CAPTURE_SAMPLE_RATE);

    let pre_roll_cap = echo_guard_cfg.barge_in_trigger_chunks.max(1) as usize;
    let mut pre_roll: VecDeque<Bytes> = VecDeque::with_capacity(pre_roll_cap);
    let mut was_sending_to_gemini = false;

    let mut render_accum: Vec<f32> = Vec::with_capacity(1024);
    let mut render_cursor = 0usize;
    #[cfg(feature = "playback-reference")]
    let mut playback_monitor_accum: Vec<f32> = if emit_playback_reference {
        Vec::with_capacity(PLAYBACK_MONITOR_WINDOW_SAMPLES)
    } else {
        Vec::new()
    };
    let mut capture_16k_accum: Vec<f32> = Vec::with_capacity(2048);
    let mut capture_16k_cursor = 0usize;
    let mut processed_chunk: Vec<f32> = Vec::with_capacity(CAPTURE_CHUNK_SAMPLES * 2);
    let mut processed_cursor = 0usize;
    let mut pcm_bytes: Vec<u8> = Vec::with_capacity(CAPTURE_CHUNK_SAMPLES * 2);

    let mut last_playing = false;
    let mut last_muted = false;
    let mut last_epoch = controls.interrupt_epoch.load(Ordering::Acquire);

    let mut scratch_pop = [0.0f32; 512];
    let mut frame_10ms = [0.0f32; CAPTURE_APM_FRAME_SAMPLES];
    let mut out_10ms = [0.0f32; CAPTURE_APM_FRAME_SAMPLES];

    while controls.running.load(Ordering::Acquire) {
        let mut did_work = false;

        let epoch = controls.interrupt_epoch.load(Ordering::Acquire);
        if epoch != last_epoch {
            last_epoch = epoch;
            let was_barge_in = echo_guard.is_barge_in_active();
            echo_guard.on_server_interrupted();
            pre_roll.clear();
            if was_barge_in {
                let _ = event_tx.try_send(AudioEvent::BargeInStateChanged(false));
            }
            #[cfg(feature = "playback-reference")]
            playback_monitor_accum.clear();
        }

        let is_playing = controls.is_playing.load(Ordering::Acquire);
        if is_playing != last_playing {
            last_playing = is_playing;
            let _ = event_tx.try_send(AudioEvent::PlaybackStateChanged(is_playing));
            #[cfg(feature = "playback-reference")]
            if !is_playing {
                playback_monitor_accum.clear();
            }
        }

        // Feed far-end render reference first (render-before-capture ordering for AEC3).
        loop {
            let n = render_ref_cons.pop_slice(&mut scratch_pop);
            if n == 0 {
                break;
            }
            did_work = true;
            compact_cursor(&mut render_accum, &mut render_cursor);
            render_accum.extend_from_slice(&scratch_pop[..n]);
            while render_accum.len() - render_cursor >= CAPTURE_APM_FRAME_SAMPLES {
                frame_10ms.copy_from_slice(
                    &render_accum[render_cursor..render_cursor + CAPTURE_APM_FRAME_SAMPLES],
                );
                render_cursor += CAPTURE_APM_FRAME_SAMPLES;
                processor.feed_render_10ms(&frame_10ms);

                #[cfg(feature = "playback-reference")]
                if emit_playback_reference {
                    if is_playing {
                        playback_monitor_accum.extend_from_slice(&frame_10ms);
                        while playback_monitor_accum.len() >= PLAYBACK_MONITOR_WINDOW_SAMPLES {
                            let samples: Vec<f32> = playback_monitor_accum
                                .drain(..PLAYBACK_MONITOR_WINDOW_SAMPLES)
                                .collect();
                            let _ = event_tx.try_send(AudioEvent::PlaybackReferenceChunk {
                                sample_rate: CAPTURE_SAMPLE_RATE,
                                samples,
                            });
                        }
                    } else {
                        playback_monitor_accum.clear();
                    }
                }
            }
            if render_cursor == render_accum.len() {
                render_accum.clear();
                render_cursor = 0;
            }
        }

        let mic_muted = controls.mic_muted.load(Ordering::Acquire);
        if mic_muted {
            if !last_muted {
                last_muted = true;
                let decision = echo_guard.evaluate_chunk(0.0, is_playing, true);
                controls
                    .playback_gain_bits
                    .store(decision.playback_gain.to_bits(), Ordering::Release);
                if should_emit_audio_stream_end(was_sending_to_gemini, true, false) {
                    let _ = capture_tx.try_send(CaptureEvent::StreamEnded);
                }
                was_sending_to_gemini = false;
                pre_roll.clear();
                if decision.barge_in_changed {
                    let _ = event_tx.try_send(AudioEvent::BargeInStateChanged(false));
                }
            }
            // Drain capture RB so stale audio never accumulates while muted.
            while capture_cons.pop_slice(&mut scratch_pop) > 0 {
                did_work = true;
            }
            capture_16k_accum.clear();
            capture_16k_cursor = 0;
            processed_chunk.clear();
            processed_cursor = 0;
            capture_resampler.reset();
        } else {
            last_muted = false;
            loop {
                let n = capture_cons.pop_slice(&mut scratch_pop);
                if n == 0 {
                    break;
                }
                did_work = true;
                compact_cursor(&mut capture_16k_accum, &mut capture_16k_cursor);
                capture_resampler.process(&scratch_pop[..n], &mut capture_16k_accum);
            }

            while capture_16k_accum.len() - capture_16k_cursor >= CAPTURE_APM_FRAME_SAMPLES {
                did_work = true;
                frame_10ms.copy_from_slice(
                    &capture_16k_accum
                        [capture_16k_cursor..capture_16k_cursor + CAPTURE_APM_FRAME_SAMPLES],
                );
                capture_16k_cursor += CAPTURE_APM_FRAME_SAMPLES;

                processor.process_capture_10ms(&frame_10ms, &mut out_10ms);
                compact_cursor(&mut processed_chunk, &mut processed_cursor);
                processed_chunk.extend_from_slice(&out_10ms);

                if processed_chunk.len() - processed_cursor >= CAPTURE_CHUNK_SAMPLES {
                    let chunk =
                        &processed_chunk[processed_cursor..processed_cursor + CAPTURE_CHUNK_SAMPLES];
                    let rms = compute_rms(chunk);
                    let in_gate_window = is_playing || echo_guard.is_in_hangover();
                    let decision = echo_guard.evaluate_chunk(rms, is_playing, false);

                    controls
                        .playback_gain_bits
                        .store(decision.playback_gain.to_bits(), Ordering::Release);

                    if decision.barge_in_changed {
                        let _ = event_tx
                            .try_send(AudioEvent::BargeInStateChanged(decision.barge_in_active));
                    }

                    if decision.send_to_gemini || in_gate_window {
                        pcm_bytes.clear();
                        f32_to_pcm16_le(chunk, &mut pcm_bytes);
                        let encoded = Bytes::copy_from_slice(&pcm_bytes);
                        if decision.send_to_gemini {
                            if decision.trigger_local_interrupt {
                                while let Some(prev) = pre_roll.pop_front() {
                                    let _ = capture_tx.try_send(CaptureEvent::Chunk(prev));
                                }
                            } else {
                                pre_roll.clear();
                            }
                            let _ = capture_tx.try_send(CaptureEvent::Chunk(encoded));
                            was_sending_to_gemini = true;
                        } else {
                            let barge_in_released =
                                decision.barge_in_changed && !decision.barge_in_active;
                            if should_emit_audio_stream_end(
                                was_sending_to_gemini,
                                false,
                                barge_in_released,
                            ) {
                                let _ = capture_tx.try_send(CaptureEvent::StreamEnded);
                            }
                            was_sending_to_gemini = false;
                            if pre_roll.len() >= pre_roll_cap {
                                pre_roll.pop_front();
                            }
                            pre_roll.push_back(encoded);
                        }
                    }

                    processed_cursor += CAPTURE_CHUNK_SAMPLES;
                    if processed_cursor == processed_chunk.len() {
                        processed_chunk.clear();
                        processed_cursor = 0;
                    }
                }
            }
            if capture_16k_cursor == capture_16k_accum.len() {
                capture_16k_accum.clear();
                capture_16k_cursor = 0;
            }
        }

        if !did_work {
            thread::sleep(DSP_IDLE_SLEEP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>() {}

    #[test]
    fn voice_audio_engine_is_send() {
        assert_send::<VoiceAudioEngine>();
    }

    #[test]
    fn format_audio_error_vietnamese_maps_common_errors() {
        let missing = format_audio_error_vietnamese("micro", "No input device available");
        assert!(missing.contains("Không tìm thấy micro hoặc loa"));

        let perm = format_audio_error_vietnamese("micro", "Permission denied by OS");
        assert!(perm.contains("Chưa có quyền dùng thiết bị âm thanh"));

        let busy = format_audio_error_vietnamese("loa", "Device is busy / in use");
        assert!(busy.contains("đang được ứng dụng khác sử dụng"));

        let unknown = format_audio_error_vietnamese("loa", "unexpected backend code 0x1234");
        assert!(unknown.contains("Âm thanh đang gặp trục trặc nhỏ"));
        assert!(!unknown.contains("0x1234"));
    }

    #[test]
    fn recoverable_stream_error_classifies_xrun_vs_fatal_kinds() {
        assert!(is_recoverable_stream_error(cpal::ErrorKind::Xrun));
        assert!(is_recoverable_stream_error(cpal::ErrorKind::DeviceChanged));
        assert!(is_recoverable_stream_error(cpal::ErrorKind::RealtimeDenied));

        assert!(!is_recoverable_stream_error(
            cpal::ErrorKind::DeviceNotAvailable
        ));
        assert!(!is_recoverable_stream_error(
            cpal::ErrorKind::PermissionDenied
        ));
        assert!(!is_recoverable_stream_error(cpal::ErrorKind::DeviceBusy));
        assert!(!is_recoverable_stream_error(
            cpal::ErrorKind::StreamInvalidated
        ));
    }

    #[test]
    fn format_cpal_error_kind_vietnamese_maps_structured_kinds_regardless_of_raw_text() {
        let perm = format_cpal_error_kind_vietnamese(
            "micro",
            cpal::ErrorKind::PermissionDenied,
            "HRESULT 0x88890004",
        );
        assert_eq!(
            perm,
            "Chưa có quyền dùng thiết bị âm thanh (micro). Bạn hãy kiểm tra lại quyền micro trong cài đặt máy nhé."
        );

        let busy = format_cpal_error_kind_vietnamese(
            "loa",
            cpal::ErrorKind::DeviceBusy,
            "HRESULT 0x8889000A",
        );
        assert_eq!(
            busy,
            "Thiết bị âm thanh đang được ứng dụng khác sử dụng (loa). Bạn thử đóng ứng dụng kia rồi bật lại nhé."
        );

        let missing = format_cpal_error_kind_vietnamese(
            "micro",
            cpal::ErrorKind::DeviceNotAvailable,
            "HRESULT 0x88890004",
        );
        assert_eq!(
            missing,
            "Không tìm thấy micro hoặc loa (micro). Bạn kiểm tra lại dây cắm hoặc thiết bị âm thanh rồi thử lại nhé."
        );

        let other = format_cpal_error_kind_vietnamese(
            "loa",
            cpal::ErrorKind::Other,
            "unexpected localized error 0x88890004",
        );
        assert_eq!(
            other,
            "Âm thanh đang gặp trục trặc nhỏ (loa). Bạn thử kiểm tra lại micro, loa rồi bắt đầu lại nhé."
        );
    }

    fn make_test_render_state(
        out_rate: u32,
        lead_ms: u32,
    ) -> (
        Arc<SharedControls>,
        HeapProd<f32>,
        HeapCons<f32>,
        OutputRenderState,
    ) {
        let controls = Arc::new(SharedControls::new());
        let playback_rb = HeapRb::<f32>::new(PLAYBACK_RB_CAPACITY);
        let (playback_prod, playback_cons) = playback_rb.split();
        let render_ref_rb = HeapRb::<f32>::new(RENDER_REF_RB_CAPACITY);
        let (render_ref_prod, render_ref_cons) = render_ref_rb.split();
        let state = OutputRenderState::new(
            Arc::clone(&controls),
            playback_cons,
            render_ref_prod,
            out_rate,
            lead_ms,
        );
        (controls, playback_prod, render_ref_cons, state)
    }

    #[test]
    fn output_render_state_stays_silent_before_lead_samples_reached() {
        let (controls, mut playback_prod, mut render_ref_cons, mut state) =
            make_test_render_state(48_000, 30);

        // 30 ms at 24 kHz = 720 samples; push only 200 samples.
        let few = vec![0.5f32; 200];
        playback_prod.push_slice(&few);

        let mut out_stereo = vec![1.0f32; 512 * 2];
        state.fill_output(&mut out_stereo, 2);

        assert!(!controls.is_playing.load(Ordering::Acquire));
        assert!(out_stereo.iter().all(|&s| s == 0.0));

        let mut ref_buf = vec![1.0f32; 512];
        let popped = render_ref_cons.pop_slice(&mut ref_buf);
        assert!(popped > 0);
        assert!(ref_buf[..popped].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn output_render_state_applies_duck_gain_to_speaker_and_aec3_reference() {
        let (controls, mut playback_prod, mut render_ref_cons, mut state) =
            make_test_render_state(24_000, 10);

        // 10 ms at 24 kHz = 240 samples; push 1,200 samples of constant 0.8.
        let samples = vec![0.8f32; 1200];
        playback_prod.push_slice(&samples);
        controls
            .playback_gain_bits
            .store(0.22f32.to_bits(), Ordering::Release);

        let mut out_mono = vec![0.0f32; 512];
        state.fill_output(&mut out_mono, 1);

        assert!(controls.is_playing.load(Ordering::Acquire));
        let expected = 0.8 * 0.22;
        for &s in &out_mono {
            assert!((s - expected).abs() < 1e-4, "expected {expected}, got {s}");
        }

        let mut ref_buf = vec![0.0f32; 512];
        let popped = render_ref_cons.pop_slice(&mut ref_buf);
        assert!(popped > 100);
        // Skip first sample for linear resampler boundary ramp from None.
        for &r in &ref_buf[1..popped] {
            assert!(
                (r - expected).abs() < 1e-3,
                "reference should match ducked speaker output {expected}, got {r}"
            );
        }
    }

    #[test]
    fn output_render_state_handles_underrun_cleanly_in_multi_chunk_callback() {
        let (controls, mut playback_prod, mut render_ref_cons, mut state) =
            make_test_render_state(24_000, 10);

        // Push 300 samples (>= 240 lead, < 768 callback frames).
        let samples = vec![0.5f32; 300];
        playback_prod.push_slice(&samples);

        let mut out_mono = vec![9.0f32; 768];
        state.fill_output(&mut out_mono, 1);

        assert!(!controls.is_playing.load(Ordering::Acquire));
        // First 299-300 samples played, remaining frames (including chunk 3: 512..768) exact silence.
        assert!(out_mono[..299].iter().all(|&s| (s - 0.5).abs() < 1e-5));
        assert!(out_mono[300..].iter().all(|&s| s == 0.0));

        // Even if new samples arrive later, callback must not re-enter playback mid-callback;
        // verify reference buffer received samples for the full 768-frame callback.
        let mut ref_buf = vec![0.0f32; 1024];
        let popped = render_ref_cons.pop_slice(&mut ref_buf);
        assert!(popped > 400);
        assert!(ref_buf[popped - 50..popped].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn output_render_state_interrupt_epoch_flushes_immediately() {
        let (controls, mut playback_prod, _render_ref_cons, mut state) =
            make_test_render_state(24_000, 10);

        let samples = vec![0.6f32; 1000];
        playback_prod.push_slice(&samples);

        let mut first = vec![0.0f32; 256];
        state.fill_output(&mut first, 1);
        assert!(controls.is_playing.load(Ordering::Acquire));

        // Trigger interrupt_epoch bump while samples remain buffered.
        controls.interrupt_epoch.fetch_add(1, Ordering::AcqRel);

        let mut after_interrupt = vec![1.0f32; 256];
        state.fill_output(&mut after_interrupt, 1);
        assert!(!controls.is_playing.load(Ordering::Acquire));
        assert!(after_interrupt.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn audio_stream_end_emits_only_on_mute_or_barge_in_release() {
        assert!(!should_emit_audio_stream_end(false, false, false));
        assert!(!should_emit_audio_stream_end(false, true, false));
        assert!(!should_emit_audio_stream_end(false, false, true));
        assert!(!should_emit_audio_stream_end(true, false, false));
        assert!(should_emit_audio_stream_end(true, true, false));
        assert!(should_emit_audio_stream_end(true, false, true));
    }

    #[cfg(feature = "voice-fx")]
    #[test]
    fn audio_fx_thread_drops_stale_chunks_after_interrupt_epoch_bump() {
        let controls = Arc::new(SharedControls::new());
        let rb = HeapRb::<f32>::new(128);
        let (prod, mut cons) = rb.split();
        let (cmd_tx, cmd_rx) = std::sync::mpsc::sync_channel::<PlaybackIngestCmd>(8);

        let stale_pcm = 16_384i16.to_le_bytes();
        let fresh_pcm = (-16_384i16).to_le_bytes();

        cmd_tx
            .send(PlaybackIngestCmd::Pcm24k {
                epoch: 0,
                bytes: Bytes::copy_from_slice(&stale_pcm),
            })
            .unwrap();
        controls.fx_reset_epoch.fetch_add(1, Ordering::AcqRel);
        cmd_tx
            .send(PlaybackIngestCmd::Pcm24k {
                epoch: 1,
                bytes: Bytes::copy_from_slice(&fresh_pcm),
            })
            .unwrap();
        drop(cmd_tx);

        run_audio_fx_thread(&controls, prod, VoiceFxConfig::default(), &cmd_rx);

        let mut out = [0.0f32; 16];
        let popped = cons.pop_slice(&mut out);
        assert_eq!(popped, 1);
        assert!(out[0] < 0.0, "expected only fresh negative sample, got {}", out[0]);
    }
}
