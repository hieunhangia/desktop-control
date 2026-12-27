# Cấu hình `.env` & Voice FX

Sao chép `.env.example` thành `.env` và điền thông tin phù hợp:

```bash
cp .env.example .env
```

## 1. Biến môi trường dùng chung (`gewibu-voice-control-desktop` & `gehihi-voice-control-desktop`)

Áp dụng cho cả `apps/gewibu-voice-control-desktop/src/config.rs` và `apps/gehihi-voice-control-desktop/src/config.rs` (cùng `ui/shell/`, `ui/hud/`, `ui/gpu.rs`, `main.rs`):

| Biến | Bắt buộc | Mặc định | Mô tả |
| :--- | :---: | :--- | :--- |
| `GEMINI_API_KEY` | Có | — | API key Google Gemini. |
| `GEMINI_VOICE` | Không | `ja-jp-assistant-7` (`gewibu-voice-control-desktop`) / `Aoede` (`gehihi-voice-control-desktop`) | Tên giọng đọc (để trống sẽ tự dùng giá trị mặc định trong `crates/variant-{gewibu-voice-control,gehihi-voice-control}`). |
| `GEMINI_THINKING_LEVEL` | Không | *(trống)* | Mức độ suy luận: `minimal`, `low`, `medium`, hoặc `high`. |
| `GEMINI_MEDIA_RESOLUTION` | Không | `medium` | Độ phân giải media gửi lên Gemini Live (`low`, `medium`, `high`, hoặc `auto` để bỏ qua `mediaResolution` trong `setup`). Ánh xạ sang ngân sách token thị giác; ảnh chụp màn hình phía client luôn thu phóng tối đa `768 px`. |
| `TAVILY_API_KEY` | Không | *(trống)* | API key Tavily; khi cấu hình sẽ tự động kích hoạt tool `web_search`. |
| `TAVILY_API_URL` | Không | `https://api.tavily.com/search` | Endpoint của Tavily Search API. |
| `VLM_PROFILE` | Tùy chọn* | *(trống)* | *(Chỉ Desktop)* Hồ sơ grounding VLM: `lfm3-vl` hoặc `holo3.1`. Bắt buộc nếu bất kỳ biến `VLM_*` nào được đặt; cần thiết để kích hoạt `click_screen` và `drag_screen` trên Desktop. |
| `VLM_BASE_URL` | Tùy chọn* | *(trống)* | *(Chỉ Desktop)* Endpoint OpenAI-compatible của server VLM (ví dụ `http://127.0.0.1:8080/v1`). Bắt buộc nếu bất kỳ biến `VLM_*` nào được đặt; cần thiết để kích hoạt `click_screen` và `drag_screen` trên Desktop. |
| `VLM_MODEL` | Không | *(theo profile)* | *(Chỉ Desktop)* Ghi đè tên model gửi tới endpoint VLM. |
| `VLM_API_KEY` | Không | *(trống)* | *(Chỉ Desktop)* API key tùy chọn cho endpoint VLM (không fallback về `GEMINI_API_KEY`). |
| `VLM_TIMEOUT_MS` | Không | `15000` | *(Chỉ Desktop)* Timeout gọi VLM theo mili-giây (số nguyên dương > 0). |
| `TOOL_WEB_SEARCH_ENABLED` | Không | `true` | Bật/tắt tool `web_search` (vẫn yêu cầu `TAVILY_API_KEY`). |
| `TOOL_TYPE_TEXT_ENABLED` | Không | `true` | Bật/tắt tool `type_text`. |
| `TOOL_PRESS_HOTKEY_ENABLED` | Không | `true` | Bật/tắt tool `press_hotkey`. |
| `TOOL_CLIPBOARD_ENABLED` | Không | `true` | Bật/tắt tool `clipboard`. |
| `TOOL_WAIT_ENABLED` | Không | `true` | Bật/tắt tool `wait`. |
| `TOOL_CLICK_SCREEN_ENABLED` | Không | `true` | Bật/tắt tool `click_screen` (vẫn yêu cầu `VLM_PROFILE` + `VLM_BASE_URL`). |
| `TOOL_SCROLL_SCREEN_ENABLED` | Không | `true` | Bật/tắt tool `scroll_screen`. |
| `TOOL_DRAG_SCREEN_ENABLED` | Không | `true` | Bật/tắt tool `drag_screen` (vẫn yêu cầu `VLM_PROFILE` + `VLM_BASE_URL`). |
| `TOOL_SYSTEM_CONTROL_ENABLED` | Không | `true` | Bật/tắt tool `system_control` (độ sáng, âm lượng, mute, media, trạng thái pin/hệ thống). |
| `AGENT_MAX_TOOL_CALLS_PER_TURN` | Không | `50` | Giới hạn cứng số lượt gọi tool cho mỗi tác vụ/lượt trả lời (`1..=500`), hoạt động cùng các cơ chế chống lặp và trì trệ tích hợp sẵn. |
| `GEHIHI_HIDE_FROM_CAPTURE` | Không | `false` | *(Chỉ Windows)* Ẩn cửa sổ/thanh công cụ trợ lý khỏi ảnh chụp màn hình, quay màn hình và chia sẻ màn hình (`true`/`false`). |
| `GEHIHI_CLICK_THROUGH` | Không | `true` | Bật/tắt chế độ cho phép chuột bấm xuyên qua vùng trong suốt bên ngoài các nút/thẻ HUD tương tác (`true`/`false`). |
| `GEHIHI_GPU_MODE` | Không | `auto` | Ưu tiên chọn adapter GPU trên `wgpu`: `auto` (ưu tiên GPU rời hoạt động tốt, fallback iGPU), `discrete` (`high`/`dedicated`), hoặc `integrated` (`low`/`igpu`). |
| `RUST_LOG` | Không | Release: `info`; Debug: `info` + `debug` cho các crate tương ứng của biến thể (`gewibu_voice_control_desktop` kèm `avatar_core`/`avatar_wgpu`; `gehihi_voice_control_desktop` không có avatar) | Bộ lọc mức log cho `tracing-subscriber` (`DEFAULT_LOG_FILTER` trong `apps/{gewibu-voice-control-desktop|gehihi-voice-control-desktop}/src/main.rs`). |

> **Lưu ý Android:** Các biến `VLM_PROFILE` (`lfm3-vl` / `holo3.1`) và `VLM_*` ở trên chỉ áp dụng cho **Desktop**. Ứng dụng Android cấu hình LLM coordinate grounding trực tiếp trong **Cài đặt** (`off` / `openai-compatible` / `google-ai-studio`, mặc định `Timeout ms` là `20000`) — xem chi tiết tại [docs/android.md](android.md).

## 2. Biến môi trường chỉ dành cho `gewibu-voice-control-desktop`

Các biến dưới đây **không tồn tại** và bị bỏ qua hoàn toàn trong `gehihi-voice-control-desktop` (do tính năng `avatar` và `voice-fx` không được biên dịch vào `gehihi-voice-control-desktop`):

| Biến | Bắt buộc | Mặc định | Mô tả |
| :--- | :---: | :--- | :--- |
| `TOOL_SET_AVATAR_STATE_ENABLED` | Không | `true` | Bật/tắt tool `set_avatar_state` điều khiển biểu cảm, cử chỉ và clip `.vrma`. |
| `GEHIHI_VRM_SSAA` | Không | *(thích ứng)* | Ghi đè siêu lấy mẫu offscreen cho VRM 3D (`1` hoặc `2`). Mặc định thích ứng tự động: `2×` SSAA khi cửa sổ nhỏ DPI thấp, `1×` sắc nét khi HiDPI `>= 1.5` hoặc kích thước cạnh `>= 900 px`. |
| `GEHIHI_VRM_ARM_CLEARANCE` | Không | `0.0` | Góc mở rộng vai ra ngoài cộng thêm theo độ (`0.0` .. `30.0`) lên lớp `.vrma` để hạn chế tay chạm vào váy xòe hoặc tay áo rộng trên một số model VRM. |
| `GEHIHI_AVATAR_DIR` | Không | `<app_dir>/avatars` | Thư mục chứa các model 3D (`.vrm`, thư mục model PMX hoặc gói `.zip` chứa PMX) và thư mục con `animations/` (`.vrma`); tự động tạo nếu chưa có. **Lưu ý:** Thư mục `animations/` bắt buộc phải có `idle.vrma`. |
| `GEHIHI_AVATAR_MODEL` | Tùy số lượng | *(trống)* | Tên model mặc định (tên file `.vrm`/`.zip`, tên thư mục PMX như `miku`, hoặc biến thể `pack/variant`; không hỗ trợ `.pmx` rời). Tự chọn nếu chỉ có 1 model; bắt buộc nếu có từ 2 model trở lên. |
| `GEHIHI_VOICE_FX_PRESET` | Không | `off` | Preset biến đổi giọng anime thời gian thực (`off`, `anime_soft`, `anime_cute`, `anime_bright`, `custom`). |
| `GEHIHI_VOICE_PITCH_SEMITONES` | Không | `0.0` | Dịch cao độ giọng theo nửa cung (`-12.0` .. `12.0`), không làm thay đổi tốc độ nói. |
| `GEHIHI_VOICE_FORMANT_BRIGHTNESS` | Không | `0.0` | Tăng/giảm độ sáng và độ trong trẻo của giọng (`-1.0` .. `1.0`). |
| `GEHIHI_VOICE_CHEST_CUT_DB` | Không | `0.0` | Cắt/tăng dải trầm giọng ngực ở ~180 Hz theo dB (`-12.0` .. `6.0`). |

## 3. Biến đổi giọng nói Anime thời gian thực (Voice FX — chỉ `gewibu-voice-control-desktop`)

Khi bật Cargo feature `voice-fx` (trong `gewibu-voice-control-desktop` và `android-bridge-gewibu-voice-control-mobile`), `crates/voice-audio/src/voice_fx.rs` tích hợp bộ xử lý DSP thuần Rust gồm **WSOLA pitch-shifting** (giữ nguyên tốc độ nói 1:1), **Catmull-Rom cubic resampling**, **RBJ Biquad EQ 3 băng tần**, và **soft limiter** ngay trên luồng phát 24 kHz (tương thích hoàn toàn với AEC3 và lip-sync).

- **Bật nhanh bằng preset trong `.env`:**
  - `GEHIHI_VOICE_FX_PRESET=anime_soft`: Nhẹ nhàng, tự nhiên (`+1.8` semitones, brightness `0.25`, chest cut `-3.0 dB`).
  - `GEHIHI_VOICE_FX_PRESET=anime_cute`: Ngọt ngào, dễ thương (`+2.8` semitones, brightness `0.45`, chest cut `-5.0 dB`).
  - `GEHIHI_VOICE_FX_PRESET=anime_bright`: Sáng, năng động (`+3.6` semitones, brightness `0.65`, chest cut `-6.5 dB`).
- **Tùy chỉnh chi tiết:** Dùng `GEHIHI_VOICE_FX_PRESET=custom` (hoặc đặt trực tiếp bất kỳ biến `GEHIHI_VOICE_PITCH_SEMITONES`, `GEHIHI_VOICE_FORMANT_BRIGHTNESS`, `GEHIHI_VOICE_CHEST_CUT_DB` nào). Đặt `GEHIHI_VOICE_FX_PRESET=off` để tắt hoàn toàn.
