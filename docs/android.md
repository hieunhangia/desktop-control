# Hướng dẫn Build & Sử dụng Android (`gewibuVoiceDesktopControl` & `gehihiVoiceDesktopControl`)

Ứng dụng Android (`apps/android`) dùng một dự án Gradle đa flavor (**`gewibuVoiceDesktopControl`** và **`gehihiVoiceDesktopControl`**) trên nhánh `main` duy nhất, kết nối với lõi Rust qua **UniFFI 0.32** bằng các crate cầu nối tách biệt (`platforms/android-bridge-core`, `platforms/android-bridge-gewibu-voice-desktop-control`, `platforms/android-bridge-gehihi-voice-desktop-control`) và 2 Gradle binding module riêng (`:uniffi-bindings-gewibu-voice-desktop-control`, `:uniffi-bindings-gehihi-voice-desktop-control`).

| Flavor | `applicationId` | Nhãn ứng dụng | Native library | Binding module | Tính năng riêng |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`gewibuVoiceDesktopControl`** | `com.gewibuvoicedesktopcontrol.android` | `gewibu voice desktop control` | `libandroid_bridge_gewibu_voice_desktop_control.so` | `:uniffi-bindings-gewibu-voice-desktop-control` | Persona anime (`ja-jp-assistant-7`), **Voice FX** (`session-runtime/voice-fx`) |
| **`gehihiVoiceDesktopControl`** | `com.gehihivoicedesktopcontrol.android` | `gehihi voice desktop control` | `libandroid_bridge_gehihi_voice_desktop_control.so` | `:uniffi-bindings-gehihi-voice-desktop-control` | Persona trung lập (`Aoede`), không có Voice FX |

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
bash scripts/build-android-apk.sh --variant gewibu-voice-desktop-control
bash scripts/build-android-apk.sh --variant gehihi-voice-desktop-control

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
bash scripts/build-android-rust.sh --variant gehihi-voice-desktop-control --release --all-abis
```

Đầu ra APK:
- **gewibu voice desktop control Debug / Release:**
  - `apps/android/app/build/outputs/apk/gewibuVoiceDesktopControl/debug/app-gewibuVoiceDesktopControl-debug.apk`
  - `apps/android/app/build/outputs/apk/gewibuVoiceDesktopControl/release/app-gewibuVoiceDesktopControl-release.apk`
- **gehihi voice desktop control Debug / Release:**
  - `apps/android/app/build/outputs/apk/gehihiVoiceDesktopControl/debug/app-gehihiVoiceDesktopControl-debug.apk`
  - `apps/android/app/build/outputs/apk/gehihiVoiceDesktopControl/release/app-gehihiVoiceDesktopControl-release.apk`

> **Lưu ý ký số:** Hiện tại `assemble{GewibuVoiceDesktopControl,GehihiVoiceDesktopControl}Release` / `bash scripts/build-android-apk.sh --release` mặc định ký bằng debug keystore cục bộ (và xác minh bằng `apksigner`) để cài sideload nhanh qua `adb install`; bắt buộc cấu hình release keystore riêng trong `signingConfigs` trước khi phát hành công khai lên store.

Script `build-android-apk.sh` tự động:
1. Gọi `scripts/build-android-rust.sh` để build riêng từng crate `android-bridge-gewibu-voice-desktop-control` / `android-bridge-gehihi-voice-desktop-control` bằng lệnh `cargo-ndk` độc lập (tránh feature unification), kiểm tra căn chỉnh 16KB bằng `llvm-readelf`, và sinh code Kotlin type-safe bằng `cargo run --locked -p android-bridge-core --features bindgen-cli --bin uniffi-bindgen` vào `apps/android/uniffi-bindings-{gewibu-voice-desktop-control,gehihi-voice-desktop-control}/src/main/java/`.
2. Chặn mọi file `.so` legacy dưới `apps/android/app/src/main/jniLibs/` hoặc `.so` chéo flavor dưới `src/{gewibuVoiceDesktopControl,gehihiVoiceDesktopControl}/jniLibs/`.
3. Chạy Gradle `test{GewibuVoiceDesktopControl,GehihiVoiceDesktopControl}DebugUnitTest`, `lint{GewibuVoiceDesktopControl,GehihiVoiceDesktopControl}{Debug,Release}` và `assemble{GewibuVoiceDesktopControl,GehihiVoiceDesktopControl}{Debug,Release}` với `-PandroidAbis=...`.
4. Xác minh mỗi APK chỉ chứa đúng `lib/<abi>/libandroid_bridge_{gewibu_voice_desktop_control|gehihi_voice_desktop_control}.so` tương ứng và **mọi file `.so` bên trong APK** (kể cả `libjnidispatch.so` từ JNA `5.17.0@aar`) đạt alignment `>= 0x4000` (16KB page-size cho Android 15+ / Google Play).
5. Kiểm tra chữ ký APK bằng `apksigner` (nếu có trong `ANDROID_HOME/build-tools`).

## Kiểm chứng cô lập APK & `.so`

```bash
# Kiểm tra APK debug (mặc định ABI arm64-v8a)
bash scripts/verify-artifact-isolation.sh --skip-desktop

# Kiểm tra APK release (cả hai ABI nếu thêm --all-abis)
bash scripts/verify-artifact-isolation.sh --release --skip-desktop
```

## Kiến trúc cầu nối UniFFI & Gradle multi-flavor

- **`platforms/android-bridge-core`**: Lõi dùng chung không chứa `uniffi` hay nhận diện biến thể (`ffi_common.rs`, `host.rs`, `ports.rs`, `runtime.rs` dùng `session-runtime::LiveVoiceSession` + `PlatformPromptProfile::android()`, `jni_init.rs` giữ đúng 1 hàm JNI mỏng `nativeInitAndroidContext` cho `ndk_context`/`tracing-android`, cùng `device_control.rs`, `ui_tree_first.rs`, `android_click_screen.rs` và bin `uniffi-bindgen` sau feature `bindgen-cli`).
- **`platforms/android-bridge-gewibu-voice-desktop-control`**: Gắn `variant-gewibu-voice-desktop-control`, bật `session-runtime/voice-fx`, export UniFFI `libandroid_bridge_gewibu_voice_desktop_control.so` (kèm `AndroidVoiceFxConfig`).
- **`platforms/android-bridge-gehihi-voice-desktop-control`**: Gắn `variant-gehihi-voice-desktop-control`, **không** bật `voice-fx`, export UniFFI `libandroid_bridge_gehihi_voice_desktop_control.so`.
- **`apps/android/uniffi-bindings-gewibu-voice-desktop-control`** & **`apps/android/uniffi-bindings-gehihi-voice-desktop-control`**: Hai Gradle library module độc lập chứa Kotlin binding sinh tự động + `net.java.dev.jna:jna:5.17.0@aar`.
- **`apps/android/app`**:
  - `namespace = "com.gehihi.android"` dùng chung cho mã nguồn Kotlin/resources nền tảng dưới `src/main/`.
  - `productFlavors` đặt `applicationId` riêng cho từng biến thể (`com.gewibuvoicedesktopcontrol.android` vs `com.gehihivoicedesktopcontrol.android`) và nối dependency cô lập (`"gewibuVoiceDesktopControlImplementation"(project(":uniffi-bindings-gewibu-voice-desktop-control"))`, `"gehihiVoiceDesktopControlImplementation"(project(":uniffi-bindings-gehihi-voice-desktop-control"))`).
  - Mã nguồn, layout và strings riêng đặt tại `src/gewibuVoiceDesktopControl/` và `src/gehihiVoiceDesktopControl/` (bao gồm `gewibu_voice_desktop_control_{config|agent}`, `gehihi_voice_desktop_control_{config|agent}`, và các trường Voice FX chỉ tồn tại ở `src/gewibuVoiceDesktopControl/`).
  - Giữ nguyên kiểm tra nghiêm ngặt `allWarningsAsErrors = true` và `lint.warningsAsErrors = true`.

## Cài đặt sideload qua `adb`

```bash
adb install -r apps/android/app/build/outputs/apk/gewibuVoiceDesktopControl/debug/app-gewibuVoiceDesktopControl-debug.apk
adb install -r apps/android/app/build/outputs/apk/gehihiVoiceDesktopControl/debug/app-gehihiVoiceDesktopControl-debug.apk
```

## Cấu hình & 5 quyền cần cấp

Nhấn biểu tượng bánh răng (**⚙**) trên màn hình chính để mở **Cài đặt** (`SettingsActivity`), cấu hình Gemini Live, Tavily Search, **VLM API** tương thích OpenAI (`crates/vlm-client`: `Profile` `off` / `lfm3-vl` / `holo3.1`, `Base URL`, tùy chọn `Model`, `API Key`, `Timeout ms`) và các nhóm công cụ. Riêng flavor **`gewibuVoiceDesktopControl`** có thêm mục **Hiệu ứng giọng nói (Voice FX)**.

Android dùng cùng luồng HTTP VLM API như Desktop: điều khiển giao diện luôn ưu tiên UI tree của `AccessibilityService` và chỉ gọi VLM API làm fallback trực quan khi được cấu hình — không tải model cục bộ hay suy luận trên thiết bị.

Cấp đủ 5 quyền:
1. **Microphone (`RECORD_AUDIO`)**
2. **Thông báo (`POST_NOTIFICATIONS`, Android 13+)**
3. **Hiển thị trên ứng dụng khác (`SYSTEM_ALERT_WINDOW`)**
4. **Sửa đổi cài đặt hệ thống (`WRITE_SETTINGS`)**
5. **Dịch vụ trợ năng (`AccessibilityService`)** — trên Android 13+ với APK sideload, cần bật **"Cho phép cài đặt bị hạn chế" (Allow restricted settings)** trong Thông tin ứng dụng trước.
