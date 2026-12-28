# Hướng dẫn Build & Sử dụng Android (`gewibuVoiceControlMobile` & `gehihiVoiceControlMobile`)

Ứng dụng Android (`apps/android`) dùng một dự án Gradle đa flavor (**`gewibuVoiceControlMobile`** và **`gehihiVoiceControlMobile`**) trên nhánh `main` duy nhất, kết nối với lõi Rust qua **UniFFI 0.32** bằng các crate cầu nối tách biệt (`platforms/android-bridge-core`, `platforms/android-bridge-gewibu-voice-control-mobile`, `platforms/android-bridge-gehihi-voice-control-mobile`) và 2 Gradle binding module riêng (`:uniffi-bindings-gewibu-voice-control-mobile`, `:uniffi-bindings-gehihi-voice-control-mobile`).

| Flavor | `applicationId` | Nhãn ứng dụng | Native library | Binding module | Tính năng riêng |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`gewibuVoiceControlMobile`** | `com.gewibuvoicecontrolmobile.android` | `gewibu voice control mobile` | `libandroid_bridge_gewibu_voice_control_mobile.so` | `:uniffi-bindings-gewibu-voice-control-mobile` | Persona anime (`ja-jp-assistant-7`), **Voice FX** (`session-runtime/voice-fx`), **Nhân vật 3D** (`avatar-core`, `avatar-wgpu`, `playback-reference`, `set_avatar_state`) |
| **`gehihiVoiceControlMobile`** | `com.gehihivoicecontrolmobile.android` | `gehihi voice control mobile` | `libandroid_bridge_gehihi_voice_control_mobile.so` | `:uniffi-bindings-gehihi-voice-control-mobile` | Persona trung lập (`Aoede`), chỉ hiển thị dạng pill, không có Voice FX / không có dependency `avatar-*` |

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
# Build debug cả hai flavor (mặc định: --variant all, ABI arm64-v8a)
bash scripts/build-android-apk.sh

# Build riêng từng flavor
bash scripts/build-android-apk.sh --variant gewibu-voice-control-mobile
bash scripts/build-android-apk.sh --variant gehihi-voice-control-mobile

# Build release cả hai flavor (R8 minify + shrink resources)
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

> **Lưu ý ký số:** Hiện tại `assemble{GewibuVoiceControlMobile,GehihiVoiceControlMobile}Release` / `bash scripts/build-android-apk.sh --release` mặc định ký bằng debug keystore cục bộ (và xác minh bằng `apksigner`) để cài sideload nhanh qua `adb install`; bắt buộc cấu hình release keystore riêng trong `signingConfigs` trước khi phát hành công khai lên store.

Script `build-android-apk.sh` tự động:
1. Gọi `scripts/build-android-rust.sh` để build riêng từng crate `android-bridge-gewibu-voice-control-mobile` / `android-bridge-gehihi-voice-control-mobile` bằng lệnh `cargo-ndk` độc lập (tránh feature unification), kiểm tra căn chỉnh 16KB bằng `llvm-readelf`, và sinh code Kotlin type-safe bằng `cargo run --locked -p android-bridge-core --features bindgen-cli --bin uniffi-bindgen` vào `apps/android/uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile}/src/main/java/`.
2. Chặn mọi file `.so` legacy dưới `apps/android/app/src/main/jniLibs/` hoặc `.so` chéo flavor dưới `src/{gewibuVoiceControlMobile,gehihiVoiceControlMobile}/jniLibs/`.
3. Chạy Gradle `test{GewibuVoiceControlMobile,GehihiVoiceControlMobile}DebugUnitTest`, `lint{GewibuVoiceControlMobile,GehihiVoiceControlMobile}{Debug,Release}` và `assemble{GewibuVoiceControlMobile,GehihiVoiceControlMobile}{Debug,Release}` với `-PandroidAbis=...`.
4. Xác minh mỗi APK chỉ chứa đúng `lib/<abi>/libandroid_bridge_{gewibu_voice_control_mobile|gehihi_voice_control_mobile}.so` tương ứng và **mọi file `.so` bên trong APK** (kể cả `libjnidispatch.so` từ JNA `5.17.0@aar`) đạt alignment `>= 0x4000` (16KB page-size cho Android 15+ / Google Play).
5. Kiểm tra chữ ký APK bằng `apksigner` (nếu có trong `ANDROID_HOME/build-tools`).

## Kiểm chứng cô lập APK & `.so`

```bash
# Kiểm tra APK debug (mặc định ABI arm64-v8a)
bash scripts/verify-artifact-isolation.sh --skip-desktop

# Kiểm tra APK release (cả hai ABI nếu thêm --all-abis)
bash scripts/verify-artifact-isolation.sh --release --skip-desktop
```

## Kiến trúc cầu nối UniFFI & Gradle multi-flavor

- **`platforms/android-bridge-core`**: Lõi dùng chung không chứa `uniffi` hay nhận diện biến thể (`ffi_common.rs`, `host.rs`, `ports.rs`, `runtime.rs` dùng `session-runtime::LiveVoiceSession` + `PlatformPromptProfile::android()`, `jni_init.rs` giữ đúng 1 hàm JNI mỏng `nativeInitAndroidContext` cho `ndk_context`/`tracing-android`, cùng `llm_grounding.rs`, `device_control.rs`, `ui_tree_first.rs`, `android_click_screen.rs` và bin `uniffi-bindgen` sau feature `bindgen-cli`).
- **`platforms/android-bridge-gewibu-voice-control-mobile`**: Gắn `variant-gewibu-voice-control`, bật `session-runtime/voice-fx`, `avatar-core`, `avatar-wgpu`, `playback-reference` và `agent-tools/avatar` (`set_avatar_state`), export UniFFI `libandroid_bridge_gewibu_voice_control_mobile.so` (kèm `AndroidVoiceFxConfig`) và cầu nối native `AvatarNativeBridge`.
- **`platforms/android-bridge-gehihi-voice-control-mobile`**: Gắn `variant-gehihi-voice-control`, **không** bật `voice-fx` hay bất kỳ `avatar-*` nào, export UniFFI `libandroid_bridge_gehihi_voice_control_mobile.so` (chỉ dạng pill).
- **`apps/android/uniffi-bindings-gewibu-voice-control-mobile`** & **`apps/android/uniffi-bindings-gehihi-voice-control-mobile`**: Hai Gradle library module độc lập chứa Kotlin binding sinh tự động + `net.java.dev.jna:jna:5.17.0@aar`.
- **`apps/android/app`**:
  - `namespace = "com.gehihi.android"` dùng chung cho mã nguồn Kotlin/resources nền tảng dưới `src/main/`.
  - `productFlavors` đặt `applicationId` riêng cho từng biến thể (`com.gewibuvoicecontrolmobile.android` vs `com.gehihivoicecontrolmobile.android`) và nối dependency cô lập (`"gewibuVoiceControlMobileImplementation"(project(":uniffi-bindings-gewibu-voice-control-mobile"))`, `"gehihiVoiceControlMobileImplementation"(project(":uniffi-bindings-gehihi-voice-control-mobile"))`).
  - Mã nguồn, layout và strings riêng đặt tại `src/gewibuVoiceControlMobile/` và `src/gehihiVoiceControlMobile/` (bao gồm `gewibu_voice_control_mobile_{config|agent}`, `gehihi_voice_control_mobile_{config|agent}`, và các trường Voice FX / `FloatingAvatarOverlay` / `AvatarStorageManager` chỉ tồn tại ở `src/gewibuVoiceControlMobile/`).
  - Giữ nguyên kiểm tra nghiêm ngặt `allWarningsAsErrors = true` và `lint.warningsAsErrors = true`.

## Cài đặt sideload qua `adb`

```bash
adb install -r apps/android/app/build/outputs/apk/gewibuVoiceControlMobile/debug/app-gewibuVoiceControlMobile-debug.apk
adb install -r apps/android/app/build/outputs/apk/gehihiVoiceControlMobile/debug/app-gehihiVoiceControlMobile-debug.apk
```

## Cấu hình & 5 quyền cần cấp

Nhấn biểu tượng bánh răng (**⚙**) trên màn hình chính để mở **Cài đặt** (`SettingsActivity`), cấu hình Gemini Live, Tavily Search, **LLM Grounding** cho định vị tọa độ màn hình (`platforms/android-bridge-core/src/llm_grounding.rs`, `AndroidGroundingConfig`), tùy chọn chung **`allowAiToSeeOverlay`** (mặc định tắt: ẩn overlay nổi khi tool chụp màn hình) và các nhóm công cụ. Riêng flavor **`gewibuVoiceControlMobile`** có thêm mục **Hiệu ứng giọng nói (Voice FX)** và **Nhân vật 3D (Avatar)**.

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
  - Tùy chọn: **`Base URL`** (mặc định `https://generativelanguage.googleapis.com`), **`Timeout ms`** (mặc định `20000`).

Cả hai provider đều dùng chung **universal JSON coordinate prompt chuẩn hóa `0..=1000`**. Điều khiển giao diện vẫn theo nguyên tắc **UI-tree-first** (`inspect_ui` / `click_node` là chính) và chỉ gọi LLM Grounding làm fallback trực quan qua `click_screen` / `drag_screen` khi cần — không tải model cục bộ hay suy luận trên thiết bị.

Cấp đủ 5 quyền:
1. **Microphone (`RECORD_AUDIO`)**
2. **Thông báo (`POST_NOTIFICATIONS`, Android 13+)**
3. **Hiển thị trên ứng dụng khác (`SYSTEM_ALERT_WINDOW`)**
4. **Sửa đổi cài đặt hệ thống (`WRITE_SETTINGS`)**
5. **Dịch vụ trợ năng (`AccessibilityService`)** — trên Android 13+ với APK sideload, cần bật **"Cho phép cài đặt bị hạn chế" (Allow restricted settings)** trong Thông tin ứng dụng trước.
