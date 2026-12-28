use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use agent_tools::avatar_state::SetAvatarStateTool;
use android_bridge_core::host::CoreUiStatus;
use android_bridge_core::runtime::AndroidSessionHooks;
use anyhow::Result;
use avatar_core::{
    AvatarAnimator, AvatarCatalog, AvatarEmotion, AvatarGesture, AvatarModel, AvatarPose,
    AvatarRig, AvatarSourceKind, AvatarStateCommand, FrameSnapshot, LipSyncAnalyzer,
    LipSyncSample, VrmaLibrary, format_avatar_load_error_vietnamese,
    format_missing_vrma_idle_error_vietnamese, load_avatar_entry,
};
use live_session::ToolRegistry;
use session_runtime::{LiveVoiceSessionEvent, LiveVoiceSessionOptions};
use tokio::sync::broadcast::{self, error::TryRecvError};

const DEFAULT_LIP_SYNC_SAMPLE_RATE: u32 = 16_000;
const DEFAULT_ASPECT: f32 = 260.0 / 320.0;
const DEFAULT_DT_SEC: f32 = 1.0 / 60.0;
const MIN_DT_SEC: f32 = 1e-4;
const MAX_DT_SEC: f32 = 0.1;
const ACTIVE_FRAME_INTERVAL_MS: u32 = 16;
const IDLE_FRAME_INTERVAL_MS: u32 = 33;
const MULTI_MODEL_HINT: &str = "Vui lòng chọn model mặc định trong Cài đặt.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarModelSummary {
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarCatalogSummary {
    pub models: Vec<AvatarModelSummary>,
    pub has_required_idle_vrma: bool,
    pub action_clips: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarStatusSnapshot {
    pub ready: bool,
    pub active_model_label: Option<String>,
    pub active_model_kind: Option<String>,
    pub has_required_idle_vrma: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvatarStepOutcome {
    pub rendered: bool,
    pub next_frame_interval_ms: u32,
}

fn kind_as_str(kind: AvatarSourceKind) -> &'static str {
    match kind {
        AvatarSourceKind::Vrm => "vrm",
        AvatarSourceKind::PmxDir => "pmx_dir",
        AvatarSourceKind::PmxZip => "pmx_zip",
    }
}

struct LipSyncBridge {
    sample_rate: u32,
    analyzer: LipSyncAnalyzer,
    last_was_silent: bool,
}

impl Default for LipSyncBridge {
    fn default() -> Self {
        Self {
            sample_rate: DEFAULT_LIP_SYNC_SAMPLE_RATE,
            analyzer: LipSyncAnalyzer::new(DEFAULT_LIP_SYNC_SAMPLE_RATE),
            last_was_silent: true,
        }
    }
}

impl LipSyncBridge {
    fn process_chunk(&mut self, sample_rate: u32, samples: &[f32]) -> Option<LipSyncSample> {
        let rate = sample_rate.max(1);
        if rate != self.sample_rate {
            self.sample_rate = rate;
            self.analyzer = LipSyncAnalyzer::new(rate);
        }
        let sample = self.analyzer.analyze(samples);
        let is_silent = sample.is_silent();
        if is_silent && self.last_was_silent {
            return None;
        }
        self.last_was_silent = is_silent;
        Some(sample)
    }

    fn reset(&mut self) {
        self.last_was_silent = true;
    }
}

#[derive(Default)]
struct SessionSignals {
    lip_sync: LipSyncBridge,
    pending_lip_sync: Option<LipSyncSample>,
    session_active: bool,
    speaking: bool,
    listening: bool,
    thinking: bool,
}

struct RenderState {
    model: Option<Arc<AvatarModel>>,
    rig: Option<AvatarRig>,
    vrma_library: Arc<VrmaLibrary>,
    has_required_idle_vrma: bool,
    action_clips: Vec<String>,
    active_model_label: Option<String>,
    active_model_kind: Option<String>,
    last_error: Option<String>,
    animator: AvatarAnimator,
    avatar_state_rx: broadcast::Receiver<AvatarStateCommand>,
    last_tick: Option<Instant>,
}

impl RenderState {
    fn status_snapshot(&self) -> AvatarStatusSnapshot {
        AvatarStatusSnapshot {
            ready: self.model.is_some() && self.rig.is_some(),
            active_model_label: self.active_model_label.clone(),
            active_model_kind: self.active_model_kind.clone(),
            has_required_idle_vrma: self.has_required_idle_vrma,
            error: self.last_error.clone(),
        }
    }

    fn clear_loaded_model(&mut self) {
        self.model = None;
        self.rig = None;
        self.active_model_label = None;
        self.active_model_kind = None;
        self.last_tick = None;
    }
}

pub struct MobileAvatarEngine {
    signals: Mutex<SessionSignals>,
    render: Mutex<RenderState>,
    avatar_state_tx: broadcast::Sender<AvatarStateCommand>,
}

impl Default for MobileAvatarEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl MobileAvatarEngine {
    pub fn new() -> Self {
        let (tx, rx) = broadcast::channel(32);
        Self {
            signals: Mutex::new(SessionSignals::default()),
            render: Mutex::new(RenderState {
                model: None,
                rig: None,
                vrma_library: Arc::new(VrmaLibrary::new()),
                has_required_idle_vrma: false,
                action_clips: Vec::new(),
                active_model_label: None,
                active_model_kind: None,
                last_error: None,
                animator: AvatarAnimator::new(),
                avatar_state_rx: rx,
                last_tick: None,
            }),
            avatar_state_tx: tx,
        }
    }

    pub fn list_models(avatar_dir: &Path) -> AvatarCatalogSummary {
        let (_anim_dir, vrma_library) = VrmaLibrary::ensure_and_load_from_avatar_dir(avatar_dir);
        let has_required_idle_vrma = vrma_library.has_required_idle();
        let action_clips = vrma_library.action_clip_names();

        match AvatarCatalog::ensure_and_discover(avatar_dir) {
            Ok(catalog) => {
                let models = catalog
                    .entries()
                    .iter()
                    .map(|entry| AvatarModelSummary {
                        label: entry.label.clone(),
                        kind: kind_as_str(entry.kind).to_string(),
                    })
                    .collect();
                AvatarCatalogSummary {
                    models,
                    has_required_idle_vrma,
                    action_clips,
                    error: None,
                }
            }
            Err(err) => AvatarCatalogSummary {
                models: Vec::new(),
                has_required_idle_vrma,
                action_clips,
                error: Some(format!("{err:#}")),
            },
        }
    }

    pub fn configure(&self, avatar_dir: &Path, selected_model: Option<&str>) -> AvatarStatusSnapshot {
        // Perform all disk I/O outside the state mutex.
        let (anim_dir, vrma_library) = VrmaLibrary::ensure_and_load_from_avatar_dir(avatar_dir);
        let has_required_idle = vrma_library.has_required_idle();
        let action_clips = vrma_library.action_clip_names();
        let vrma_library = Arc::new(vrma_library);

        let catalog = match AvatarCatalog::ensure_and_discover(avatar_dir) {
            Ok(cat) => cat,
            Err(err) => {
                let msg = format!("{err:#}");
                let mut render = self.lock_render();
                render.clear_loaded_model();
                render.vrma_library = vrma_library;
                render.has_required_idle_vrma = has_required_idle;
                render.action_clips = action_clips;
                render.last_error = Some(msg);
                return render.status_snapshot();
            }
        };

        let entry = match catalog.resolve_selected_entry_with_hint(
            selected_model,
            avatar_dir,
            MULTI_MODEL_HINT,
        ) {
            Ok(e) => e,
            Err(msg) => {
                let mut render = self.lock_render();
                render.clear_loaded_model();
                render.vrma_library = vrma_library;
                render.has_required_idle_vrma = has_required_idle;
                render.action_clips = action_clips;
                render.last_error = Some(msg);
                return render.status_snapshot();
            }
        };

        if !has_required_idle {
            let msg = format_missing_vrma_idle_error_vietnamese(&anim_dir);
            let mut render = self.lock_render();
            render.clear_loaded_model();
            render.vrma_library = vrma_library;
            render.has_required_idle_vrma = false;
            render.action_clips = action_clips;
            render.last_error = Some(msg);
            return render.status_snapshot();
        }

        let model = match load_avatar_entry(entry) {
            Ok(m) => m,
            Err(err) => {
                let msg = format_avatar_load_error_vietnamese(&entry.label, &err);
                let mut render = self.lock_render();
                render.clear_loaded_model();
                render.vrma_library = vrma_library;
                render.has_required_idle_vrma = has_required_idle;
                render.action_clips = action_clips;
                render.last_error = Some(msg);
                return render.status_snapshot();
            }
        };

        let mut rig = AvatarRig::new(&model);
        rig.set_vrma_library(Arc::clone(&vrma_library));
        let _ = rig.evaluate(&model, &AvatarPose::default(), DEFAULT_DT_SEC, DEFAULT_ASPECT);

        let label = entry.label.clone();
        let kind = kind_as_str(entry.kind).to_string();

        let mut render = self.lock_render();
        render.model = Some(model);
        render.rig = Some(rig);
        render.vrma_library = vrma_library;
        render.has_required_idle_vrma = true;
        render.action_clips = action_clips;
        render.active_model_label = Some(label);
        render.active_model_kind = Some(kind);
        render.last_error = None;
        render.last_tick = None;
        render.status_snapshot()
    }

    pub fn status(&self) -> AvatarStatusSnapshot {
        self.lock_render().status_snapshot()
    }

    pub fn is_ready(&self) -> bool {
        let render = self.lock_render();
        render.model.is_some() && render.rig.is_some()
    }

    pub fn clear(&self) {
        {
            let mut render = self.lock_render();
            render.clear_loaded_model();
            render.last_error = None;
            render.animator.set_lip_sync(LipSyncSample::silent());
        }
        let mut signals = self.lock_signals();
        signals.lip_sync.reset();
        signals.pending_lip_sync = Some(LipSyncSample::silent());
    }

    pub fn step_and_render<F>(&self, aspect: f32, render_fn: F) -> AvatarStepOutcome
    where
        F: FnOnce(&AvatarModel, &FrameSnapshot),
    {
        // Strict lock discipline: acquire & drop `signals` before acquiring `render`.
        let (pending_lip_sync, session_active, speaking, listening, thinking) = {
            let mut signals = self.lock_signals();
            (
                signals.pending_lip_sync.take(),
                signals.session_active,
                signals.speaking,
                signals.listening,
                signals.thinking,
            )
        };

        let mut render = self.lock_render();
        if let Some(sample) = pending_lip_sync {
            render.animator.set_lip_sync(sample);
        }
        render.animator.set_speaking(speaking);
        render.animator.set_listening(listening);
        render.animator.set_thinking(thinking);

        if render.model.is_none() || render.rig.is_none() {
            return AvatarStepOutcome {
                rendered: false,
                next_frame_interval_ms: 0,
            };
        }

        let safe_aspect = if aspect.is_finite() && aspect > 0.01 {
            aspect
        } else {
            DEFAULT_ASPECT
        };

        let mut pending_cmds = Vec::new();
        loop {
            match render.avatar_state_rx.try_recv() {
                Ok(cmd) => pending_cmds.push(cmd),
                Err(TryRecvError::Lagged(_)) => continue,
                Err(TryRecvError::Empty) | Err(TryRecvError::Closed) => break,
            }
        }

        let now = Instant::now();
        let dt = match render.last_tick {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32(),
            None => DEFAULT_DT_SEC,
        }
        .clamp(MIN_DT_SEC, MAX_DT_SEC);
        render.last_tick = Some(now);

        let RenderState {
            model,
            rig,
            animator,
            ..
        } = &mut *render;

        let (Some(model_arc), Some(rig)) = (model.as_ref(), rig.as_mut()) else {
            return AvatarStepOutcome {
                rendered: false,
                next_frame_interval_ms: 0,
            };
        };

        for cmd in pending_cmds {
            if let Some(clip) = cmd.animation_clip.as_deref() {
                rig.play_vrma_clip(clip, false);
            }
            animator.apply_command(cmd);
        }

        let pose = animator.step(dt);
        let _ = rig.evaluate(model_arc, &pose, dt, safe_aspect);

        render_fn(model_arc, rig.latest_snapshot());

        let active = session_active
            || pose.emotion != AvatarEmotion::Neutral
            || pose.gesture != AvatarGesture::None
            || pose.prev_gesture != AvatarGesture::None
            || rig.is_busy_animating();

        AvatarStepOutcome {
            rendered: true,
            next_frame_interval_ms: if active {
                ACTIVE_FRAME_INTERVAL_MS
            } else {
                IDLE_FRAME_INTERVAL_MS
            },
        }
    }

    fn lock_signals(&self) -> std::sync::MutexGuard<'_, SessionSignals> {
        self.signals
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_render(&self) -> std::sync::MutexGuard<'_, RenderState> {
        self.render
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl AndroidSessionHooks for MobileAvatarEngine {
    fn register_extra_tools(&self, registry: &mut ToolRegistry) -> Result<()> {
        let (ready, action_clips) = {
            let render = self.lock_render();
            (
                render.model.is_some() && render.rig.is_some(),
                render.action_clips.clone(),
            )
        };
        if ready {
            registry.register(SetAvatarStateTool::with_clips(
                self.avatar_state_tx.clone(),
                action_clips,
            ))?;
        }
        Ok(())
    }

    fn customize_session_options(&self, options: &mut LiveVoiceSessionOptions) {
        options.emit_playback_reference = true;
    }

    fn on_session_event(&self, event: &LiveVoiceSessionEvent) {
        match event {
            LiveVoiceSessionEvent::PlaybackReferenceChunk {
                sample_rate,
                samples,
            } => {
                let mut signals = self.lock_signals();
                if let Some(sample) = signals.lip_sync.process_chunk(*sample_rate, samples) {
                    signals.pending_lip_sync = Some(sample);
                }
            }
            LiveVoiceSessionEvent::PlaybackChanged(false) | LiveVoiceSessionEvent::Interrupted => {
                let mut signals = self.lock_signals();
                signals.lip_sync.reset();
                signals.pending_lip_sync = Some(LipSyncSample::silent());
            }
            LiveVoiceSessionEvent::Ready { .. } => {
                let mut signals = self.lock_signals();
                signals.session_active = true;
            }
            _ => {}
        }
    }

    fn on_ui_status_changed(&self, ui: &CoreUiStatus) {
        let mut signals = self.lock_signals();
        signals.session_active = ui.phase == "running";
        signals.speaking = ui.kind == "speaking";
        signals.listening = ui.kind == "listening";
        signals.thinking = ui.kind == "thinking" || ui.kind == "tool_running";
    }

    fn on_session_stopped(&self) {
        let mut signals = self.lock_signals();
        signals.session_active = false;
        signals.speaking = false;
        signals.listening = false;
        signals.thinking = false;
        signals.lip_sync.reset();
        signals.pending_lip_sync = Some(LipSyncSample::silent());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "gewibu_mobile_avatar_test_{prefix}_{}_{}",
                std::process::id(),
                unique
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn pack_glb(json_str: &str, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = json_str.as_bytes().to_vec();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut padded_bin = bin.to_vec();
        while !padded_bin.len().is_multiple_of(4) {
            padded_bin.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + padded_bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(padded_bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&padded_bin);
        glb
    }

    fn build_minimal_vrm_bytes() -> Vec<u8> {
        let bin: Vec<u8> = [0.0f32, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0, 0.1, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let doc = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "extensionsUsed": ["VRMC_vrm"],
                "extensions": {{
                    "VRMC_vrm": {{
                        "specVersion": "1.0",
                        "meta": {{ "name": "TestVrm" }},
                        "humanoid": {{ "humanBones": {{ "head": {{ "node": 0 }} }} }}
                    }}
                }},
                "scenes": [{{ "nodes": [0] }}],
                "nodes": [{{ "translation": [0.0, 1.5, 0.0], "mesh": 0 }}],
                "buffers": [{{ "byteLength": {len} }}],
                "bufferViews": [{{ "buffer": 0, "byteOffset": 0, "byteLength": {len} }}],
                "accessors": [{{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0.0, 0.0, 0.0],
                    "max": [0.1, 0.1, 0.0]
                }}],
                "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }} }}] }}]
            }}"#,
            len = bin.len()
        );
        pack_glb(&doc, &bin)
    }

    fn build_minimal_vrma_bytes(name: &str) -> Vec<u8> {
        let mut bin = Vec::new();
        for v in [0.0f32, 1.0f32] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let t_len = bin.len();
        for _ in 0..2 {
            for v in [0.0f32, 0.0, 0.0, 1.0] {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let r_len = bin.len() - t_len;
        let doc = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "extensionsUsed": ["VRMC_vrm_animation"],
                "extensions": {{
                    "VRMC_vrm_animation": {{
                        "specVersion": "1.0",
                        "humanoid": {{ "humanBones": {{ "head": {{ "node": 0 }} }} }}
                    }}
                }},
                "nodes": [{{ "rotation": [0.0, 0.0, 0.0, 1.0] }}],
                "buffers": [{{ "byteLength": {total} }}],
                "bufferViews": [
                    {{ "buffer": 0, "byteOffset": 0, "byteLength": {t_len} }},
                    {{ "buffer": 0, "byteOffset": {t_len}, "byteLength": {r_len} }}
                ],
                "accessors": [
                    {{ "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" }},
                    {{ "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }}
                ],
                "animations": [{{
                    "name": "{name}",
                    "samplers": [{{ "input": 0, "output": 1, "interpolation": "LINEAR" }}],
                    "channels": [{{ "sampler": 0, "target": {{ "node": 0, "path": "rotation" }} }}]
                }}]
            }}"#,
            total = bin.len(),
            t_len = t_len,
            r_len = r_len,
            name = name
        );
        pack_glb(&doc, &bin)
    }

    fn setup_avatar_dir(with_idle: bool, extra_clips: &[&str]) -> TempDirGuard {
        let tmp = TempDirGuard::new("engine");
        fs::write(tmp.path.join("Miku.vrm"), build_minimal_vrm_bytes()).unwrap();
        let anim_dir = tmp.path.join("animations");
        fs::create_dir_all(&anim_dir).unwrap();
        if with_idle {
            fs::write(anim_dir.join("idle.vrma"), build_minimal_vrma_bytes("idle")).unwrap();
        }
        for clip in extra_clips {
            fs::write(
                anim_dir.join(format!("{clip}.vrma")),
                build_minimal_vrma_bytes(clip),
            )
            .unwrap();
        }
        tmp
    }

    #[test]
    fn list_configure_missing_idle_and_clear() {
        let empty_dir = TempDirGuard::new("empty");
        let engine = MobileAvatarEngine::new();
        let empty_status = engine.configure(&empty_dir.path, None);
        assert!(!empty_status.ready);
        let empty_err = empty_status.error.as_deref().unwrap();
        assert!(empty_err.contains(".vrm") || empty_err.contains("PMX"));
        assert!(!empty_err.contains("idle.vrma"));

        let without_idle = setup_avatar_dir(false, &["wave"]);
        let summary = MobileAvatarEngine::list_models(&without_idle.path);
        assert!(summary.error.is_none());
        assert!(!summary.has_required_idle_vrma);
        assert_eq!(summary.action_clips, vec!["wave"]);
        assert_eq!(summary.models.len(), 1);
        assert_eq!(summary.models[0].label, "Miku");
        assert_eq!(summary.models[0].kind, "vrm");

        let failed = engine.configure(&without_idle.path, Some("Miku"));
        assert!(!failed.ready);
        assert!(!failed.has_required_idle_vrma);
        assert!(failed.error.as_deref().unwrap().contains("idle.vrma"));
        assert!(!engine.is_ready());

        let with_idle = setup_avatar_dir(true, &["wave", "bow"]);
        let ok = engine.configure(&with_idle.path, None);
        assert!(ok.ready);
        assert!(ok.has_required_idle_vrma);
        assert_eq!(ok.active_model_label.as_deref(), Some("Miku"));
        assert_eq!(ok.active_model_kind.as_deref(), Some("vrm"));
        assert!(ok.error.is_none());
        assert!(engine.is_ready());

        engine.clear();
        let cleared = engine.status();
        assert!(!cleared.ready);
        assert!(cleared.active_model_label.is_none());
        assert!(cleared.active_model_kind.is_none());
        assert!(cleared.error.is_none());
    }

    #[test]
    fn register_extra_tools_gates_on_ready_and_includes_action_clips() {
        use live_session::LiveToolRegistryExt;
        let engine = MobileAvatarEngine::new();
        let mut reg_empty = ToolRegistry::new();
        engine.register_extra_tools(&mut reg_empty).unwrap();
        assert!(reg_empty.names().is_empty());

        let dir = setup_avatar_dir(true, &["wave", "dance"]);
        let status = engine.configure(&dir.path, Some("Miku"));
        assert!(status.ready);

        let mut reg_ready = ToolRegistry::new();
        engine.register_extra_tools(&mut reg_ready).unwrap();
        assert!(reg_ready.names().contains(&"set_avatar_state"));
        let decl = reg_ready
            .declarations_for(None)
            .into_iter()
            .find(|d| d.declaration.name == "set_avatar_state")
            .unwrap();
        let clips: Vec<&str> = decl.declaration.parameters["properties"]["animation_clip"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(clips, vec!["dance", "wave"]);
    }

    #[test]
    fn customize_session_options_enables_playback_reference() {
        let engine = MobileAvatarEngine::new();
        let core_cfg = session_runtime::CoreSessionConfig {
            gemini_api_key: "test".to_string(),
            voice: Some(variant_gewibu_voice_control::DEFAULT_VOICE.to_string()),
            ..session_runtime::CoreSessionConfig::default()
        };
        let mut opts = LiveVoiceSessionOptions::new(
            core_cfg.to_gemini_config().unwrap(),
            core_cfg.to_audio_engine_config().unwrap(),
            false,
            false,
            live_session::StartSessionOptions::new(live_session::PlatformPromptProfile::android(
                variant_gewibu_voice_control::PROMPT_PERSONA,
            )),
            Arc::new(ToolRegistry::new()),
        );
        assert!(!opts.emit_playback_reference);
        engine.customize_session_options(&mut opts);
        assert!(opts.emit_playback_reference);
    }

    #[test]
    fn lip_sync_processes_playback_chunks_and_resets_on_interrupt_and_stop() {
        let engine = MobileAvatarEngine::new();
        let samples: Vec<f32> = (0..320)
            .map(|i| 0.2 * (2.0 * PI * 600.0 * i as f32 / 16_000.0).sin())
            .collect();

        engine.on_session_event(&LiveVoiceSessionEvent::PlaybackReferenceChunk {
            sample_rate: 16_000,
            samples,
        });
        {
            let signals = engine.lock_signals();
            assert!(!signals.lip_sync.last_was_silent);
            assert!(signals.pending_lip_sync.is_some());
        }

        engine.on_session_event(&LiveVoiceSessionEvent::PlaybackChanged(false));
        {
            let signals = engine.lock_signals();
            assert!(signals.lip_sync.last_was_silent);
            assert!(signals.pending_lip_sync.is_some_and(|s| s.is_silent()));
        }

        let samples2: Vec<f32> = (0..320)
            .map(|i| 0.2 * (2.0 * PI * 900.0 * i as f32 / 24_000.0).sin())
            .collect();
        engine.on_session_event(&LiveVoiceSessionEvent::PlaybackReferenceChunk {
            sample_rate: 24_000,
            samples: samples2,
        });
        {
            let signals = engine.lock_signals();
            assert!(!signals.lip_sync.last_was_silent);
            assert_eq!(signals.lip_sync.sample_rate, 24_000);
        }

        engine.on_session_event(&LiveVoiceSessionEvent::Interrupted);
        {
            let signals = engine.lock_signals();
            assert!(signals.lip_sync.last_was_silent);
            assert!(signals.pending_lip_sync.is_some_and(|s| s.is_silent()));
        }

        engine.on_session_stopped();
        let signals = engine.lock_signals();
        assert!(!signals.session_active);
        assert!(!signals.speaking);
        assert!(!signals.listening);
        assert!(!signals.thinking);
        assert!(signals.lip_sync.last_was_silent);
        assert!(signals.pending_lip_sync.is_some_and(|s| s.is_silent()));
    }

    #[test]
    fn step_and_render_drains_commands_clamps_dt_preserves_cpu_assets_and_adapts_interval() {
        let engine = MobileAvatarEngine::new();
        let idle_empty = engine.step_and_render(1.0, |_, _| {});
        assert!(!idle_empty.rendered);
        assert_eq!(idle_empty.next_frame_interval_ms, 0);

        let dir = setup_avatar_dir(true, &["wave"]);
        assert!(engine.configure(&dir.path, Some("Miku")).ready);

        // Idle frame returns 33ms.
        let outcome_idle = engine.step_and_render(0.8, |model, snapshot| {
            assert_eq!(snapshot.model_id, model.id);
        });
        assert!(outcome_idle.rendered);
        assert_eq!(outcome_idle.next_frame_interval_ms, IDLE_FRAME_INTERVAL_MS);

        // CPU upload assets remain intact across renders so surface re-attach can re-upload.
        let (tex_count, prim_count) = {
            let render = engine.lock_render();
            let model = render.model.as_ref().unwrap();
            assert!(!model.primitives.is_empty());
            (model.textures.len(), model.primitives.len())
        };

        // Simulate a long pause (e.g., overlay collapsed) to verify dt clamping.
        {
            let mut render = engine.lock_render();
            render.last_tick = Some(Instant::now() - Duration::from_secs(10));
        }

        // Queue emotion + clip command -> drains and switches interval to 16ms.
        engine
            .avatar_state_tx
            .send(AvatarStateCommand {
                emotion: AvatarEmotion::Happy,
                intensity: 0.9,
                gesture: AvatarGesture::Nod,
                duration_sec: 4.0,
                animation_clip: Some("wave".to_string()),
            })
            .unwrap();

        let outcome_active = engine.step_and_render(0.8, |model, _| {
            assert_eq!(model.textures.len(), tex_count);
            assert_eq!(model.primitives.len(), prim_count);
        });
        assert!(outcome_active.rendered);
        assert_eq!(
            outcome_active.next_frame_interval_ms,
            ACTIVE_FRAME_INTERVAL_MS
        );
    }

    fn make_ui_status(phase: &str, kind: &str) -> CoreUiStatus {
        CoreUiStatus {
            phase: phase.to_string(),
            kind: kind.to_string(),
            tone: String::new(),
            status_text: String::new(),
            activity_state: kind.to_string(),
            active_tool: None,
            playing: kind == "speaking",
            mic_muted: false,
            screen_active: phase == "running",
        }
    }

    #[test]
    fn signals_do_not_block_during_render_fn_and_propagate_next_frame() {
        let dir = setup_avatar_dir(true, &[]);
        let engine = Arc::new(MobileAvatarEngine::new());
        assert!(engine.configure(&dir.path, Some("Miku")).ready);

        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (signals_done_tx, signals_done_rx) = std::sync::mpsc::channel();

        let engine_for_render = Arc::clone(&engine);
        let render_handle = std::thread::spawn(move || {
            engine_for_render.step_and_render(0.8, |_, _| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            })
        });

        // Wait until render thread is inside render_fn holding the render mutex.
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        // Update session signals concurrently while render_fn is blocked.
        let engine_for_signals = Arc::clone(&engine);
        let signal_handle = std::thread::spawn(move || {
            let samples: Vec<f32> = (0..320)
                .map(|i| 0.25 * (2.0 * PI * 500.0 * i as f32 / 16_000.0).sin())
                .collect();
            engine_for_signals.on_session_event(&LiveVoiceSessionEvent::PlaybackReferenceChunk {
                sample_rate: 16_000,
                samples,
            });
            engine_for_signals.on_ui_status_changed(&make_ui_status("running", "speaking"));
            signals_done_tx.send(()).unwrap();
        });

        // Must complete promptly while render_fn is still blocked!
        signals_done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("on_session_event / on_ui_status_changed blocked on render lock");
        signal_handle.join().unwrap();

        // Now allow the first render frame to finish.
        release_tx.send(()).unwrap();
        let first_outcome = render_handle.join().unwrap();
        assert!(first_outcome.rendered);
        assert_eq!(first_outcome.next_frame_interval_ms, IDLE_FRAME_INTERVAL_MS);

        // Next frame must pick up the queued signals and switch to active frame rate.
        let next_outcome = engine.step_and_render(0.8, |_, _| {});
        assert!(next_outcome.rendered);
        assert_eq!(
            next_outcome.next_frame_interval_ms,
            ACTIVE_FRAME_INTERVAL_MS
        );
        assert!(engine.lock_signals().pending_lip_sync.is_none());
    }

    #[test]
    fn gaze_keeps_natural_saccades_before_during_and_after_session() {
        let engine = MobileAvatarEngine::new();
        let sample_has_nonzero_saccade = |eng: &MobileAvatarEngine| {
            let mut render = eng.lock_render();
            let mut saw_nonzero = false;
            for _ in 0..100 {
                let pose = render.animator.step(0.05);
                if pose.eye_x.abs() > 1e-4 || pose.eye_y.abs() > 1e-4 {
                    saw_nonzero = true;
                }
            }
            saw_nonzero
        };

        assert!(
            sample_has_nonzero_saccade(&engine),
            "expected natural eye saccades before session"
        );

        engine.on_ui_status_changed(&make_ui_status("running", "listening"));
        assert!(
            sample_has_nonzero_saccade(&engine),
            "expected natural eye saccades during session"
        );

        engine.on_ui_status_changed(&make_ui_status("idle", "idle"));
        engine.on_session_stopped();
        assert!(
            sample_has_nonzero_saccade(&engine),
            "expected natural eye saccades after session stops"
        );
    }
}
