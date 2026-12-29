# Kiến trúc Workspace & Plugin Tool

## Cargo Workspace (3 tầng đối xứng: `crates/` → `platforms/` → `apps/`)

Dự án dùng một nhánh **`main`** duy nhất dưới dạng **Virtual Workspace** (`edition = "2024"`, `resolver = "3"`, **30 crates**) để đóng gói độc lập cả 3 biến thể Desktop (**`gewibu-voice-control-desktop`**, **`gehihi-voice-control-desktop`**, **`prompt-control-desktop`**) và 3 biến thể Android (**`gewibuVoiceControlMobile`**, **`gehihiVoiceControlMobile`**, **`promptControlMobile`**) với đồ thị phụ thuộc một chiều:

### Tầng 1: `crates/` — Core 100% OS-agnostic (0 code Wayland / Win32 / JNI)
- `crates/agent-core`: Lõi không thoại dùng chung (`Tool`, `ToolRegistry` kèm `execute_with_timeout`, `ToolObservation`, `SessionGuard`, `PlatformPromptProfile`, `SessionUiState`).
- `crates/platform-ports`: Các trait cổng điều khiển/nhập liệu/hệ thống/thiết bị độc lập hệ điều hành, DTO và pure validator (`anyhow`, `bytes`, `serde`), gồm `KeyboardPort::{key_down, key_up}`, `HeldKeysGuard` (giải phóng LIFO theo RAII) và `MAX_HOLD_KEYS = 4`.
- `crates/variant-gewibu-voice-control`: Chứa cấu hình persona dùng chung giữa Desktop và Mobile cho `gewibu` (`DEFAULT_VOICE` = `ja-jp-assistant-7` và `PROMPT_PERSONA` anime `em` / `senpai`). Các hằng số định danh đặc thù nền tảng nằm tại `apps/gewibu-voice-control-desktop` và `platforms/android-bridge-gewibu-voice-control-mobile`. Chỉ được depend bởi 2 crate này.
- `crates/variant-gehihi-voice-control`: Chứa cấu hình persona dùng chung giữa Desktop và Mobile cho `gehihi` (`DEFAULT_VOICE` = `Aoede` và `PROMPT_PERSONA` trung lập `tôi` / `bạn`). Các hằng số định danh đặc thù nền tảng nằm tại `apps/gehihi-voice-control-desktop` và `platforms/android-bridge-gehihi-voice-control-mobile`. Chỉ được depend bởi 2 crate này.
- `crates/avatar-core`: *(Chỉ `gewibu-voice-control-*`)* Engine nhân vật 3D thuần CPU độc lập GPU hỗ trợ **VRM 0.0 / 1.0**, **PMX 2.0 / 2.1**, hoạt ảnh **VRMA 1.0**, vật lý Verlet **SpringBone**, lip-sync và `AssetSource` đa nền tảng.
- `crates/avatar-wgpu`: *(Chỉ `gewibu-voice-control-*`)* Pipeline render 3D `wgpu` tái sử dụng (MToon shader, Toon LUT, Sphere/Matcap maps, viền outline, blit) kèm helper `select_transparent_alpha_mode` / `select_surface_format`.
- `crates/http-client`: Khởi tạo thống nhất `rustls` (`ring`) crypto provider, factory `reqwest::Client` dùng `webpki-root-certs` (`tls_certs_only`), `send_with_retry` (`RetryPolicy`: tối đa 2 lần thử lại, backoff `300 ms..2000 ms`, xử lý `408`/`429`/`5xx`, tôn trọng header `Retry-After`), và các helper phân tích phản hồi LLM/VLM dùng chung (`strip_thinking_tags` cho `<think>`/`<thought>`, `strip_markdown_fences`, `extract_first_json_value`/`extract_first_json_object`).
- `crates/llm-client`: HTTP client **thống nhất 3 nhà cung cấp** không thoại dùng chung cho `prompt-agent`, `prompt-control-*` và fallback grounding Android: `openai-compatible` (hỗ trợ `json_mode` gửi `response_format: {"type": "json_object"}` khi `tools` rỗng), `google-ai-studio` (endpoint cố định `https://generativelanguage.googleapis.com`), `gemini-platform-express` (endpoint cố định `https://aiplatform.googleapis.com`), kèm bảo vệ tràn kích thước base64 cho Gemini.
- `crates/prompt-agent`: Engine tác vụ văn bản kiểu **Agent-S3** (vòng lặp HTTP request-response **Worker LLM** + **Reflection LLM** tùy chọn, kỷ luật 1 hành động mỗi lượt qua `validate_worker_response`, đánh dấu thao tác trực quan `visual_marker.rs` cho Reflection, tỉa ngữ cảnh UI cũ qua `prune_stale_ui_contexts`, gửi sự kiện có thể hủy qua `emit_cancellable`, cửa sổ ảnh lịch sử *Trajectory Image Windowing*, bộ nhớ làm việc `save_note` / `finish_task` / `fail_task`, giới hạn timeout từng tool, không kéo `gemini-live`/`voice-audio`).
- `crates/gemini-live`: *(Chỉ nhánh `voice-control`)* WebSocket client kết nối Gemini Live & giao thức `BidiGenerateContent` (dùng `clientContent` với `turnComplete: true` cho tin nhắn văn bản; không bật `proactivity`).
- `crates/tavily-client`: Async HTTP client gọi Tavily Search API.
- `crates/vlm-client`: *(Chỉ Desktop)* OpenAI-compatible HTTP client cho VLM grounding (`lfm3-vl` / `holo3.1`).
- `crates/voice-audio`: *(Chỉ nhánh `voice-control`)* Thu/phát âm thanh native `cpal`, DSP WebRTC `sonora` (AEC3/NS/AGC2) và `EchoGuard`.
  - Feature tùy chọn **`voice-fx`**: Bộ biến đổi giọng nói 24 kHz WSOLA `VoiceFx` (chỉ bật ở `gewibu-voice-control-desktop` và `android-bridge-gewibu-voice-control-mobile`).
  - Feature tùy chọn **`playback-reference`**: Kênh xuất mẫu âm thanh playback cho lip-sync (chỉ bật ở `gewibu-voice-control-*`).
- `crates/live-session`: *(Chỉ nhánh `voice-control`)* Máy trạng thái phiên thoại (`runner/{mod.rs, tests.rs}`), giới hạn tốc độ đơn giản **1 FPS** cho khung hình định kỳ (đi thẳng ngay với ảnh xác minh `post_action_frame` và screen-off sentinel), `LIVE_VERIFICATION_FRAME_GUIDANCE` (`verification.frame_sent`, chỉ sống riêng tại crate này), `tool_execution_timeout`, `PromptPersona` và re-export các kiểu dùng chung từ `agent-core`.
- `crates/agent-tools`: Các tool dùng chung (`web_search`, `wait`, `type_text` nguyên tử gồm `target`/`overwrite`/`submit` cùng tùy chọn `include_desktop_paste_hints`, `clipboard`, `click_screen`/`drag_screen` hỗ trợ `hold_keys`, `scroll_screen`, `system_control`), module xác minh **2 giai đoạn** (`verification.rs`: settle đầu `450 ms` + settle phụ `550 ms`, `PostActionFrameSpec` `LIVE_DEFAULT` vs `HIGH_DETAIL`, đã gỡ `verification.frame_sent` khỏi prompt tool dùng chung), so sánh ảnh (`visual_diff.rs`), grounding (`grounding.rs`) và `register_common_tools`. Độc lập `gemini-live`/`voice-audio`.
  - Feature tùy chọn **`avatar`** (`dep:avatar-core`): chứa `SetAvatarStateTool` (`crates/agent-tools/src/avatar_state.rs`). Chỉ `gewibu-voice-control-*` bật.
- `crates/session-runtime`: *(Chỉ nhánh `voice-control`)* **Single source of truth** cho `CoreSessionConfig` và `LiveVoiceSession` (`start` / `start_with_audio`, dùng chung cho Desktop & Android). Hỗ trợ 2 feature chuyển tiếp tùy chọn **`voice-fx`** (`VoiceFxSettings`) và **`playback-reference`** (cho `LipSyncAnalyzer`).
- `crates/desktop-platform`: Lớp nền tảng Desktop không thoại dùng chung cho cả 3 app Desktop (`env`, `platform`, `tools` cốt lõi gồm `hold_keys` trên `press_hotkey`, và `DesktopToolPolicy` kiểm tra theo `KeyCombo`/`KeyCode`).
- `crates/desktop-ui`: Shell lớp phủ `wgpu` + `egui` không thoại dùng chung giữa `prompt-control-desktop` và `voice-control` Desktop (không kéo `gemini-live`/`voice-audio`/`avatar-*`).
- `crates/desktop-core`: *(Chỉ nhánh `voice-control` Desktop)* Tầng kết nối `session-runtime` với `desktop-platform` và `desktop-ui`.

### Tầng 2: `platforms/` — Platform Adapters riêng rẽ
- `platforms/desktop-common`: Helper thuần CPU dùng chung giữa Wayland và Windows (`control`, `cursor`, `keys`, `screen`, `screen_frame`, `system_math`, `typing`). Feature tùy chọn **`cursor-tracking`** (chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/wayland`: Toàn bộ backend Linux Wayland (Portal, PipeWire, EIS, wlr-virtual-input, ext-capture, `token_store`, `sysfs`/`wpctl`/`ddcutil`/`pactl`). Feature tùy chọn **`cursor-tracking`** (Hyprland cursor + `MetaCursor`; chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/windows`: Toàn bộ backend Windows (`Win32` SendInput, Clipboard, `xcap`, Core Audio WASAPI, WMI/DDC brightness, Per-Monitor DPI v2). Feature tùy chọn **`cursor-tracking`** (`GetCursorPos`; chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/android-device-core`: Lõi điều khiển Android không thoại, **không phụ thuộc `uniffi`/`ndk-context`/`gemini-live`** (`device_control.rs`, `ui_tree_first.rs` với `UiTreeFirstGrounder` hỗ trợ VLM fallback tùy chọn `Option<Arc<dyn ScreenGrounder>>`, `android_click_screen.rs`, `tools.rs` kết hợp `crates/llm-client` + `agent_tools::LlmScreenGrounder`, tích hợp `type_text` + `PostActionUiTreeTool`, và `inspect_ui(query)` có bộ lọc không đánh dấu toàn bộ UI tree là mới), dùng chung cho cả 3 flavor Android.
- `platforms/android-bridge-core`: *(Chỉ nhánh `voice-control` Android)* Lõi cầu nối Android **không phụ thuộc `uniffi`** và trung lập về biến thể (`ffi_common.rs`, `host.rs`, `ports.rs`, `runtime.rs`, `jni_init.rs` với đúng 1 hàm JNI mỏng `nativeInitAndroidContext`), dùng `android-device-core`. Có bin `uniffi-bindgen` sau feature tùy chọn **`bindgen-cli`**.
- `platforms/android-bridge-gewibu-voice-control-mobile`: Wrapper **UniFFI 0.32** gắn `variant-gewibu-voice-control` + `session-runtime/voice-fx` + `avatar-*`, biên dịch thành `libandroid_bridge_gewibu_voice_control_mobile.so`.
- `platforms/android-bridge-gehihi-voice-control-mobile`: Wrapper **UniFFI 0.32** gắn `variant-gehihi-voice-control` (không `voice-fx`/không `avatar-*`), biên dịch thành `libandroid_bridge_gehihi_voice_control_mobile.so`.
- `platforms/android-bridge-prompt-control-mobile`: Wrapper **UniFFI 0.32** không thoại, dùng `prompt-agent` + `llm-client` + `android-device-core` (không `android-bridge-core`/`gemini-live`/`voice-audio`/`avatar-*`/`ndk-context`), tích hợp khởi tạo `rustls`, watchdog hủy cưỡng bức `2.5s`, `shutdown_timeout` có giới hạn và thứ tự sự kiện `TaskFinished` không race, biên dịch thành `libandroid_bridge_prompt_control_mobile.so`.

### Tầng 3: `apps/` — Ứng dụng đầu cuối
- `apps/gewibu-voice-control-desktop`: Desktop shell nhân vật 3D VRM/PMX + Voice FX + `cursor-tracking` + `SetAvatarStateTool` + `variant-gewibu-voice-control`.
- `apps/gehihi-voice-control-desktop`: Desktop shell thanh công cụ gọn nhẹ + `variant-gehihi-voice-control`, hoàn toàn không kéo `avatar-core`, `avatar-wgpu`, `voice-fx`, `playback-reference`, `cursor-tracking`, `glam`, `gltf`, hay `zip`.
- `apps/prompt-control-desktop`: Desktop shell điều khiển bằng văn bản (Linux Wayland + Windows) dùng `prompt-agent` + `llm-client` + `desktop-platform` + `desktop-ui`, hoàn toàn không kéo `gemini-live`, `live-session`, `session-runtime`, `voice-audio`, `desktop-core`, `avatar-*`, hay `cursor-tracking`.
- `apps/android`: Dự án Gradle đa flavor (`namespace = "com.gehihi.android"`):
  - `:uniffi-bindings-gewibu-voice-control-mobile`, `:uniffi-bindings-gehihi-voice-control-mobile`, `:uniffi-bindings-prompt-control-mobile`: Kotlin bindings sinh tự động + `jna:5.17.0@aar`.
  - `:app`: Shared UI/accessibility tại `src/main/`, mã nguồn chỉ dành cho thoại tại `src/voiceControl/` (dùng chung cho `gewibuVoiceControlMobile` và `gehihiVoiceControlMobile`), flavor overrides tại `src/gewibuVoiceControlMobile/` (`com.gewibuvoicecontrolmobile.android`), `src/gehihiVoiceControlMobile/` (`com.gehihivoicecontrolmobile.android`), và `src/promptControlMobile/` (`com.promptcontrolmobile.android`). Giữ nguyên `allWarningsAsErrors = true` và `lint.warningsAsErrors = true`.

## Ma trận Cargo feature & cô lập biến thể

| Crate / Deliverable | `variant-*` | `gemini-live` / `voice-audio` | `prompt-agent` / `llm-client` | `avatar` / `avatar-*` | `voice-fx` | `playback-reference` | `cursor-tracking` |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `gewibu-voice-control-desktop` | `variant-gewibu-voice-control` | ✅ | ❌ | ✅ | ✅ | ✅ | ✅ |
| `gehihi-voice-control-desktop` | `variant-gehihi-voice-control` | ✅ | ❌ | ❌ | ❌ | ❌ | ❌ |
| `prompt-control-desktop` | ❌ | ❌ | ✅ | ❌ | ❌ | ❌ | ❌ |
| `android-bridge-gewibu-voice-control-mobile` | `variant-gewibu-voice-control` | ✅ | `llm-client` | ✅ | ✅ | ✅ | ❌ |
| `android-bridge-gehihi-voice-control-mobile` | `variant-gehihi-voice-control` | ✅ | `llm-client` | ❌ | ❌ | ❌ | ❌ |
| `android-bridge-prompt-control-mobile` | ❌ | ❌ | ✅ | ❌ | ❌ | ❌ | ❌ |
| `android-device-core` | ❌ | ❌ | `llm-client` | ❌ | ❌ | ❌ | ❌ |
| `android-bridge-core` | ❌ | ✅ | `llm-client` | ❌ | ❌ | ❌ | ❌ |

> Luôn build/clippy từng biến thể bằng lệnh `-p` riêng rẽ (không gộp nhiều app vào một lệnh `cargo build` chung) để tránh Cargo feature unification. Script `scripts/verify-artifact-isolation.sh` tự động kiểm chứng Cargo dep-tree, source-tree, Desktop binaries (Linux ELF & Windows PE `.exe`), và Android APKs/`.so`.

## Hỗ trợ nhân vật 3D trên Android (`gewibuVoiceControlMobile`)

Flavor `gewibuVoiceControlMobile` **đã bật** hỗ trợ nhân vật 3D thông qua `platforms/android-bridge-gewibu-voice-control-mobile` (tích hợp `avatar-core`, `avatar-wgpu`, `agent-tools` feature `avatar` chứa `SetAvatarStateTool`, và `session-runtime` features `voice-fx` + `playback-reference`), hoàn toàn cô lập khỏi `gehihiVoiceControlMobile` và `promptControlMobile`:
1. `crates/avatar-core` và `crates/avatar-wgpu` hoàn toàn độc lập `egui`/`winit` và cung cấp sẵn `select_transparent_alpha_mode` / `select_surface_format`.
2. `crates/agent-tools` bật feature `avatar` chứa `SetAvatarStateTool` trên cả `gewibu-voice-control-desktop` và `android-bridge-gewibu-voice-control-mobile`.
3. `crates/session-runtime::LiveVoiceSession` bật `playback-reference` + `emit_playback_reference: bool` để cấp dữ liệu cho `LipSyncAnalyzer` ở cả Desktop và Android `gewibuVoiceControlMobile`.

## Hướng dẫn 2 bước thêm Plugin Tool mới

1. **Tạo file tool mới** theo đúng phạm vi nền tảng / biến thể:
   - Tool dùng chung đa nền tảng: `crates/agent-tools/src/<ten_tool>.rs`.
   - Tool riêng desktop: `apps/gewibu-voice-control-desktop/src/tools/<ten_tool>.rs`, `apps/gehihi-voice-control-desktop/src/tools/<ten_tool>.rs`, và/hoặc `crates/desktop-platform/src/tools/`.
   - Tool riêng Android: `platforms/android-device-core/src/<ten_tool>.rs` (dùng chung cho cả 3 flavor), `platforms/android-bridge-core/src/<ten_tool>.rs` (nhánh voice), hoặc `platforms/android-bridge-{gewibu-voice-control-mobile|gehihi-voice-control-mobile|prompt-control-mobile}/src/`.
2. **Đăng ký 1 dòng** trong `register_common_tools` (`crates/agent-tools/src/lib.rs`), `build_desktop_tools` (`apps/{gewibu-voice-control-desktop|gehihi-voice-control-desktop}/src/tools/mod.rs`), `AndroidRuntime::start_session_inner` (`platforms/android-bridge-core/src/runtime.rs`), hoặc runner tương ứng của `prompt-control-{desktop|mobile}`.

## Kiểm tra đa nền tảng & cô lập biến thể

```bash
# Chạy full check suite (isolation --tree-only, feature-off, per-variant clippy/test,
# workspace clippy/test, Windows cross-check, Android Gradle unit test & lint)
bash scripts/check-all.sh

# Quét cô lập sâu trên artifact đã build (debug hoặc --release)
bash scripts/verify-artifact-isolation.sh
bash scripts/verify-artifact-isolation.sh --release
```
