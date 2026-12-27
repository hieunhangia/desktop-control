# Kiến trúc Workspace & Plugin Tool

## Cargo Workspace (3 tầng đối xứng: `crates/` → `platforms/` → `apps/`)

Dự án dùng một nhánh **`main`** duy nhất dưới dạng **Virtual Workspace** (`edition = "2024"`, `resolver = "3"`, **20 crates**) để đóng gói độc lập cả hai biến thể **`gewibu voice control desktop`** (`gewibu-voice-control-desktop`) và **`gehihi voice control desktop`** (`gehihi-voice-control-desktop`) với đồ thị phụ thuộc một chiều:

### Tầng 1: `crates/` — Core 100% OS-agnostic (0 code Wayland / Win32 / JNI)
- `crates/platform-ports`: Các trait cổng điều khiển/nhập liệu/hệ thống/thiết bị độc lập hệ điều hành, DTO và pure validator (`anyhow`, `bytes`, `serde`).
- `crates/variant-gewibu-voice-control`: Chứa cấu hình persona dùng chung giữa Desktop và Mobile cho `gewibu` (`DEFAULT_VOICE` = `ja-jp-assistant-7` và `PROMPT_PERSONA` anime `em` / `senpai`). Các hằng số định danh đặc thù nền tảng nằm tại `apps/gewibu-voice-control-desktop` và `platforms/android-bridge-gewibu-voice-control-mobile`. Chỉ được depend bởi 2 crate này.
- `crates/variant-gehihi-voice-control`: Chứa cấu hình persona dùng chung giữa Desktop và Mobile cho `gehihi` (`DEFAULT_VOICE` = `Aoede` và `PROMPT_PERSONA` trung lập `tôi` / `bạn`). Các hằng số định danh đặc thù nền tảng nằm tại `apps/gehihi-voice-control-desktop` và `platforms/android-bridge-gehihi-voice-control-mobile`. Chỉ được depend bởi 2 crate này.
- `crates/avatar-core`: *(Chỉ `gewibu-voice-control-desktop`)* Engine nhân vật 3D thuần CPU độc lập GPU hỗ trợ **VRM 0.0 / 1.0**, **PMX 2.0 / 2.1**, hoạt ảnh **VRMA 1.0**, vật lý Verlet **SpringBone**, lip-sync và `AssetSource` đa nền tảng.
- `crates/avatar-wgpu`: *(Chỉ `gewibu-voice-control-desktop`)* Pipeline render 3D `wgpu` tái sử dụng (MToon shader, Toon LUT, Sphere/Matcap maps, viền outline, blit) kèm helper `select_transparent_alpha_mode` / `select_surface_format`.
- `crates/gemini-live`: WebSocket client kết nối Gemini Live & giao thức `BidiGenerateContent` (dùng `clientContent` với `turnComplete: true` cho tin nhắn văn bản; không bật `proactivity`).
- `crates/http-client`: Khởi tạo thống nhất `rustls` (`ring`) crypto provider và factory `reqwest::Client` dùng `webpki-root-certs` (`tls_certs_only`) dùng chung cho Desktop và Android.
- `crates/tavily-client`: Async HTTP client gọi Tavily Search API.
- `crates/vlm-client`: *(Chỉ Desktop)* OpenAI-compatible HTTP client cho VLM grounding (`lfm3-vl` / `holo3.1`).
- `crates/voice-audio`: Thu/phát âm thanh native `cpal`, DSP WebRTC `sonora` (AEC3/NS/AGC2) và `EchoGuard`.
  - Feature tùy chọn **`voice-fx`**: Bộ biến đổi giọng nói 24 kHz WSOLA `VoiceFx` (chỉ bật ở `gewibu-voice-control-desktop` và `android-bridge-gewibu-voice-control-mobile`).
  - Feature tùy chọn **`playback-reference`**: Kênh xuất mẫu âm thanh playback cho lip-sync (chỉ bật ở `gewibu-voice-control-desktop`).
- `crates/live-session`: Máy trạng thái phiên thoại (`runner/{mod.rs, tests.rs}`), giới hạn tốc độ đơn giản **1 FPS** cho khung hình định kỳ (đi thẳng ngay với ảnh xác minh `post_action_frame` và screen-off sentinel), log `debug!`, `PromptPersona` + `PlatformPromptProfile` (tách riêng prompt Desktop/Android và hoàn toàn trung lập về biến thể), `SessionUiState` / `SessionUiSnapshot`, `SessionGuard` (`mutates_ui`) và framework plugin `Tool` / `ToolRegistry`.
- `crates/agent-tools`: Các tool dùng chung (`web_search`, `wait`, `type_text` với tùy chọn `include_desktop_paste_hints`, `clipboard`, `click_screen`, `scroll_screen`, `drag_screen`, `system_control`), module xác minh (`verification.rs`), so sánh ảnh (`visual_diff.rs`), VLM grounding (`grounding.rs`) và `register_common_tools`.
  - Feature tùy chọn **`avatar`** (`dep:avatar-core`): chứa `SetAvatarStateTool` (`crates/agent-tools/src/avatar_state.rs`). Chỉ `apps/gewibu-voice-control-desktop` bật mặc định.
- `crates/session-runtime`: **Single source of truth** cho `CoreSessionConfig` và `LiveVoiceSession` (`start` / `start_with_audio`, dùng chung cho Desktop & Android). Hỗ trợ 2 feature chuyển tiếp tùy chọn **`voice-fx`** (`VoiceFxSettings`) và **`playback-reference`** (cho `LipSyncAnalyzer`).

### Tầng 2: `platforms/` — Platform Adapters riêng rẽ
- `platforms/desktop-common`: Helper thuần CPU dùng chung giữa Wayland và Windows (`control`, `cursor`, `keys`, `screen`, `screen_frame`, `system_math`, `typing`). Feature tùy chọn **`cursor-tracking`** (chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/wayland`: Toàn bộ backend Linux Wayland (Portal, PipeWire, EIS, wlr-virtual-input, ext-capture, `token_store`, `sysfs`/`wpctl`/`ddcutil`/`pactl`). Feature tùy chọn **`cursor-tracking`** (Hyprland cursor + `MetaCursor`; chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/windows`: Toàn bộ backend Windows (`Win32` SendInput, Clipboard, `xcap`, Core Audio WASAPI, WMI/DDC brightness, Per-Monitor DPI v2). Feature tùy chọn **`cursor-tracking`** (`GetCursorPos`; chỉ bật ở `gewibu-voice-control-desktop`).
- `platforms/android-bridge-core`: Lõi cầu nối Android **không phụ thuộc `uniffi`** và trung lập về biến thể (`ffi_common.rs`, `host.rs`, `ports.rs`, `runtime.rs`, `jni_init.rs` với đúng 1 hàm JNI mỏng `nativeInitAndroidContext`, cùng module grounding độc lập `llm_grounding.rs` hỗ trợ `openai-compatible` / `google-ai-studio`, `device_control.rs`, `ui_tree_first.rs`, `android_click_screen.rs`). Có bin `uniffi-bindgen` sau feature tùy chọn **`bindgen-cli`**.
- `platforms/android-bridge-gewibu-voice-control-mobile`: Wrapper **UniFFI 0.32** gắn `variant-gewibu-voice-control` + `session-runtime/voice-fx`, biên dịch thành `libandroid_bridge_gewibu_voice_control_mobile.so`.
- `platforms/android-bridge-gehihi-voice-control-mobile`: Wrapper **UniFFI 0.32** gắn `variant-gehihi-voice-control` (không `voice-fx`), biên dịch thành `libandroid_bridge_gehihi_voice_control_mobile.so`.

### Tầng 3: `apps/` — Ứng dụng đầu cuối
- `apps/gewibu-voice-control-desktop`: Desktop shell nhân vật 3D VRM/PMX + Voice FX + `cursor-tracking` + `SetAvatarStateTool` + `variant-gewibu-voice-control`.
- `apps/gehihi-voice-control-desktop`: Desktop shell thanh công cụ gọn nhẹ + `variant-gehihi-voice-control`, hoàn toàn không kéo `avatar-core`, `avatar-wgpu`, `voice-fx`, `playback-reference`, `cursor-tracking`, `glam`, `gltf`, hay `zip`.
- `apps/android`: Dự án Gradle đa flavor (`namespace = "com.gehihi.android"`):
  - `:uniffi-bindings-gewibu-voice-control-mobile`: Kotlin bindings sinh tự động từ `android-bridge-gewibu-voice-control-mobile` + `jna:5.17.0@aar`.
  - `:uniffi-bindings-gehihi-voice-control-mobile`: Kotlin bindings sinh tự động từ `android-bridge-gehihi-voice-control-mobile` + `jna:5.17.0@aar`.
  - `:app`: Shared UI/services tại `src/main/`, flavor overrides tại `src/gewibuVoiceControlMobile/` (`applicationId = "com.gewibuvoicecontrolmobile.android"`) và `src/gehihiVoiceControlMobile/` (`applicationId = "com.gehihivoicecontrolmobile.android"`). Giữ nguyên `allWarningsAsErrors = true` và `lint.warningsAsErrors = true`.

## Ma trận Cargo feature & cô lập biến thể

| Crate / Deliverable | `variant-*` | `avatar` / `avatar-*` | `voice-fx` | `playback-reference` | `cursor-tracking` |
| :--- | :---: | :---: | :---: | :---: | :---: |
| `gewibu-voice-control-desktop` | `variant-gewibu-voice-control` | ✅ | ✅ | ✅ | ✅ |
| `gehihi-voice-control-desktop` | `variant-gehihi-voice-control` | ❌ | ❌ | ❌ | ❌ |
| `android-bridge-gewibu-voice-control-mobile` | `variant-gewibu-voice-control` | ❌ | ✅ | ❌ | ❌ |
| `android-bridge-gehihi-voice-control-mobile` | `variant-gehihi-voice-control` | ❌ | ❌ | ❌ | ❌ |
| `android-bridge-core` | ❌ | ❌ | ❌ | ❌ | ❌ |

> Luôn build/clippy từng biến thể bằng lệnh `-p` riêng rẽ (không gộp nhiều app vào một lệnh `cargo build` chung) để tránh Cargo feature unification. Script `scripts/verify-artifact-isolation.sh` tự động kiểm chứng Cargo dep-tree, source-tree, Desktop binaries (Linux ELF & Windows PE `.exe`), và Android APKs/`.so`.

## Sẵn sàng cho nhân vật 3D trên Android (`gewibuVoiceControlMobile`)

Kiến trúc đã chuẩn bị sẵn 3 móc nối sạch để tích hợp Avatar 3D lên flavor `gewibuVoiceControlMobile` mà không ảnh hưởng `gehihiVoiceControlMobile`:
1. `crates/avatar-core` và `crates/avatar-wgpu` hoàn toàn độc lập `egui`/`winit` và đã có sẵn `select_transparent_alpha_mode` / `select_surface_format`.
2. `crates/agent-tools` có sẵn feature `avatar` chứa `SetAvatarStateTool` (Android hiện chưa bật).
3. `crates/session-runtime::LiveVoiceSession` hỗ trợ `playback-reference` + `emit_playback_reference: bool` để cấp dữ liệu cho `LipSyncAnalyzer`.

## Hướng dẫn 2 bước thêm Plugin Tool mới

1. **Tạo file tool mới** theo đúng phạm vi nền tảng / biến thể:
   - Tool dùng chung đa nền tảng: `crates/agent-tools/src/<ten_tool>.rs`.
   - Tool riêng desktop: `apps/gewibu-voice-control-desktop/src/tools/<ten_tool>.rs` và/hoặc `apps/gehihi-voice-control-desktop/src/tools/<ten_tool>.rs`.
   - Tool riêng Android: `platforms/android-bridge-core/src/<ten_tool>.rs` (dùng chung) hoặc `platforms/android-bridge-{gewibu-voice-control-mobile|gehihi-voice-control-mobile}/src/`.
2. **Đăng ký 1 dòng** trong `register_common_tools` (`crates/agent-tools/src/lib.rs`), `build_desktop_tools` (`apps/{gewibu-voice-control-desktop|gehihi-voice-control-desktop}/src/tools/mod.rs`), hoặc `AndroidRuntime::start_session_inner` (`platforms/android-bridge-core/src/runtime.rs`).

## Kiểm tra đa nền tảng & cô lập biến thể

```bash
# Chạy full check suite (isolation --tree-only, feature-off, per-variant clippy/test,
# workspace clippy/test, Windows cross-check, Android Gradle unit test & lint)
bash scripts/check-all.sh

# Quét cô lập sâu trên artifact đã build (debug hoặc --release)
bash scripts/verify-artifact-isolation.sh
bash scripts/verify-artifact-isolation.sh --release
```
