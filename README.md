# gehihi (`gewibu voice desktop control` & `gehihi voice desktop control`)

Trợ lý giọng nói và điều khiển màn hình tiếng Việt viết bằng **Rust (edition 2024, resolver 3)** + **Android Gradle multi-flavor**, kết nối trực tiếp với **Gemini 4 Live** (`BidiGenerateContent`) qua giọng nói hai chiều, chia sẻ màn hình ~1 FPS và khử tiếng vọng thuần Rust.

Từ **một nhánh `main` duy nhất**, repository đóng gói **2 biến thể sản phẩm cô lập hoàn toàn** (không rò rỉ code, dependency, resource hay chuỗi nhận diện chéo nhau):

| Biến thể | Định vị | Đặc điểm riêng | Desktop package | Android flavor / `applicationId` |
| :--- | :--- | :--- | :--- | :--- |
| **`gewibu voice desktop control`** (`gewibu-voice-desktop-control`) | Trợ lý anime hoạt bát (`em` / `senpai`, giọng mặc định `ja-jp-assistant-7`) | Nhân vật 3D **VRM/PMX + `.vrma`**, **Voice FX** anime, theo dõi con trỏ chuột, tool `set_avatar_state` | `apps/gewibu-voice-desktop-control` | `gewibuVoiceDesktopControl` / `com.gewibuvoicedesktopcontrol.android` |
| **`gehihi voice desktop control`** (`gehihi-voice-desktop-control`) | Trợ lý công việc trung lập (`tôi` / `bạn`, giọng mặc định `Aoede`) | Giao diện thanh công cụ gọn nhẹ, không kéo `avatar-core` / `avatar-wgpu` / `voice-fx` / `cursor-tracking` | `apps/gehihi-voice-desktop-control` | `gehihiVoiceDesktopControl` / `com.gehihivoicedesktopcontrol.android` |

## Điểm nổi bật dùng chung

- **Thoại 2 chiều & chia sẻ màn hình:** Giao tiếp giọng nói độ trễ thấp với Gemini 4 Live (barge-in, chào mở đầu theo khung giờ) cùng chia sẻ màn hình ~1 FPS trên native Wayland, Windows và Android.
- **Âm thanh thuần Rust:** Khử tiếng vọng WebRTC AEC3 / NS / AGC2 (`sonora`) + `cpal` + `EchoGuard`.
- **Kiến trúc 3 tầng & cô lập biến thể:** `crates/` → `platforms/` → `apps/`, tách rõ persona qua `crates/variant-gewibu-voice-desktop-control` / `crates/variant-gehihi-voice-desktop-control` và tính năng tùy chọn bằng Cargo features (`avatar`, `voice-fx`, `playback-reference`, `cursor-tracking`).
- **Ứng dụng Android (API 30+ / Android 11+):** Floating pill overlay, điều khiển thiết bị qua `AccessibilityService` (`device_control` UI-tree-first + fallback VLM API tương thích OpenAI qua `vlm-client`), cầu nối **UniFFI 0.32** tách riêng (`android-bridge-{core,gewibu-voice-desktop-control,gehihi-voice-desktop-control}` + `:uniffi-bindings-{gewibu-voice-desktop-control,gehihi-voice-desktop-control}`), căn chỉnh trang nhớ 16KB cho Android 15+.

## Khởi động nhanh

1. Cài đặt thư viện hệ thống theo hướng dẫn tại [Cài đặt, Phát triển & Build](docs/setup-and-build.md).
2. Tạo file cấu hình và điền `GEMINI_API_KEY` (tùy chọn đặt `GEMINI_VOICE`):
   ```bash
   cp .env.example .env
   ```
3. *(Riêng `gewibu-voice-desktop-control`)* Đặt model `.vrm` / PMX vào `avatars/` và tối thiểu `idle.vrma` vào `avatars/animations/` (xem [Nhân vật 3D & Hoạt ảnh](docs/avatar-and-animation.md)).
4. Chạy Desktop theo biến thể:
   ```bash
   cargo run -p gewibu-voice-desktop-control
   cargo run -p gehihi-voice-desktop-control
   ```
5. Build Desktop / Android / kiểm tra chất lượng & cô lập artifact:
   ```bash
   bash scripts/build-desktop.sh --variant all --target linux
   bash scripts/build-android-apk.sh --variant all
   bash scripts/check-all.sh
   bash scripts/verify-artifact-isolation.sh
   ```

## Tài liệu chi tiết

| Chủ đề | Nội dung | Tài liệu |
| :--- | :--- | :--- |
| **Tính năng** | Thoại 2 chiều, chia sẻ màn hình, lớp phủ UI, plugin tools, điểm khác biệt `gewibu-voice-desktop-control` vs `gehihi-voice-desktop-control` | [docs/features.md](docs/features.md) |
| **Kiến trúc & Plugin** | Workspace 3 tầng (20 crates), cô lập feature/variant, UniFFI multi-flavor & hướng dẫn thêm Tool | [docs/architecture.md](docs/architecture.md) |
| **Cài đặt & Build** | Yêu cầu hệ thống, `build-desktop.sh`, cross-compile `.exe`, `check-all.sh` & `verify-artifact-isolation.sh` | [docs/setup-and-build.md](docs/setup-and-build.md) |
| **Android & Build APK** | Multi-flavor `gewibuVoiceDesktopControl`/`gehihiVoiceDesktopControl`, `android-bridge-{core,gewibu-voice-desktop-control,gehihi-voice-desktop-control}`, UniFFI 0.32, 16KB alignment & 5 quyền | [docs/android.md](docs/android.md) |
| **Cấu hình `.env`** | Biến môi trường dùng chung vs riêng `gewibu-voice-desktop-control` (`Voice FX`, Avatar/VRM) | [docs/configuration.md](docs/configuration.md) |
| **Nhân vật 3D & VRMA** | *(Chỉ `gewibu-voice-desktop-control`)* Định dạng VRM/PMX, `idle.vrma`, kiến trúc 2 tầng & tối ưu | [docs/avatar-and-animation.md](docs/avatar-and-animation.md) |
| **Vận hành & Sự cố** | Wayland `restore_token`, chế độ cửa sổ, GPU/SSAA, signing & lỗi thường gặp | [docs/troubleshooting.md](docs/troubleshooting.md) |
