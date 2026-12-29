# Cài đặt, Phát triển & Build Release

## 1. Yêu cầu hệ thống

### Linux (Ubuntu/Debian, Arch/CachyOS, Fedora)

Cần cài đặt Rust toolchain cùng các thư viện phát triển cho PipeWire, ALSA, D-Bus, Wayland và bộ công cụ `clang` / `lld` / `llvm` (phục vụ `pipewire-sys`/`bindgen`, `sonora` và cross-compile Windows):

- **Ubuntu / Debian:**
  ```bash
  sudo apt update && sudo apt install -y \
    build-essential pkg-config clang libclang-dev lld llvm \
    libasound2-dev libpipewire-0.3-dev libdbus-1-dev \
    libwayland-dev libxkbcommon-dev
  ```
- **Arch / CachyOS:**
  ```bash
  sudo pacman -S --needed base-devel pkgconf clang lld llvm \
    pipewire alsa-lib dbus wayland libxkbcommon
  ```
- **Fedora:**
  ```bash
  sudo dnf install -y gcc gcc-c++ pkgconf-pkg-config clang clang-devel lld llvm \
    alsa-lib-devel pipewire-devel dbus-devel wayland-devel libxkbcommon-devel
  ```

### Windows (nếu build trực tiếp trên Windows)

- Cài đặt **Rust** (`rustup`) với toolchain `x86_64-pc-windows-msvc`.
- Cài đặt **Visual Studio Build Tools** (chọn workload *Desktop development with C++* và Windows SDK).

---

## 2. Chạy phát triển & Kiểm thử

```bash
# Sao chép file mẫu .env tương ứng theo biến thể cần chạy:
cp .env.gewibu-voice-control-desktop.example .env
cp .env.gehihi-voice-control-desktop.example .env
cp .env.prompt-control-desktop.example .env

# Chạy biến thể gewibu voice control desktop (cần avatars/animations/idle.vrma nếu dùng model 3D)
cargo run -p gewibu-voice-control-desktop

# Chạy biến thể gehihi voice control desktop (thanh công cụ gọn nhẹ, không cần avatars/)
cargo run -p gehihi-voice-control-desktop

# Chạy biến thể prompt control desktop (văn bản HTTP request-response, không cần mic/audio)
cargo run -p prompt-control-desktop
```

Chạy kiểm tra đầy đủ trên toàn bộ **30 crates** của Cargo workspace 3 tầng (`crates/`, `platforms/`, `apps/`):

```bash
# Full check suite: isolation (--tree-only), feature-off, per-variant clippy/test,
# workspace clippy/test, Windows cross-check, Android Gradle unit tests & lint
bash scripts/check-all.sh

# Tùy chọn bỏ qua Windows hoặc Android khi không cần:
bash scripts/check-all.sh --skip-windows
bash scripts/check-all.sh --skip-android
```

Kiểm chứng cô lập artifact (Cargo dep-tree, source-tree, Desktop binaries, Android APKs/`.so`):

```bash
# Kiểm tra nhanh không cần build binary/APK (tích hợp sẵn ở Stage 1 của check-all.sh)
bash scripts/verify-artifact-isolation.sh --tree-only

# Quét sâu artifact debug (Desktop Linux + Android APKs)
bash scripts/verify-artifact-isolation.sh

# Quét sâu artifact release (Desktop Linux + Android APKs)
bash scripts/verify-artifact-isolation.sh --release

# Quét thêm file .exe Windows đã cross-compile
bash scripts/verify-artifact-isolation.sh --release --include-windows
```

---

## 3. Build Desktop qua `scripts/build-desktop.sh`

`Cargo.toml` đã cấu hình sẵn `[profile.release]` (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`). Script `scripts/build-desktop.sh` luôn gọi `cargo build --locked -p {gewibu-voice-control-desktop|gehihi-voice-control-desktop|prompt-control-desktop}` riêng rẽ để ngăn Cargo feature unification.

### Cho Linux

```bash
# Debug cả ba biến thể
bash scripts/build-desktop.sh --variant all --target linux

# Release cả ba biến thể (hoặc chọn riêng từng biến thể với --variant)
bash scripts/build-desktop.sh --variant all --target linux --release
```

- File đầu ra:
  - `target/{debug,release}/gewibu-voice-control-desktop`
  - `target/{debug,release}/gehihi-voice-control-desktop`
  - `target/{debug,release}/prompt-control-desktop`
- **Cách chạy:** `dotenvy::dotenv()` tìm tệp `.env` từ thư mục làm việc hiện tại và các thư mục cha (không tự động tìm theo thư mục chứa tệp thực thi), nên hãy chạy từ thư mục chứa `.env`.
- **Lưu ý:** Bản binary Linux vẫn liên kết động với các thư viện hệ thống chuẩn có sẵn trên desktop Linux như `pipewire`, `alsa`, `wayland`, `glibc`.

### Cross-compile từ Linux sang Windows (1 file `.exe` độc lập)

Tạo file `.exe` liên kết tĩnh CRT (`-C target-feature=+crt-static`, không cần VC++ Redistributable), tự động ẩn cửa sổ console đen ở bản release.

1. **Cài đặt 1 lần trên Linux** (đã cài `clang`, `lld`, `llvm` ở mục Yêu cầu hệ thống):
   ```bash
   rustup target add x86_64-pc-windows-msvc
   cargo install --locked cargo-xwin
   ```
2. **Build qua script:**
   ```bash
   bash scripts/build-desktop.sh --variant all --target windows --release
   # Hoặc build cả Linux + Windows cùng lúc:
   bash scripts/build-desktop.sh --variant all --target all --release
   ```
3. **File đầu ra:**
   - `target/x86_64-pc-windows-msvc/release/gewibu-voice-control-desktop.exe`
   - `target/x86_64-pc-windows-msvc/release/gehihi-voice-control-desktop.exe`
   - `target/x86_64-pc-windows-msvc/release/prompt-control-desktop.exe`

---

## 4. Build Android APK (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile` & `promptControlMobile`)

Yêu cầu môi trường: **JDK 17**, **Android SDK 37**, **Android NDK `30.0.16248370`**, **`cargo-ndk`** (`cargo install cargo-ndk`) và Rust target `aarch64-linux-android` (thêm `x86_64-linux-android` nếu build cho emulator).

```bash
# Build APK Debug cả ba flavor (mặc định ABI arm64-v8a)
bash scripts/build-android-apk.sh --variant all

# Build APK Release cả ba flavor
bash scripts/build-android-apk.sh --variant all --release

# Build riêng từng flavor
bash scripts/build-android-apk.sh --variant gewibu-voice-control-mobile --release
bash scripts/build-android-apk.sh --variant gehihi-voice-control-mobile --release
bash scripts/build-android-apk.sh --variant prompt-control-mobile --release

# Build kèm ABI x86_64 cho máy ảo emulator
bash scripts/build-android-apk.sh --variant all --all-abis

# Build lại nhanh phần Kotlin/Gradle (bỏ qua compile Rust)
bash scripts/build-android-apk.sh --variant all --skip-rust

# Bỏ qua Gradle unit test / lint để build nhanh
bash scripts/build-android-apk.sh --variant all --skip-checks
```

- **File đầu ra:**
  - `apps/android/app/build/outputs/apk/gewibuVoiceControlMobile/{debug,release}/app-gewibuVoiceControlMobile-{debug,release}.apk`
  - `apps/android/app/build/outputs/apk/gehihiVoiceControlMobile/{debug,release}/app-gehihiVoiceControlMobile-{debug,release}.apk`
  - `apps/android/app/build/outputs/apk/promptControlMobile/{debug,release}/app-promptControlMobile-{debug,release}.apk`
- Xem hướng dẫn chi tiết về kiến trúc multi-flavor, `src/voiceControl/`, **UniFFI 0.32**, `android-bridge-{core,gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}`, kiểm tra căn chỉnh 16KB và quyền Android tại [docs/android.md](android.md).
