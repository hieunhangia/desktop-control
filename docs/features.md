# Tính năng chính

Repository cung cấp **2 biến thể sản phẩm cô lập** trên cùng một nhánh `main`:
- **`gewibu voice control desktop`** (`gewibu-voice-control-desktop`): Trợ lý anime hoạt bát (`em` / `senpai`, giọng mặc định `ja-jp-assistant-7`) kèm nhân vật 3D VRM/PMX + `.vrma`, Voice FX, theo dõi con trỏ chuột và `set_avatar_state`.
- **`gehihi voice control desktop`** (`gehihi-voice-control-desktop`): Trợ lý công việc trung lập (`tôi` / `bạn`, giọng mặc định `Aoede`) với thanh công cụ gọn nhẹ, không kèm module/dependency 3D avatar hay Voice FX.

## Tính năng dùng chung (`gewibu-voice-control-desktop` & `gehihi-voice-control-desktop`)

- **Giao tiếp giọng nói 2 chiều thời gian thực (Gemini 4 Live):**
  - Thu âm micro và phát âm thanh phản hồi độ trễ thấp, hỗ trợ ngắt lời tự nhiên (barge-in).
  - **Chào mở đầu gọn 1 lần theo khung giờ** ngay khi kết nối thành công lần đầu (không chào lặp khi tự nối lại phiên qua Session Resumption), sau đó chỉ phản hồi khi người dùng nói hoặc gửi tin nhắn (reactive).
- **Chia sẻ toàn màn hình trực tiếp:**
  - Gửi khung hình định dạng JPEG (kích thước tối đa `768 px`) **liên tục 1 FPS** (`1000 ms`) ở cả **Linux Wayland** (`xdg-desktop-portal` + `PipeWire` gửi lại frame gần nhất mỗi 1s kể cả khi màn hình tĩnh, tự động lưu và xoay vòng `restore_token` để chỉ cần cấp quyền 1 lần), **Windows** (`xcap` 1 FPS liên tục) và **Android** (`AgentForegroundService`).
  - `live-session` chỉ giữ giới hạn tốc độ đơn giản **1 FPS** cho khung hình định kỳ; tin nhắn văn bản dùng `clientContent` (`turnComplete: true`) để tách lượt khỏi `realtimeInput`, còn ảnh xác minh `post_action_frame` của tool và frame sentinel tắt màn hình luôn đi thẳng ngay lập tức.
- **Xử lý âm thanh thuần Rust:**
  - Khử tiếng vọng WebRTC **AEC3 + lọc nhiễu NS + cân bằng âm lượng AGC2** qua `sonora` kết hợp `cpal` và `EchoGuard`, cho phép dùng loa ngoài mà không bị vọng tiếng và vẫn ngắt lời tự nhiên.
- **Lớp phủ trong suốt native (`wgpu` + `egui`):**
  - Render trực tiếp bằng **`wgpu` + `egui` (`egui-wgpu` / `egui-winit`)** với bảng điều khiển HUD rõ nét.
  - Hiển thị chính xác từng trạng thái của trợ lý: *Sẵn sàng*, *Kết nối...*, *Đang nghe*, *Suy nghĩ...*, *Đang xử lý*, *Đang nói*, *Tắt mic*, *Kết nối lại*, *Đang dừng*...
- **Thích ứng luôn nổi (`Always-on-Top`) & không chiếm focus:**
  - **Không chiếm focus khi bấm nút HUD:** Cả hai backend đều mặc định không giành focus/kích hoạt (`WS_EX_NOACTIVATE` + `.with_active(false)` trên Windows; `KeyboardInteractivity::None` trên Wayland `wlr-layer-shell`). Ứng dụng chỉ bật focus bàn phím khi mở khung nhập văn bản.
  - **Windows:** Cửa sổ `winit` trong suốt luôn nổi trên cùng (`AlwaysOnTop`), bản release ẩn cửa sổ console đen.
  - **Linux Wayland có `zwlr_layer_shell_v1` (KDE Plasma, Hyprland, Sway, COSMIC, River, LabWC...):** Tự động dùng **`smithay-client-toolkit`** (`wlr-layer-shell`, `Layer::Top`), tích hợp sẵn nút đổi góc màn hình, đổi tỷ lệ và **`×`** (đóng).
  - **Linux GNOME Wayland:** Tự động fallback về cửa sổ `winit` chuẩn luôn nổi mà không báo lỗi.
- **Kiến trúc Plugin Tool mở rộng & an toàn thực thi:**
  - Chuẩn hóa qua `Tool` trait và `ToolRegistry`, tuần tự hóa thao tác giao diện qua mutex dùng chung: ở chế độ nhanh (`GEMINI_THINKING_LEVEL` để trống/`minimal`), tool hành động dùng `BLOCKING` (không gửi `scheduling`); ở chế độ suy nghĩ nền (`low`/`medium`/`high`), mọi tool được ép `NON_BLOCKING`.
  - Xác minh trực quan sau thao tác (`agent-tools::verification`): đợi `450 ms` sau hành động, so sánh ảnh trước/sau bằng ngưỡng diff toàn cục `0.5%` / vùng ROI cục bộ `1.5%`, trả về `verified` (`true` / `false` / `null`), gắn `verification.frame_sent` khi gửi khung hình post-action, và đặt `ok: false` (kèm `action_dispatched: true`) khi `unchanged`.
  - Bảo vệ bằng blacklist từ chối cứng **`DesktopToolPolicy`** và nút dừng khẩn **`CancelActiveTools`** hiển thị ngay trên status pill khi có tool đang chạy.
  - Tích hợp sẵn các công cụ dùng chung: `web_search` (Tavily API khi có `TAVILY_API_KEY`), `type_text`, `press_hotkey`, `clipboard`, `click_screen` / `drag_screen` (khi cấu hình VLM), `scroll_screen`, `system_control`, và `wait`.
- **Ứng dụng Android đa flavor (`gewibuVoiceControlMobile` & `gehihiVoiceControlMobile`, API 30+ / Android 11+):**
  - Giao tiếp giọng nói 2 chiều với Gemini Live, chia sẻ màn hình liên tục **1 FPS** khi phiên đang chạy và chia sẻ màn hình đang bật (tạm nhường lúc `tool_running` hoặc `reconnecting`), hiển thị trạng thái qua **floating pill overlay** luôn nổi.
  - Điều khiển thiết bị qua **`AccessibilityService`** theo kiến trúc **UI-Tree-First → LLM Grounding Fallback** (`device_control`: `open_app`, `list_apps`, `navigate`, `open_settings`, `inspect_ui`, `click_node`; `click_screen` / `drag_screen` ưu tiên UI tree trước và chỉ fallback LLM grounding khi thực sự cần).
  - Hỗ trợ **LLM Grounding độc lập (`platforms/android-bridge-core/src/llm_grounding.rs`, `AndroidGroundingConfig`)** với các tùy chọn `off` / `openai-compatible` / `google-ai-studio` (API key Google AI Studio tách riêng khỏi Gemini Live, dùng chung JSON coordinate prompt chuẩn hóa `0..=1000`, `Timeout ms` mặc định `20000`) — không tải model cục bộ và không suy luận trên thiết bị.
  - Kết nối lõi Rust qua **UniFFI 0.32** tách riêng (`platforms/android-bridge-{core,gewibu-voice-control-mobile,gehihi-voice-control-mobile}` + `:uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile}`), truyền thẳng byte ảnh thô (`Vec<u8>`) và đạt chuẩn căn chỉnh trang nhớ **16KB** cho Android 15+.

## Tính năng chỉ dành cho `gewibu-voice-control-desktop`

- **Biến đổi giọng nói Anime thời gian thực (`Voice FX`, feature `voice-fx`):** Có mặt trên cả Desktop (`gewibu-voice-control-desktop`) và Android (`android-bridge-gewibu-voice-control-mobile` / flavor `gewibuVoiceControlMobile`) ngay trên luồng phát 24 kHz, tương thích AEC3 và lip-sync.
- **Hệ thống nhân vật 3D VRM 0.0 / 1.0, PMX 2.0 / 2.1 & `.vrma` (chỉ Desktop `gewibu-voice-control-desktop`, feature `avatar` + `playback-reference` + `cursor-tracking`):**
  - Kích thước cơ sở `260×320` với các mức phóng nhanh (`0.5x`, `1x`, `1.3x`, `1.6x`, `2x`), bảng điều khiển HUD phong cách *Warm Porcelain*.
  - Retarget chuẩn hóa **55 xương**, bắt buộc có `idle.vrma`, hỗ trợ tùy chọn vòng lặp trạng thái và tự động nhận diện clip hành động `.vrma` qua tool **`set_avatar_state`** (`NON_BLOCKING` + `scheduling: SILENT` ở chế độ nhanh).
  - Tầng phản xạ thời gian thực (ánh mắt & đầu/cổ dõi theo con trỏ chuột, chớp mắt, lip-sync 5 nguyên âm + `Jaw`, **10 cảm xúc khuôn mặt**, cử chỉ đầu) và vật lý **SpringBone có va chạm** (Sphere & Capsule colliders).
