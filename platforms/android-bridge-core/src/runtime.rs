use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_tools::{
    CommonToolsConfig, DragScreenTool, GroundingPlatformHint, LlmScreenGrounder, ScreenGrounder,
    ScrollScreenTool, register_common_tools,
};
use anyhow::{Context, Result, bail};
use bytes::Bytes;
use live_session::{
    PlatformPromptProfile, StartSessionOptions, ToolRegistry, validate_video_frame_bytes,
};
use llm_client::{LlmClient, LlmClientConfig};
use session_runtime::{
    CoreSessionConfig, LiveVoiceSession, LiveVoiceSessionEvent, LiveVoiceSessionOptions,
};
use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

use crate::android_click_screen::AndroidClickScreenTool;
use crate::device_control::DeviceControlTool;
use crate::host::{AndroidHostBridge, CoreBridgeEvent, CoreUiStatus};
use crate::ports::{AndroidPorts, build_platform_ports};
use crate::ui_tree_first::{PostActionUiTreeTool, UiTreeFirstGrounder, UiTreeFreshness};

const STOP_TIMEOUT: Duration = Duration::from_millis(1500);

pub trait AndroidSessionHooks: Send + Sync {
    fn register_extra_tools(&self, _registry: &mut ToolRegistry) -> Result<()> {
        Ok(())
    }

    fn customize_session_options(&self, _options: &mut LiveVoiceSessionOptions) {}

    fn on_session_event(&self, _event: &LiveVoiceSessionEvent) {}

    fn on_ui_status_changed(&self, _ui: &CoreUiStatus) {}

    fn on_session_stopped(&self) {}
}

struct ActiveSession {
    session_gen: u64,
    session: Option<LiveVoiceSession>,
    forward_task: JoinHandle<()>,
    stopped_fired: Arc<AtomicBool>,
}

fn fire_session_stopped(
    hooks: Option<&Arc<dyn AndroidSessionHooks>>,
    stopped_fired: &AtomicBool,
) {
    if !stopped_fired.swap(true, Ordering::SeqCst)
        && let Some(hooks) = hooks
    {
        hooks.on_session_stopped();
    }
}

pub struct AndroidRuntimeCore {
    rt: Runtime,
    host: Arc<dyn AndroidHostBridge>,
    prompt_profile: PlatformPromptProfile,
    hooks: Option<Arc<dyn AndroidSessionHooks>>,
    active: Arc<Mutex<Option<ActiveSession>>>,
    next_gen: AtomicU64,
}

fn build_android_tool_registry(
    tools_cfg: &CommonToolsConfig,
    device_control_enabled: bool,
    grounding_cfg: Option<&LlmClientConfig>,
    android_ports: &AndroidPorts,
) -> Result<ToolRegistry> {
    let mut registry = ToolRegistry::new();
    let input_lock = Arc::new(tokio::sync::Mutex::new(()));
    let ui_freshness = Arc::new(UiTreeFreshness::default());

    // Register device_control FIRST so UI-tree tools always appear ahead of visual fallback tools.
    if device_control_enabled {
        let mut tool = DeviceControlTool::with_exec_lock(
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
        )
        .with_ui_freshness(Arc::clone(&ui_freshness));
        if let Some(snapshot) = android_ports.common.snapshot.clone() {
            tool = tool.with_snapshot(snapshot);
        }
        registry.register(tool)?;
    }

    // Register non-pointer common tools; Android registers custom UI-tree-first pointer tools below.
    let mut non_pointer_cfg = tools_cfg.clone();
    non_pointer_cfg.enabled_tools.click_screen = false;
    non_pointer_cfg.enabled_tools.scroll_screen = false;
    non_pointer_cfg.enabled_tools.drag_screen = false;
    register_common_tools(
        &mut registry,
        &input_lock,
        &non_pointer_cfg,
        &android_ports.common,
    )?;

    if tools_cfg.enabled_tools.scroll_screen {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("scroll_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("scroll_screen tool requires a PointerPort");
        };
        let scroll =
            ScrollScreenTool::with_exec_lock(None, snapshot, pointer, Arc::clone(&input_lock));
        registry.register(PostActionUiTreeTool::new(
            scroll,
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
            Arc::clone(&ui_freshness),
        ))?;
    }

    let vlm_grounder: Option<Arc<dyn ScreenGrounder>> =
        if tools_cfg.enabled_tools.click_screen || tools_cfg.enabled_tools.drag_screen {
            match grounding_cfg {
                Some(cfg) => {
                    let client = LlmClient::new(cfg)
                        .context("failed to initialize mobile LLM grounder")?;
                    let grounder = LlmScreenGrounder::new(client, GroundingPlatformHint::Mobile);
                    Some(Arc::new(grounder) as Arc<dyn ScreenGrounder>)
                }
                None => {
                    tracing::info!(
                        "Skipping visual pointer tools (click_screen/drag_screen) because mobile grounding is not configured"
                    );
                    None
                }
            }
        } else {
            None
        };

    if tools_cfg.enabled_tools.click_screen
        && let Some(grounder) = vlm_grounder.clone()
    {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("click_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("click_screen tool requires a PointerPort");
        };
        registry.register(AndroidClickScreenTool::with_exec_lock(
            Arc::clone(&android_ports.device_control),
            grounder,
            snapshot,
            pointer,
            Arc::clone(&input_lock),
            Arc::clone(&ui_freshness),
            device_control_enabled,
        ))?;
    }

    if tools_cfg.enabled_tools.drag_screen
        && let Some(grounder) = vlm_grounder
    {
        let Some(snapshot) = android_ports.common.snapshot.clone() else {
            bail!("drag_screen tool requires a ScreenSnapshotPort");
        };
        let Some(pointer) = android_ports.common.pointer.clone() else {
            bail!("drag_screen tool requires a PointerPort");
        };
        let hybrid_grounder = Arc::new(UiTreeFirstGrounder::new(
            Arc::clone(&android_ports.device_control),
            grounder,
            Arc::clone(&ui_freshness),
        ));
        let drag = DragScreenTool::with_exec_lock(
            hybrid_grounder,
            snapshot,
            pointer,
            Arc::clone(&input_lock),
        );
        registry.register(PostActionUiTreeTool::new(
            drag,
            Arc::clone(&android_ports.device_control),
            Arc::clone(&input_lock),
            Arc::clone(&ui_freshness),
        ))?;
    }

    tracing::info!(tools = ?registry.names(), "Registered Android agent tools");
    Ok(registry)
}

impl AndroidRuntimeCore {
    pub fn new(
        host: Arc<dyn AndroidHostBridge>,
        prompt_profile: PlatformPromptProfile,
    ) -> Result<Self> {
        Self::new_inner(host, prompt_profile, None)
    }

    pub fn with_hooks(
        host: Arc<dyn AndroidHostBridge>,
        prompt_profile: PlatformPromptProfile,
        hooks: Arc<dyn AndroidSessionHooks>,
    ) -> Result<Self> {
        Self::new_inner(host, prompt_profile, Some(hooks))
    }

    fn new_inner(
        host: Arc<dyn AndroidHostBridge>,
        prompt_profile: PlatformPromptProfile,
        hooks: Option<Arc<dyn AndroidSessionHooks>>,
    ) -> Result<Self> {
        http_client::ensure_rustls_crypto_provider();
        let rt = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("android-bridge")
            .enable_all()
            .build()
            .context("failed to build Tokio runtime for AndroidRuntimeCore")?;

        Ok(Self {
            rt,
            host,
            prompt_profile,
            hooks,
            active: Arc::new(Mutex::new(None)),
            next_gen: AtomicU64::new(1),
        })
    }

    pub fn start_session(
        &self,
        core_cfg: CoreSessionConfig,
        device_control_enabled: bool,
        grounding: Option<LlmClientConfig>,
    ) -> Result<()> {
        let gemini_cfg = core_cfg.to_gemini_config()?;
        let tools_cfg = core_cfg.to_common_tools_config()?;
        let audio_cfg = core_cfg.to_audio_engine_config()?;
        let guard_config = core_cfg.to_session_guard_config()?;

        let mut active_guard = self
            .active
            .lock()
            .map_err(|_| anyhow::anyhow!("AndroidRuntime state lock poisoned"))?;
        if active_guard.is_some() {
            bail!("Session is already running");
        }

        let android_ports = build_platform_ports(Arc::clone(&self.host));
        let mut registry = build_android_tool_registry(
            &tools_cfg,
            device_control_enabled,
            grounding.as_ref(),
            &android_ports,
        )?;
        if let Some(hooks) = self.hooks.as_ref() {
            hooks.register_extra_tools(&mut registry)?;
        }
        let tools = Arc::new(registry);

        let _rt_guard = self.rt.enter();
        let mut session_options = StartSessionOptions::new(self.prompt_profile.clone());
        session_options.initial_screen_active = core_cfg.initial_screen_active;
        session_options.greet_on_connect = core_cfg.greet_on_connect;
        session_options.guard_config = guard_config;
        session_options.tool_policy = None;
        let mut live_opts = LiveVoiceSessionOptions::new(
            gemini_cfg,
            audio_cfg,
            core_cfg.enable_audio,
            false,
            session_options,
            tools,
        );
        if let Some(hooks) = self.hooks.as_ref() {
            hooks.customize_session_options(&mut live_opts);
        }
        let (session, mut event_rx) = LiveVoiceSession::start(live_opts)?;

        let session_gen = self.next_gen.fetch_add(1, Ordering::Relaxed);
        let fwd_host = Arc::clone(&self.host);
        let fwd_active = Arc::clone(&self.active);
        let fwd_hooks = self.hooks.as_ref().map(Arc::clone);
        let stopped_fired = Arc::new(AtomicBool::new(false));
        let fwd_stopped_fired = Arc::clone(&stopped_fired);

        let forward_task = self.rt.spawn(async move {
            let mut emitted_stopped = false;
            while let Some(event) = event_rx.recv().await {
                if let Some(hooks) = fwd_hooks.as_ref() {
                    hooks.on_session_event(&event);
                }
                match event {
                    LiveVoiceSessionEvent::Ready {
                        model,
                        voice,
                        web_search_enabled,
                    } => fwd_host.on_event(CoreBridgeEvent::Ready {
                        model,
                        voice,
                        web_search_enabled,
                    }),
                    LiveVoiceSessionEvent::UiStateChanged(snap) => {
                        let ui = CoreUiStatus::from(snap);
                        if let Some(hooks) = fwd_hooks.as_ref() {
                            hooks.on_ui_status_changed(&ui);
                        }
                        fwd_host.on_event(CoreBridgeEvent::UiStateChanged { ui });
                    }
                    LiveVoiceSessionEvent::ToolError { tool, message } => {
                        fwd_host.on_event(CoreBridgeEvent::ToolError { tool, message });
                    }
                    LiveVoiceSessionEvent::GoAway { time_left } => {
                        fwd_host.on_event(CoreBridgeEvent::GoAway { time_left });
                    }
                    LiveVoiceSessionEvent::AudioError(message)
                    | LiveVoiceSessionEvent::Error(message) => {
                        fwd_host.on_event(CoreBridgeEvent::Error { message });
                    }
                    LiveVoiceSessionEvent::Stopped => {
                        emitted_stopped = true;
                        fwd_host.on_event(CoreBridgeEvent::Stopped);
                        break;
                    }
                    _ => {}
                }
            }

            if !emitted_stopped {
                fwd_host.on_event(CoreBridgeEvent::Stopped);
            }
            fire_session_stopped(fwd_hooks.as_ref(), &fwd_stopped_fired);

            if let Ok(mut guard) = fwd_active.lock()
                && guard.as_ref().is_some_and(|s| s.session_gen == session_gen)
            {
                let _ = guard.take();
            }
        });

        *active_guard = Some(ActiveSession {
            session_gen,
            session: Some(session),
            forward_task,
            stopped_fired,
        });

        Ok(())
    }

    pub fn stop_session(&self) {
        let taken = self.active.lock().ok().and_then(|mut guard| guard.take());
        let Some(mut active) = taken else {
            return;
        };

        let session = active.session.take();
        if let Some(s) = &session {
            s.request_stop();
        }

        if tokio::runtime::Handle::try_current().is_err() {
            let stopped_fired = Arc::clone(&active.stopped_fired);
            let hooks = self.hooks.as_ref().map(Arc::clone);
            self.rt.block_on(async move {
                if let Some(s) = session {
                    s.stop(STOP_TIMEOUT).await;
                }
                let _ = tokio::time::timeout(STOP_TIMEOUT, &mut active.forward_task).await;
                active.forward_task.abort();
                fire_session_stopped(hooks.as_ref(), &stopped_fired);
            });
        } else {
            active.forward_task.abort();
            if let Some(s) = session {
                drop(self.rt.spawn(async move { s.stop(STOP_TIMEOUT).await }));
            }
            self.host.on_event(CoreBridgeEvent::Stopped);
            fire_session_stopped(self.hooks.as_ref(), &active.stopped_fired);
        }
    }

    pub fn is_running(&self) -> bool {
        self.active.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn set_mic_muted(&self, muted: bool) -> Result<()> {
        let ui = {
            let guard = self
                .active
                .lock()
                .map_err(|_| anyhow::anyhow!("AndroidRuntime state lock poisoned"))?;
            let Some(active) = guard.as_ref() else {
                bail!("No active session");
            };
            let Some(session) = active.session.as_ref() else {
                bail!("Session is stopping");
            };
            CoreUiStatus::from(session.set_mic_muted(muted)?)
        };
        if let Some(hooks) = self.hooks.as_ref() {
            hooks.on_ui_status_changed(&ui);
        }
        self.host.on_event(CoreBridgeEvent::UiStateChanged { ui });
        Ok(())
    }

    pub fn set_screen_active(&self, active: bool) -> Result<()> {
        let handle = self.active_handle()?;
        self.block_on_safe(handle.send_screen_state(active))??;
        let ui = {
            let guard = self
                .active
                .lock()
                .map_err(|_| anyhow::anyhow!("AndroidRuntime state lock poisoned"))?;
            let Some(active_session) = guard.as_ref() else {
                bail!("No active session");
            };
            let Some(session) = active_session.session.as_ref() else {
                bail!("Session is stopping");
            };
            CoreUiStatus::from(session.set_screen_active_state(active))
        };
        if let Some(hooks) = self.hooks.as_ref() {
            hooks.on_ui_status_changed(&ui);
        }
        self.host.on_event(CoreBridgeEvent::UiStateChanged { ui });
        Ok(())
    }

    pub fn send_video_frame(&self, mime_type: String, data: Vec<u8>) -> Result<bool> {
        let bytes = Bytes::from(data);
        let normalized = validate_video_frame_bytes(&mime_type, &bytes)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let handle = self.active_handle()?;
        Ok(handle.try_send_video_frame(normalized, bytes))
    }

    pub fn send_text(&self, text: String) -> Result<()> {
        let handle = self.active_handle()?;
        self.block_on_safe(handle.send_text(text))?
    }

    pub fn cancel_active_tools(&self) -> Result<()> {
        let handle = self.active_handle()?;
        self.block_on_safe(handle.cancel_active_tools())?
    }

    fn block_on_safe<F: std::future::Future>(&self, fut: F) -> Result<F::Output> {
        if tokio::runtime::Handle::try_current().is_ok() {
            bail!("cannot call blocking bridge method from inside Tokio runtime");
        }
        Ok(self.rt.block_on(fut))
    }

    fn active_handle(&self) -> Result<live_session::SessionHandle> {
        let guard = self
            .active
            .lock()
            .map_err(|_| anyhow::anyhow!("AndroidRuntime state lock poisoned"))?;
        guard
            .as_ref()
            .and_then(|s| s.session.as_ref())
            .map(|s| s.session_handle())
            .ok_or_else(|| anyhow::anyhow!("No active session"))
    }
}

impl Drop for AndroidRuntimeCore {
    fn drop(&mut self) {
        self.stop_session();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use agent_tools::CommonToolEnableConfig;
    use futures_util::{SinkExt, StreamExt};
    use live_session::{LiveToolRegistryExt, PromptPersona};
    use platform_ports::{
        BrightnessInfo, ClickNodeResult, InstalledAppInfo, LaunchedAppInfo, SystemStatus,
        UiTreeSnapshot, VolumeInfo,
    };
    use serde_json::{Value, json};
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;
    use tokio_tungstenite::tungstenite::Message;

    use super::*;
    use crate::host::CoreSnapshotData;
    use llm_client::{DEFAULT_GROUNDING_TIMEOUT, LlmProvider};

    const TEST_PERSONA: PromptPersona = PromptPersona {
        initial_greeting_trigger: "Test session started.",
        base_system_instruction: "Test assistant base instruction.",
        desktop_screen_active_base_guidance: "Desktop screen active.",
        android_screen_active_base_guidance: "Android screen active.",
        screen_inactive_guidance: "Screen inactive.",
        shared_security_and_policy_guidance: "Untrusted data guidance.",
        desktop_agent_execution_guidance: "Desktop tool execution guidance.",
        android_agent_execution_guidance: "Android tool execution guidance.",
        tool_speech_flow_blocking_guidance: "Blocking speech flow.",
        tool_speech_flow_non_blocking_guidance: "Non-blocking speech flow.",
        tool_reliability_guidance: "Tool reliability guidance.",
    };

    struct RecordingHost {
        events: Mutex<Vec<CoreBridgeEvent>>,
        ready_tx: tokio::sync::watch::Sender<bool>,
        stopped_tx: tokio::sync::watch::Sender<bool>,
    }

    impl RecordingHost {
        fn new() -> Self {
            let (ready_tx, _) = tokio::sync::watch::channel(false);
            let (stopped_tx, _) = tokio::sync::watch::channel(false);
            Self {
                events: Mutex::new(Vec::new()),
                ready_tx,
                stopped_tx,
            }
        }
        fn events(&self) -> Vec<CoreBridgeEvent> {
            self.events.lock().unwrap().clone()
        }
    }

    impl AndroidHostBridge for RecordingHost {
        fn tap(
            &self,
            _x: f64,
            _y: f64,
            _button: String,
            _double_click: bool,
        ) -> Result<()> {
            Ok(())
        }
        fn scroll(
            &self,
            _x: Option<f64>,
            _y: Option<f64>,
            _direction: String,
            _ticks: u32,
        ) -> Result<()> {
            Ok(())
        }
        fn drag(&self, _fx: f64, _fy: f64, _tx: f64, _ty: f64) -> Result<()> {
            Ok(())
        }
        fn capture_snapshot(&self, _max_dim: u32, _q: u8) -> Result<CoreSnapshotData> {
            bail!("unused")
        }
        fn type_text(&self, _text: String) -> Result<()> {
            Ok(())
        }
        fn clipboard_get(&self) -> Result<Option<String>> {
            Ok(None)
        }
        fn clipboard_set(&self, _text: String) -> Result<()> {
            Ok(())
        }
        fn clipboard_clear(&self) -> Result<()> {
            Ok(())
        }
        fn get_brightness(&self) -> Result<BrightnessInfo> {
            Ok(BrightnessInfo {
                percent: 50,
                backend: "android".to_string(),
            })
        }
        fn set_brightness(&self, percent: u8) -> Result<BrightnessInfo> {
            Ok(BrightnessInfo {
                percent,
                backend: "android".to_string(),
            })
        }
        fn get_volume(&self) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent: 40,
                muted: false,
                backend: "android".to_string(),
            })
        }
        fn set_volume(&self, percent: u8) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent,
                muted: false,
                backend: "android".to_string(),
            })
        }
        fn set_mute(&self, muted: Option<bool>) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent: 40,
                muted: muted.unwrap_or(true),
                backend: "android".to_string(),
            })
        }
        fn media_action(&self, _action: String) -> Result<()> {
            Ok(())
        }
        fn get_system_status(&self) -> Result<SystemStatus> {
            Ok(SystemStatus {
                os: "android".to_string(),
                desktop: None,
                brightness: None,
                volume: None,
                battery: None,
                connectivity: None,
            })
        }
        fn device_navigate(&self, _action: String) -> Result<()> {
            Ok(())
        }
        fn device_open_app(&self, query: String) -> Result<LaunchedAppInfo> {
            Ok(LaunchedAppInfo {
                package_name: "com.example".to_string(),
                label: query,
            })
        }
        fn device_list_apps(
            &self,
            _filter: Option<String>,
            _limit: u32,
        ) -> Result<Vec<InstalledAppInfo>> {
            Ok(vec![])
        }
        fn device_open_settings(&self, _target: String) -> Result<()> {
            Ok(())
        }
        fn device_inspect_ui(
            &self,
            _query: Option<String>,
            _max_nodes: u32,
        ) -> Result<UiTreeSnapshot> {
            Ok(UiTreeSnapshot {
                snapshot_id: 1,
                package_name: None,
                window_count: 1,
                total_nodes: 0,
                truncated: false,
                nodes: vec![],
            })
        }
        fn device_click_node(
            &self,
            _sid: Option<u64>,
            node_id: Option<u32>,
            _q: Option<String>,
            _lc: bool,
        ) -> Result<ClickNodeResult> {
            Ok(ClickNodeResult {
                method: "accessibility".to_string(),
                node_id,
                label: None,
                center_x: 0.5,
                center_y: 0.5,
            })
        }
        fn on_event(&self, event: CoreBridgeEvent) {
            match &event {
                CoreBridgeEvent::Ready { .. } => {
                    let _ = self.ready_tx.send(true);
                }
                CoreBridgeEvent::Stopped => {
                    let _ = self.stopped_tx.send(true);
                }
                _ => {}
            }
            self.events.lock().unwrap().push(event);
        }
    }

    #[tokio::test]
    async fn runtime_emits_ready_ui_state_and_android_prompt_without_desktop_contradictions() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let saw_android_prompt = Arc::new(AtomicBool::new(false));
        let saw_prompt_c = Arc::clone(&saw_android_prompt);

        let server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(ws) = accept_async(stream).await else {
                return;
            };
            let (mut write, mut read) = ws.split();
            if let Some(Ok(msg)) = read.next().await
                && let Ok(text) = msg.to_text()
                && let Ok(val) = serde_json::from_str::<Value>(text)
                && let Some(instr) = val
                    .pointer("/setup/systemInstruction/parts/0/text")
                    .and_then(Value::as_str)
            {
                let ok = instr.contains("Android")
                    && instr.contains("inspect_ui")
                    && !instr.contains("Desktop tool execution")
                    && !instr.contains("press_hotkey");
                saw_prompt_c.store(ok, Ordering::SeqCst);
            }
            let _ = write
                .send(Message::text(json!({ "setupComplete": {} }).to_string()))
                .await;
            let _ = read.next().await;
        });

        let host = Arc::new(RecordingHost::new());
        let rt = Arc::new(
            AndroidRuntimeCore::new(
                Arc::clone(&host) as Arc<dyn AndroidHostBridge>,
                PlatformPromptProfile::android(TEST_PERSONA),
            )
            .unwrap(),
        );
        let cfg = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            gemini_ws_url: Some(format!("ws://{addr}")),
            voice: Some("test-voice".to_string()),
            tavily_api_key: Some("tvly-test".to_string()),
            enable_audio: false,
            greet_on_connect: false,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };
        let mut ready_rx = host.ready_tx.subscribe();
        let mut stopped_rx = host.stopped_tx.subscribe();
        rt.start_session(cfg, true, None).unwrap();
        tokio::time::timeout(Duration::from_secs(5), ready_rx.wait_for(|v| *v))
            .await
            .unwrap()
            .unwrap();
        assert!(rt.is_running());
        assert!(saw_android_prompt.load(Ordering::SeqCst));
        assert!(rt.set_mic_muted(true).is_err());

        // Calling blocking bridge methods directly inside a Tokio runtime must return Err instead of panicking.
        let inner_err = rt.set_screen_active(false).unwrap_err();
        assert!(inner_err.to_string().contains("inside Tokio runtime"));
        assert!(
            rt.send_text("hi".to_string())
                .unwrap_err()
                .to_string()
                .contains("inside Tokio runtime")
        );
        assert!(
            rt.cancel_active_tools()
                .unwrap_err()
                .to_string()
                .contains("inside Tokio runtime")
        );

        let rt_for_screen = Arc::clone(&rt);
        std::thread::spawn(move || rt_for_screen.set_screen_active(false))
            .join()
            .unwrap()
            .unwrap();
        let events_after_screen_off = host.events();
        assert!(events_after_screen_off.iter().any(|e| matches!(
            e,
            CoreBridgeEvent::UiStateChanged { ui }
                if !ui.screen_active && ui.status_text == "Đang nghe bạn nói..."
        )));

        rt.stop_session();
        tokio::time::timeout(Duration::from_secs(5), stopped_rx.wait_for(|v| *v))
            .await
            .unwrap()
            .unwrap();
        assert!(!rt.is_running());
        assert!(
            host.events()
                .iter()
                .any(|e| matches!(e, CoreBridgeEvent::Ready { .. }))
        );
        assert!(
            host.events()
                .iter()
                .any(|e| matches!(e, CoreBridgeEvent::UiStateChanged { .. }))
        );
        assert!(
            host.events()
                .iter()
                .any(|e| matches!(e, CoreBridgeEvent::Stopped))
        );
        server.abort();
        let _ = tokio::task::spawn_blocking(move || drop(rt)).await;
    }

    #[test]
    fn android_tool_registry_orders_ui_tree_first_and_gates_vlm_schemas() {
        let host = Arc::new(RecordingHost::new()) as Arc<dyn AndroidHostBridge>;
        let grounding_cfg = LlmClientConfig {
            provider: LlmProvider::OpenAiCompatible,
            base_url: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "test-grounder".to_string(),
            api_key: None,
            timeout: DEFAULT_GROUNDING_TIMEOUT,
        };

        // With mobile grounding configured
        let cfg_vlm = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            voice: Some("test-voice".to_string()),
            tavily_api_key: Some("tvly-test".to_string()),
            vlm: None,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };
        let tools_cfg = cfg_vlm.to_common_tools_config().unwrap();
        let ports_vlm = build_platform_ports(Arc::clone(&host));
        let reg_vlm =
            build_android_tool_registry(&tools_cfg, true, Some(&grounding_cfg), &ports_vlm)
                .unwrap();
        let names = reg_vlm.names();
        assert_eq!(names.first().copied(), Some("device_control"));
        assert!(names.contains(&"click_screen"));
        assert!(names.contains(&"scroll_screen"));
        assert!(names.contains(&"drag_screen"));

        let decls = reg_vlm.declarations_for(None);
        let scroll_decl = decls
            .iter()
            .find(|d| d.declaration.name == "scroll_screen")
            .unwrap();
        let scroll_props = scroll_decl.declaration.parameters["properties"]
            .as_object()
            .unwrap();
        assert!(!scroll_props.contains_key("target"));
        assert!(!scroll_props.contains_key("context"));

        let click_decl = decls
            .iter()
            .find(|d| d.declaration.name == "click_screen")
            .unwrap();
        assert!(
            click_decl
                .declaration
                .description
                .contains("SLOW VISUAL FALLBACK ONLY")
        );
        let click_props = click_decl.declaration.parameters["properties"]
            .as_object()
            .unwrap();
        assert!(click_props.contains_key("force_vlm"));
        assert!(click_props.contains_key("long_press"));
        assert!(click_props.contains_key("double_tap"));
        assert!(!click_props.contains_key("button"));

        // With mobile grounding not configured
        let cfg_no_vlm = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            voice: Some("test-voice".to_string()),
            tavily_api_key: Some("tvly-test".to_string()),
            vlm: None,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };
        let tools_cfg_no_vlm = cfg_no_vlm.to_common_tools_config().unwrap();
        let ports_no_vlm = build_platform_ports(Arc::clone(&host));
        let reg_no_vlm =
            build_android_tool_registry(&tools_cfg_no_vlm, true, None, &ports_no_vlm).unwrap();
        assert_eq!(reg_no_vlm.names().first().copied(), Some("device_control"));
        assert!(!reg_no_vlm.contains("click_screen"));
        assert!(!reg_no_vlm.contains("drag_screen"));
        assert!(reg_no_vlm.contains("scroll_screen"));

        // With grounding configured but pointer tools disabled
        let cfg_disabled_ptr = CoreSessionConfig {
            enabled_tools: CommonToolEnableConfig {
                click_screen: false,
                drag_screen: false,
                ..CommonToolEnableConfig::default()
            },
            ..cfg_vlm
        };
        let tools_cfg_disabled_ptr = cfg_disabled_ptr.to_common_tools_config().unwrap();
        let ports_disabled_ptr = build_platform_ports(host);
        let reg_disabled_ptr = build_android_tool_registry(
            &tools_cfg_disabled_ptr,
            true,
            Some(&grounding_cfg),
            &ports_disabled_ptr,
        )
        .unwrap();
        assert!(!reg_disabled_ptr.contains("click_screen"));
        assert!(!reg_disabled_ptr.contains("drag_screen"));
        assert!(reg_disabled_ptr.contains("scroll_screen"));
    }

    #[test]
    fn android_runtime_requires_tavily_key_and_always_registers_wait() {
        let host = Arc::new(RecordingHost::new());
        let rt = AndroidRuntimeCore::new(
            Arc::clone(&host) as Arc<dyn AndroidHostBridge>,
            PlatformPromptProfile::android(TEST_PERSONA),
        )
        .unwrap();

        let missing_key_cfg = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            voice: Some("test-voice".to_string()),
            tavily_api_key: None,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };
        let err = rt.start_session(missing_key_cfg, false, None).unwrap_err();
        assert!(
            err.to_string()
                .contains("web_search tool is enabled but tavily_api_key is missing")
        );

        let ports = build_platform_ports(Arc::clone(&host) as Arc<dyn AndroidHostBridge>);
        let tools_cfg = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                web_search: true,
                type_text: false,
                clipboard: false,
                click_screen: false,
                scroll_screen: false,
                drag_screen: false,
                system_control: false,
            },
            tavily_api_key: None,
            ..Default::default()
        };
        let err = build_android_tool_registry(&tools_cfg, false, None, &ports).unwrap_err();
        assert!(
            err.to_string()
                .contains("web_search tool is enabled but tavily_api_key is missing")
        );

        let all_disabled_cfg = CommonToolsConfig {
            enabled_tools: CommonToolEnableConfig {
                web_search: false,
                type_text: false,
                clipboard: false,
                click_screen: false,
                scroll_screen: false,
                drag_screen: false,
                system_control: false,
            },
            tavily_api_key: None,
            ..Default::default()
        };
        let reg = build_android_tool_registry(&all_disabled_cfg, false, None, &ports).unwrap();
        assert_eq!(reg.names(), vec![agent_tools::WAIT_TOOL_NAME]);
    }

    #[derive(Default)]
    struct RecordingHooks {
        fail_register: bool,
        register_calls: AtomicU64,
        customize_calls: AtomicU64,
        event_calls: AtomicU64,
        ui_calls: AtomicU64,
        stopped_calls: AtomicU64,
        saw_ready_event: AtomicBool,
        saw_screen_off_ui: AtomicBool,
    }

    impl AndroidSessionHooks for RecordingHooks {
        fn register_extra_tools(&self, _registry: &mut ToolRegistry) -> Result<()> {
            self.register_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_register {
                bail!("extra tool registration failed");
            }
            Ok(())
        }

        fn customize_session_options(&self, _options: &mut LiveVoiceSessionOptions) {
            self.customize_calls.fetch_add(1, Ordering::SeqCst);
        }

        fn on_session_event(&self, event: &LiveVoiceSessionEvent) {
            self.event_calls.fetch_add(1, Ordering::SeqCst);
            if matches!(event, LiveVoiceSessionEvent::Ready { .. }) {
                self.saw_ready_event.store(true, Ordering::SeqCst);
            }
        }

        fn on_ui_status_changed(&self, ui: &CoreUiStatus) {
            self.ui_calls.fetch_add(1, Ordering::SeqCst);
            if !ui.screen_active {
                self.saw_screen_off_ui.store(true, Ordering::SeqCst);
            }
        }

        fn on_session_stopped(&self) {
            self.stopped_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn with_hooks_invokes_lifecycle_callbacks_and_stopped_once() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let Ok(ws) = accept_async(stream).await else {
                return;
            };
            let (mut write, mut read) = ws.split();
            let _ = read.next().await;
            let _ = write
                .send(Message::text(json!({ "setupComplete": {} }).to_string()))
                .await;
            let _ = read.next().await;
        });

        let host = Arc::new(RecordingHost::new());
        let hooks = Arc::new(RecordingHooks::default());
        let rt = Arc::new(
            AndroidRuntimeCore::with_hooks(
                Arc::clone(&host) as Arc<dyn AndroidHostBridge>,
                PlatformPromptProfile::android(TEST_PERSONA),
                Arc::clone(&hooks) as Arc<dyn AndroidSessionHooks>,
            )
            .unwrap(),
        );

        // Stopping when no session is active must NOT fire on_session_stopped.
        rt.stop_session();
        assert_eq!(hooks.stopped_calls.load(Ordering::SeqCst), 0);

        let cfg = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            gemini_ws_url: Some(format!("ws://{addr}")),
            voice: Some("test-voice".to_string()),
            tavily_api_key: Some("tvly-test".to_string()),
            enable_audio: false,
            greet_on_connect: false,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };

        let mut ready_rx = host.ready_tx.subscribe();
        let mut stopped_rx = host.stopped_tx.subscribe();
        rt.start_session(cfg, false, None).unwrap();
        tokio::time::timeout(Duration::from_secs(5), ready_rx.wait_for(|v| *v))
            .await
            .unwrap()
            .unwrap();

        let rt_for_screen = Arc::clone(&rt);
        std::thread::spawn(move || rt_for_screen.set_screen_active(false))
            .join()
            .unwrap()
            .unwrap();

        rt.stop_session();
        tokio::time::timeout(Duration::from_secs(5), stopped_rx.wait_for(|v| *v))
            .await
            .unwrap()
            .unwrap();

        assert_eq!(hooks.register_calls.load(Ordering::SeqCst), 1);
        assert_eq!(hooks.customize_calls.load(Ordering::SeqCst), 1);
        assert!(hooks.event_calls.load(Ordering::SeqCst) > 0);
        assert!(hooks.saw_ready_event.load(Ordering::SeqCst));
        assert!(hooks.ui_calls.load(Ordering::SeqCst) > 0);
        assert!(hooks.saw_screen_off_ui.load(Ordering::SeqCst));
        assert_eq!(hooks.stopped_calls.load(Ordering::SeqCst), 1);

        server.abort();
        let _ = tokio::task::spawn_blocking(move || drop(rt)).await;
    }

    #[test]
    fn with_hooks_register_extra_tools_error_aborts_start_session() {
        let host = Arc::new(RecordingHost::new());
        let hooks = Arc::new(RecordingHooks {
            fail_register: true,
            ..Default::default()
        });
        let rt = AndroidRuntimeCore::with_hooks(
            Arc::clone(&host) as Arc<dyn AndroidHostBridge>,
            PlatformPromptProfile::android(TEST_PERSONA),
            Arc::clone(&hooks) as Arc<dyn AndroidSessionHooks>,
        )
        .unwrap();

        let cfg = CoreSessionConfig {
            gemini_api_key: "test-key".to_string(),
            voice: Some("test-voice".to_string()),
            tavily_api_key: Some("tvly-test".to_string()),
            enable_audio: false,
            greet_on_connect: false,
            include_desktop_paste_hints: false,
            ..CoreSessionConfig::default()
        };

        let err = rt.start_session(cfg, false, None).unwrap_err();
        assert!(err.to_string().contains("extra tool registration failed"));
        assert!(!rt.is_running());
        assert_eq!(hooks.register_calls.load(Ordering::SeqCst), 1);
        assert_eq!(hooks.customize_calls.load(Ordering::SeqCst), 0);
        assert_eq!(hooks.stopped_calls.load(Ordering::SeqCst), 0);
    }
}
