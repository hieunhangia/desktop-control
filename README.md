# device-control

Trợ lý giọng nói và điều khiển màn hình tiếng Việt viết bằng **Rust (edition 2024, resolver 3)** + **Android Gradle multi-flavor**, hỗ trợ cả **Gemini 4 Live** (thoại hai chiều, chia sẻ màn hình ~1 FPS, khử tiếng vọng thuần Rust) lẫn biến thể **Prompt Control** (HTTP request-response thuần văn bản, không micro/âm thanh).

## Điểm nổi bật dùng chung

- **Thoại 2 chiều & chia sẻ màn hình (`gewibu-voice-control-*`, `gehihi-voice-control-*`):** Giao tiếp giọng nói độ trễ thấp với Gemini 4 Live (barge-in, chào mở đầu theo khung giờ) cùng chia sẻ màn hình ~1 FPS trên native Wayland, Windows và Android.
- **Điều khiển bằng câu lệnh văn bản (`prompt-control-desktop`, `prompt-control-mobile`):** Vòng lặp HTTP request-response kiểu **Agent-S3** (Worker LLM + Reflection LLM tùy chọn, kỷ luật 1 hành động mỗi lượt với kết thúc tường minh `finish_task` / `fail_task`, đánh dấu mũi tên/tâm thao tác trực quan trên ảnh Reflection, tỉa gọn ngữ cảnh UI cũ, `PostActionFrameSpec::HIGH_DETAIL` `1280px / q85`, *Trajectory Image Windowing* + `save_note`), không mở luồng thoại realtime và không dùng micro.
- **Độ tin cậy & nhập liệu dùng chung (`voice-control` & `prompt-control`):** Retry/backoff HTTP lỗi tạm thời (`http-client`), xác minh sau thao tác 2 giai đoạn (`agent-tools`: `450 ms` + `550 ms`), `type_text` nguyên tử (`target`/`overwrite`/`submit`), `hold_keys` trên Desktop cho `click_screen`/`drag_screen`/`press_hotkey` (giải phóng RAII LIFO), giới hạn timeout thực thi từng tool (`agent-core` / `live-session` / `prompt-agent`), **`llm-client` thống nhất 3 nhà cung cấp** (`openai-compatible`, `google-ai-studio`, `gemini-platform-express`), và mã hóa API key Android bằng **`AndroidKeyStore` AES-256-GCM**.
- **Âm thanh thuần Rust (chỉ nhánh `voice-control`):** Khử tiếng vọng WebRTC AEC3 / NS / AGC2 (`sonora`) + `cpal` + `EchoGuard`.
- **Kiến trúc 3 tầng & cô lập biến thể:** `crates/` → `platforms/` → `apps/`, tách rõ persona qua `crates/variant-gewibu-voice-control` / `crates/variant-gehihi-voice-control`, tách lõi không thoại (`agent-core`, `llm-client`, `prompt-agent`, `desktop-platform`, `android-device-core`) và tính năng tùy chọn bằng Cargo features (`avatar`, `voice-fx`, `playback-reference`, `cursor-tracking`).
- **Ứng dụng Android (API 30+ / Android 11+):** 3 flavor độc lập (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile`, `promptControlMobile`), code thoại tách riêng tại `src/voiceControl/`, điều khiển thiết bị qua `AccessibilityService` (`android-device-core` UI-tree-first + fallback `llm-client` grounding), cầu nối **UniFFI 0.32** tách riêng (`android-bridge-{core,gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}` + `:uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}`), căn chỉnh trang nhớ 16KB cho Android 15+.

## Khởi động nhanh

1. Cài đặt thư viện hệ thống theo hướng dẫn tại [Cài đặt, Phát triển & Build](docs/setup-and-build.md).
2. Sao chép file mẫu `.env` tương ứng theo biến thể và điền khóa API (`GEMINI_API_KEY` cho nhánh `voice-control`, hoặc `PROMPT_LLM_*` cho `prompt-control-desktop`):
   ```bash
   cp .env.gewibu-voice-control-desktop.example .env
   cp .env.gehihi-voice-control-desktop.example .env
   cp .env.prompt-control-desktop.example .env
   ```
3. *(Riêng `gewibu-voice-control-desktop`)* Đặt model `.vrm` / PMX vào `avatars/` và tối thiểu `idle.vrma` vào `avatars/animations/` (xem [Nhân vật 3D & Hoạt ảnh](docs/avatar-and-animation.md)).
4. Chạy Desktop theo biến thể:
   ```bash
   cargo run -p gewibu-voice-control-desktop
   cargo run -p gehihi-voice-control-desktop
   cargo run -p prompt-control-desktop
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
| **Tính năng** | Thoại 2 chiều, điều khiển bằng câu lệnh văn bản (`prompt-control`), lớp phủ UI, plugin tools, so sánh 3 biến thể | [docs/features.md](docs/features.md) |
| **Kiến trúc & Plugin** | Workspace 3 tầng (30 crates), cô lập feature/variant, `prompt-agent`, UniFFI multi-flavor & hướng dẫn thêm Tool | [docs/architecture.md](docs/architecture.md) |
| **Cài đặt & Build** | Yêu cầu hệ thống, `build-desktop.sh`, cross-compile `.exe`, `check-all.sh` & `verify-artifact-isolation.sh` | [docs/setup-and-build.md](docs/setup-and-build.md) |
| **Android & Build APK** | Multi-flavor `gewibuVoiceControlMobile`/`gehihiVoiceControlMobile`/`promptControlMobile`, `src/voiceControl/`, UniFFI 0.32, 16KB alignment & quyền | [docs/android.md](docs/android.md) |
| **Cấu hình `.env`** | Biến môi trường dùng chung, riêng `gewibu-voice-control-desktop` (`Voice FX`, Avatar/VRM), và riêng `prompt-control-desktop` (`PROMPT_LLM_*`, `REFLECTION_LLM_*`, `GROUNDING_LLM_*`) | [docs/configuration.md](docs/configuration.md) |
| **Nhân vật 3D & VRMA** | *(Chỉ `gewibu-voice-control-desktop`)* Định dạng VRM/PMX, `idle.vrma`, kiến trúc 2 tầng & tối ưu | [docs/avatar-and-animation.md](docs/avatar-and-animation.md) |
| **Vận hành & Sự cố** | Wayland `restore_token`, chế độ cửa sổ, GPU/SSAA, signing & lỗi thường gặp | [docs/troubleshooting.md](docs/troubleshooting.md) |
