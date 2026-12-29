# Hướng dẫn Build & Sử dụng Android (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile` & `promptControlMobile`)

Ứng dụng Android (`apps/android`) dùng một dự án Gradle đa flavor (**`gewibuVoiceControlMobile`**, **`gehihiVoiceControlMobile`**, và **`promptControlMobile`**) trên nhánh `main` duy nhất, kết nối với lõi Rust qua **UniFFI 0.32** bằng các crate cầu nối tách biệt (`platforms/android-device-core`, `platforms/android-bridge-core`, `platforms/android-bridge-gewibu-voice-control-mobile`, `platforms/android-bridge-gehihi-voice-control-mobile`, `platforms/android-bridge-prompt-control-mobile`) và 3 Gradle binding module riêng (`:uniffi-bindings-gewibu-voice-control-mobile`, `:uniffi-bindings-gehihi-voice-control-mobile`, `:uniffi-bindings-prompt-control-mobile`).

| Flavor | `applicationId` | Nhãn ứng dụng | Native library | Binding module | Quyền & Tính năng riêng |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`gewibuVoiceControlMobile`** | `com.gewibuvoicecontrolmobile.android` | `gewibu voice control mobile` | `libandroid_bridge_gewibu_voice_control_mobile.so` | `:uniffi-bindings-gewibu-voice-control-mobile` | 5 quyền (có `RECORD_AUDIO`), `src/voiceControl/`, persona anime (`ja-jp-assistant-7`), **Voice FX**, **Nhân vật 3D** (`avatar-core`, `avatar-wgpu`, `playback-reference`, `set_avatar_state`) |
| **`gehihiVoiceControlMobile`** | `com.gehihivoicecontrolmobile.android` | `gehihi voice control mobile` | `libandroid_bridge_gehihi_voice_control_mobile.so` | `:uniffi-bindings-gehihi-voice-control-mobile` | 5 quyền (có `RECORD_AUDIO`), `src/voiceControl/`, persona trung lập (`Aoede`), chỉ hiển thị dạng pill, không Voice FX / không `avatar-*` |
| **`promptControlMobile`** | `com.promptcontrolmobile.android` | `prompt control mobile` | `libandroid_bridge_prompt_control_mobile.so` | `:uniffi-bindings-prompt-control-mobile` | **4 quyền** (không `RECORD_AUDIO`, không `FOREGROUND_SERVICE_MICROPHONE`), `PromptForegroundService` (`dataSync`), điều khiển bằng câu lệnh văn bản HTTP request-response (`prompt-agent` + `llm-client`), không âm thanh / không Voice FX / không `avatar-*` |

## Yêu cầu hệ thống

- Thiết bị/máy ảo: **Android 11 trở lên (API 30+)**
- Môi trường build:
  - **JDK 17**
  - **Android SDK 37** (`compileSdk = 37`, `targetSdk = 37`, `minSdk = 30`)
  - **Android NDK `30.0.16248370`**
  - **Gradle `9.9.4`**, **AGP `9.5.3`**, **Kotlin `2.5.0`**, **JNA `5.17.0@aar`**
  - **Rust** + **`cargo-ndk`** (`cargo install cargo-ndk`)
  - Targets Rust tương ứng:
    ```bash
    rustup target add aarch64-linux-android x86_64-linux-android
    ```
  - Biến môi trường tùy chọn: `ANDROID_HOME` (mặc định `$HOME/Android/Sdk`) và `ANDROID_NDK_HOME` (mặc định `$ANDROID_HOME/ndk/30.0.16248370`).

## Build APK

Chạy script từ thư mục gốc repository:

```bash
# Build debug cả ba flavor (mặc định: --variant all, ABI arm64-v8a)
bash scripts/build-android-apk.sh

# Build riêng từng flavor
bash scripts/build-android-apk.sh --variant gewibu-voice-control-mobile
bash scripts/build-android-apk.sh --variant gehihi-voice-control-mobile
bash scripts/build-android-apk.sh --variant prompt-control-mobile

# Build release cả ba flavor (R8 minify + shrink resources)
bash scripts/build-android-apk.sh --variant all --release

# Build kèm ABI x86_64 cho máy ảo emulator
bash scripts/build-android-apk.sh --variant all --all-abis

# Build lại nhanh phần Kotlin (bỏ qua compile Rust)
bash scripts/build-android-apk.sh --variant all --skip-rust

# Bỏ qua bước Gradle unit test / lint khi cần build nhanh
bash scripts/build-android-apk.sh --variant all --skip-checks
```

Hoặc chỉ build native `.so` + sinh UniFFI bindings qua `scripts/build-android-rust.sh`:

```bash
bash scripts/build-android-rust.sh --variant all
bash scripts/build-android-rust.sh --variant gehihi-voice-control-mobile --release --all-abis
```

Đầu ra APK:
- **gewibu voice control mobile Debug / Release:**
  - `apps/android/app/build/outputs/apk/gewibuVoiceControlMobile/debug/app-gewibuVoiceControlMobile-debug.apk`
  - `apps/android/app/build/outputs/apk/gewibuVoiceControlMobile/release/app-gewibuVoiceControlMobile-release.apk`
- **gehihi voice control mobile Debug / Release:**
  - `apps/android/app/build/outputs/apk/gehihiVoiceControlMobile/debug/app-gehihiVoiceControlMobile-debug.apk`
  - `apps/android/app/build/outputs/apk/gehihiVoiceControlMobile/release/app-gehihiVoiceControlMobile-release.apk`
- **prompt control mobile Debug / Release:**
  - `apps/android/app/build/outputs/apk/promptControlMobile/debug/app-promptControlMobile-debug.apk`
  - `apps/android/app/build/outputs/apk/promptControlMobile/release/app-promptControlMobile-release.apk`

> **Lưu ý ký số:** Hiện tại `assemble{GewibuVoiceControlMobile,GehihiVoiceControlMobile,PromptControlMobile}Release` / `bash scripts/build-android-apk.sh --release` mặc định ký bằng debug keystore cục bộ (và xác minh bằng `apksigner`) để cài sideload nhanh qua `adb install`; bắt buộc cấu hình release keystore riêng trong `signingConfigs` trước khi phát hành công khai lên store.

Script `build-android-apk.sh` tự động:
1. Gọi `scripts/build-android-rust.sh` để build riêng từng crate `android-bridge-{gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}` bằng lệnh `cargo-ndk` độc lập (tránh feature unification), kiểm tra căn chỉnh 16KB bằng `llvm-readelf`, và sinh code Kotlin type-safe bằng `cargo run --locked -p android-bridge-core --features bindgen-cli --bin uniffi-bindgen` vào `apps/android/uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}/src/main/java/`.
2. Chặn mọi file `.so` legacy dưới `apps/android/app/src/main/jniLibs/` hoặc `.so` chéo flavor dưới `src/{gewibuVoiceControlMobile,gehihiVoiceControlMobile,promptControlMobile}/jniLibs/`.
3. Chạy Gradle `test{GewibuVoiceControlMobile,GehihiVoiceControlMobile,PromptControlMobile}DebugUnitTest`, `lint{GewibuVoiceControlMobile,GehihiVoiceControlMobile,PromptControlMobile}{Debug,Release}` và `assemble{GewibuVoiceControlMobile,GehihiVoiceControlMobile,PromptControlMobile}{Debug,Release}` với `-PandroidAbis=...`.
4. Xác minh mỗi APK chỉ chứa đúng `lib/<abi>/libandroid_bridge_{gewibu_voice_control_mobile|gehihi_voice_control_mobile|prompt_control_mobile}.so` tương ứng (từ chối mọi `libandroid_bridge*.so` khác hoặc legacy) và **mọi file `.so` bên trong APK** (kể cả `libjnidispatch.so` từ JNA `5.17.0@aar`) đạt alignment `>= 0x4000` (16KB page-size cho Android 15+ / Google Play).
5. Kiểm tra chữ ký APK bằng `apksigner` (nếu có trong `ANDROID_HOME/build-tools`).

## Kiểm chứng cô lập APK & `.so`

```bash
# Kiểm tra APK debug (mặc định ABI arm64-v8a)
bash scripts/verify-artifact-isolation.sh --skip-desktop

# Kiểm tra APK release (cả hai ABI nếu thêm --all-abis)
bash scripts/verify-artifact-isolation.sh --release --skip-desktop
```

## Kiến trúc cầu nối UniFFI & Gradle multi-flavor

- **`platforms/android-device-core`**: Lõi điều khiển thiết bị Android không thoại dùng chung cho cả 3 flavor (`device_control.rs`, `ui_tree_first.rs`, `android_click_screen.rs`, `tools.rs` kết hợp `crates/llm-client` + `agent_tools::LlmScreenGrounder`), không phụ thuộc `uniffi`, `ndk-context`, `gemini-live`, hay `voice-audio`.
- **`platforms/android-bridge-core`**: Lõi cầu nối dùng chung cho nhánh thoại (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile`), không chứa `uniffi` hay nhận diện biến thể (`ffi_common.rs`, `host.rs`, `ports.rs`, `runtime.rs` dùng `session-runtime::LiveVoiceSession` + `PlatformPromptProfile::android()`, `jni_init.rs` giữ đúng 1 hàm JNI mỏng `nativeInitAndroidContext` cho `ndk_context`/`tracing-android`, và bin `uniffi-bindgen` sau feature `bindgen-cli`).
- **`platforms/android-bridge-gewibu-voice-control-mobile`**: Gắn `variant-gewibu-voice-control`, bật `session-runtime/voice-fx`, `avatar-core`, `avatar-wgpu`, `playback-reference` và `agent-tools/avatar` (`set_avatar_state`), export UniFFI `libandroid_bridge_gewibu_voice_control_mobile.so` (kèm `AndroidVoiceFxConfig`) và cầu nối native `AvatarNativeBridge`.
- **`platforms/android-bridge-gehihi-voice-control-mobile`**: Gắn `variant-gehihi-voice-control`, **không** bật `voice-fx` hay bất kỳ `avatar-*` nào, export UniFFI `libandroid_bridge_gehihi_voice_control_mobile.so` (chỉ dạng pill).
- **`platforms/android-bridge-prompt-control-mobile`**: Lõi cầu nối không thoại dùng `prompt-agent` + `llm-client` + `android-device-core` (không kéo `android-bridge-core`, `gemini-live`, `voice-audio`, `avatar-*`, hay `ndk-context`), export UniFFI `libandroid_bridge_prompt_control_mobile.so`.
- **`apps/android/uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}`**: Ba Gradle library module độc lập chứa Kotlin binding sinh tự động + `net.java.dev.jna:jna:5.17.0@aar`.
- **`apps/android/app`**:
  - `namespace = "com.gehihi.android"` dùng chung cho mã nguồn Kotlin/resources nền tảng dưới `src/main/`.
  - Mã nguồn chỉ dành cho thoại (`AgentForegroundService`, `RECORD_AUDIO`, `FOREGROUND_SERVICE_MICROPHONE`, UI phiên thoại) được cô lập tại **`src/voiceControl/`** (test tại `src/testVoiceControl/`) và chỉ nạp cho `gewibuVoiceControlMobile` và `gehihiVoiceControlMobile`.
  - `productFlavors` đặt `applicationId` riêng cho từng biến thể (`com.gewibuvoicecontrolmobile.android`, `com.gehihivoicecontrolmobile.android`, `com.promptcontrolmobile.android`) và nối dependency cô lập tới `:uniffi-bindings-*` tương ứng.
  - Mã nguồn, layout và strings riêng đặt tại `src/gewibuVoiceControlMobile/`, `src/gehihiVoiceControlMobile/`, và `src/promptControlMobile/` (`PromptForegroundService` chạy loại `dataSync`, prefs `prompt_control_mobile_config`, kênh `prompt_control_mobile_agent`).
  - Giữ nguyên kiểm tra nghiêm ngặt `allWarningsAsErrors = true` và `lint.warningsAsErrors = true`.

## Cài đặt sideload qua `adb`

```bash
adb install -r apps/android/app/build/outputs/apk/gewibuVoiceControlMobile/debug/app-gewibuVoiceControlMobile-debug.apk
adb install -r apps/android/app/build/outputs/apk/gehihiVoiceControlMobile/debug/app-gehihiVoiceControlMobile-debug.apk
adb install -r apps/android/app/build/outputs/apk/promptControlMobile/debug/app-promptControlMobile-debug.apk
```

## Cấu hình & Quyền cần cấp

Nhấn biểu tượng bánh răng (**⚙**) trên màn hình chính để mở **Cài đặt** (`SettingsActivity`).
- Với nhánh thoại (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile`): cấu hình Gemini Live, Tavily Search, **LLM Grounding**, **`allowAiToSeeOverlay`** và các nhóm công cụ. Riêng `gewibuVoiceControlMobile` có thêm mục **Hiệu ứng giọng nói (Voice FX)** và **Nhân vật 3D (Avatar)**.
- Với **`promptControlMobile`**: cấu hình **Worker LLM**, **Reflection LLM** (tùy chọn, mặc định dùng chung Worker), **LLM Grounding**, `max_steps` (`1..=200`), `max_trajectory_images` (`1..=32`), `enable_reflection`, `tool_timeout_ms`, và Tavily Search — không có mục Gemini Live, micro, Voice FX hay Avatar.

### Nhân vật 3D nổi (chỉ `gewibuVoiceControlMobile`)

- **`FloatingAvatarOverlay`** dùng `TextureView` kết hợp bề mặt trong suốt `avatar-wgpu`; kích thước `1x` thích ứng ~30% chiều rộng màn hình theo tỷ lệ `13:16`, hỗ trợ preset tỷ lệ `1x` / `1.3x` / `1.6x` / `2x` / `0.5x`.
- Thu gọn overlay sẽ tạm dừng render GPU để tiết kiệm pin. Nếu thiếu model, thiếu `idle.vrma` hoặc GPU không sẵn sàng, overlay tự động fallback về dạng pill gọn nhẹ.
- Quản lý tài nguyên trong **Cài đặt** (`AvatarStorageManager` qua SAF picker): nhập file `.vrm`, gói `.zip` (PMX), thư mục PMX, và các clip `.vrma` (`idle.vrma` + action clips) vào thư mục riêng tư `filesDir/avatars/`.
- Flavor **`gehihiVoiceControlMobile`** luôn chỉ chạy dạng pill và hoàn toàn không chứa code hay native dependency `avatar-*`.

Tùy chọn nhà cung cấp **LLM Grounding** (dropdown):
- **`off`**: Tắt fallback trực quan, chỉ dùng UI tree của `AccessibilityService`.
- **`openai-compatible`**:
  - Bắt buộc: **`Base URL`**, **`Model`**.
  - Tùy chọn: **`API Key`**, **`Timeout ms`** (mặc định `20000`).
- **`google-ai-studio`**:
  - Bắt buộc: **`Model`** (ví dụ `gemini-2.5-flash`) và **`Google AI Studio API Key`** riêng biệt (tách khỏi API key của Gemini Live).
  - Endpoint cố định: `https://generativelanguage.googleapis.com`; tùy chọn **`Timeout ms`** (mặc định `20000`).
- **`gemini-platform-express`**:
  - Bắt buộc: **`Model`** và **`API Key`**.
  - Endpoint cố định: `https://aiplatform.googleapis.com`; tùy chọn **`Timeout ms`** (mặc định `20000`).

Các provider đều dùng chung **universal JSON coordinate prompt chuẩn hóa `0..=1000`** qua `crates/llm-client`. Điều khiển giao diện vẫn theo nguyên tắc **UI-tree-first** (`inspect_ui` / `click_node` là chính) và chỉ gọi LLM Grounding làm fallback trực quan qua `click_screen` / `drag_screen` khi cần — không tải model cục bộ hay suy luận trên thiết bị. Công cụ `type_text` trên Android hỗ trợ `target` + `context` (tìm theo UI-tree-first, có fallback LLM grounder tùy chọn) và tự đính kèm `ui_tree` gọn sau thao tác.

### Bảo mật & độ tin cậy runtime

- **Mã hóa API key tại chỗ (`SecretStore.kt`):** Lưu trữ API key bằng **`AndroidKeyStore` AES-256-GCM** (tiền tố `enc:v1:`), tự động nâng cấp dữ liệu plaintext cũ lên dạng mã hóa khi lưu lại, kết hợp `allowBackup="false"` và quy tắc loại trừ sao lưu.
- **`AgentAccessibilityService`:** Áp trần duyệt cây thô (`MAX_RAW_NODES = 1500`, `MAX_TREE_DEPTH = 40`), guard thực thi gesture trên main thread, retry focus ô nhập ngoài main thread cho `typeText`, gắn cờ nội dung nhạy cảm (`ClipDescription.EXTRA_IS_SENSITIVE` trên API 33+) và bảo toàn toàn bộ `ClipData` khi fallback qua `ACTION_PASTE`.
- **Hủy tác vụ & chống nhấp nháy overlay:** `PromptRuntimeHub` / `PromptForegroundService` hủy không khóa qua `AtomicLong` kết hợp watchdog `2.5s` phía Rust; ở nhánh thoại, `AgentForegroundService` chỉ tạm ẩn overlay khi chụp ảnh grounding/xác minh tường minh (không ẩn theo luồng màn hình 1 FPS) để tránh hiện tượng nhấp nháy 1 Hz.

**Quyền cần cấp:**
- `gewibuVoiceControlMobile` / `gehihiVoiceControlMobile` (**5 quyền**):
  1. **Microphone (`RECORD_AUDIO`)**
  2. **Thông báo (`POST_NOTIFICATIONS`, Android 13+)**
  3. **Hiển thị trên ứng dụng khác (`SYSTEM_ALERT_WINDOW`)**
  4. **Sửa đổi cài đặt hệ thống (`WRITE_SETTINGS`)**
  5. **Dịch vụ trợ năng (`AccessibilityService`)** — trên Android 13+ với APK sideload, cần bật **"Cho phép cài đặt bị hạn chế" (Allow restricted settings)** trong Thông tin ứng dụng trước.
- `promptControlMobile` (**4 quyền** — **không** yêu cầu `RECORD_AUDIO` hay `FOREGROUND_SERVICE_MICROPHONE`):
  1. **Thông báo (`POST_NOTIFICATIONS`, Android 13+)**
  2. **Hiển thị trên ứng dụng khác (`SYSTEM_ALERT_WINDOW`)**
  3. **Sửa đổi cài đặt hệ thống (`WRITE_SETTINGS`)**
  4. **Dịch vụ trợ năng (`AccessibilityService`)**
