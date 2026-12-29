# Tính năng chính

Repository cung cấp **3 biến thể sản phẩm cô lập** trên cùng một nhánh `main`:
- **`gewibu voice control desktop` / `mobile`** (`gewibu-voice-control-desktop`, `gewibuVoiceControlMobile`): Trợ lý anime hoạt bát (`em` / `senpai`, giọng mặc định `ja-jp-assistant-7`) kèm nhân vật 3D VRM/PMX + `.vrma`, Voice FX, theo dõi con trỏ chuột (Desktop) và `set_avatar_state`.
- **`gehihi voice control desktop` / `mobile`** (`gehihi-voice-control-desktop`, `gehihiVoiceControlMobile`): Trợ lý công việc trung lập (`tôi` / `bạn`, giọng mặc định `Aoede`) với thanh công cụ / pill gọn nhẹ, không kèm module/dependency 3D avatar hay Voice FX.
- **`Prompt Control Desktop` / `prompt control mobile`** (`prompt-control-desktop`, `promptControlMobile`): Trợ lý điều khiển màn hình bằng **câu lệnh văn bản qua HTTP request-response** (kiểu **Agent-S3**), **không** dùng Gemini Live realtime, **không** dùng micro/âm thanh, **không** kèm Voice FX hay Avatar 3D.

## Nâng cấp độ tin cậy & nhập liệu dùng chung (`voice-control` & `prompt-control`)

- **Retry/backoff HTTP lỗi tạm thời (`crates/http-client`):** `send_with_retry` tự động thử lại tối đa 2 lần với backoff lũy thừa (`300 ms..2000 ms`) cho lỗi kết nối/timeout/body và mã `408`, `429`, `5xx` (tôn trọng header `Retry-After`).
- **Xác minh sau thao tác 2 giai đoạn & `PostActionFrameSpec` (`crates/agent-tools::verification`):** Chờ lần 1 (`450 ms`), nếu màn hình chưa đổi sẽ chờ bổ sung lần 2 (`550 ms`) trước khi kết luận `unchanged`, giảm báo động giả ở ứng dụng phản hồi chậm. Độ phân giải ảnh xác minh tách theo biến thể qua `PostActionFrameSpec`: `LIVE_DEFAULT` (`768px / q78`) cho luồng thoại Gemini Live và `HIGH_DETAIL` (`1280px / q85`) cho `prompt-control-{desktop,mobile}`. Lưu ý trường `verification.frame_sent` chỉ áp dụng riêng cho `live-session` (không nằm trong hướng dẫn tool dùng chung).
- **`type_text` nguyên tử nâng cấp:**
  - **Desktop:** Hỗ trợ `target` + `context` (tự focus bằng grounder đã cấu hình), `overwrite` (`Ctrl+A` + `Backspace`), `submit` (`Enter`), và `paste_shortcut`, kèm xác minh tập trung vùng ROI.
  - **Android:** Hỗ trợ `target` + `context` qua cơ chế UI-tree-first (`UiTreeFirstGrounder`) kèm `PostActionUiTreeTool` trả về cây UI gọn sau thao tác (không chứa các tham số chỉ dành cho Desktop như `overwrite`/`submit`/`paste_shortcut`).
- **Desktop `hold_keys` & siết chặt `DesktopToolPolicy`:** `click_screen`, `drag_screen`, và `press_hotkey` hỗ trợ giữ phím bổ trợ `hold_keys` (tối đa **4 phím**, tự giải phóng theo thứ tự LIFO bằng RAII `HeldKeysGuard`, giữ xuyên suốt `repeat` của `press_hotkey`). `DesktopToolPolicy` kiểm tra dựa trên `KeyCombo`/`KeyCode` để chặn cứng `Ctrl+Alt+Delete` trên cả `keys` và `hold_keys` (kể cả bí danh `RCtrl`/`RAlt`/`Control`/`Del`).
- **Giới hạn timeout thực thi từng tool:** `ToolRegistry::execute_with_timeout` (`agent-core`), áp dụng đồng bộ trên cả `live-session` và `prompt-agent` (`PROMPT_TOOL_TIMEOUT_MS`, mặc định `45000 ms`).
- **Client LLM thống nhất 3 nhà cung cấp (`crates/llm-client`):** `openai-compatible`, `google-ai-studio` (endpoint cố định `https://generativelanguage.googleapis.com`), và `gemini-platform-express` (endpoint cố định `https://aiplatform.googleapis.com`).

## Tính năng chỉ dành cho nhánh thoại (`gewibu-voice-control-*` & `gehihi-voice-control-*`)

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
  - Xác minh trực quan sau thao tác (`agent-tools::verification`): đợi `450 ms` sau hành động (tối đa thêm `550 ms` settle giai đoạn 2), so sánh ảnh trước/sau bằng ngưỡng diff toàn cục `0.5%` / vùng ROI cục bộ `1.5%`, trả về `verified` (`true` / `false` / `null`), đặt `ok: false` (kèm `action_dispatched: true`) khi `unchanged`; riêng `live-session` gắn thêm hướng dẫn `verification.frame_sent` khi gửi khung hình post-action (`PostActionFrameSpec::LIVE_DEFAULT`).
  - Bảo vệ bằng blacklist từ chối cứng **`DesktopToolPolicy`** và nút dừng khẩn **`CancelActiveTools`** hiển thị ngay trên status pill khi có tool đang chạy.
  - Tích hợp sẵn các công cụ dùng chung: `web_search` (Tavily API khi có `TAVILY_API_KEY`), `type_text`, `press_hotkey`, `clipboard`, `click_screen` / `drag_screen` (khi cấu hình VLM), `scroll_screen`, `system_control`, và `wait`.
  - Trên Android (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile`): giao tiếp giọng nói 2 chiều với Gemini Live, chia sẻ màn hình liên tục **1 FPS** khi phiên đang chạy và chia sẻ màn hình đang bật (tạm nhường lúc `tool_running` hoặc `reconnecting`), hiển thị trạng thái qua **floating pill overlay** luôn nổi.

## Kiến trúc Android đa flavor dùng chung (`gewibuVoiceControlMobile`, `gehihiVoiceControlMobile`, `promptControlMobile`, API 30+ / Android 11+)

- Điều khiển thiết bị qua **`AccessibilityService`** theo kiến trúc **UI-Tree-First → LLM Grounding Fallback** (`platforms/android-device-core`: `open_app`, `list_apps`, `navigate`, `open_settings`, `inspect_ui`, `click_node`; `click_screen` / `drag_screen` ưu tiên UI tree trước và chỉ fallback LLM grounding khi thực sự cần).
- Hỗ trợ **LLM Grounding độc lập (`crates/llm-client` + `agent_tools::LlmScreenGrounder` / `platforms/android-device-core/src/tools.rs`)** với các tùy chọn `off` / `openai-compatible` / `google-ai-studio` / `gemini-platform-express` (API key Google tách riêng khỏi Gemini Live, hai provider Google dùng endpoint cố định, JSON coordinate prompt chuẩn hóa `0..=1000`, `Timeout ms` mặc định `20000`) — không tải model cục bộ và không suy luận trên thiết bị.
- Kết nối lõi Rust qua **UniFFI 0.32** tách riêng (`platforms/android-device-core`, `platforms/android-bridge-{core,gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}` + `:uniffi-bindings-{gewibu-voice-control-mobile,gehihi-voice-control-mobile,prompt-control-mobile}`), truyền thẳng byte ảnh thô (`Vec<u8>`) và đạt chuẩn căn chỉnh trang nhớ **16KB** cho Android 15+.
- Dùng chung `BaseFloatingPillOverlay` + `FloatingPillMath` (`src/main`) cho overlay trạng thái nổi ở cả nhánh thoại và `promptControlMobile`.
- **Bảo mật API key khi lưu trữ (`SecretStore.kt`):** Toàn bộ API key được mã hóa tại chỗ bằng **`AndroidKeyStore` AES-256-GCM** (tiền tố `enc:v1:`), kết hợp `allowBackup="false"` và quy tắc loại trừ sao lưu.

## Tính năng chỉ dành cho nhánh `prompt-control` (`prompt-control-desktop` & `promptControlMobile`)

- **Kiến trúc Agent-S3 thuần văn bản (HTTP request-response):** Chạy qua `crates/prompt-agent` và `crates/llm-client`, **không** mở WebSocket thoại realtime, **không** dùng micro/âm thanh.
- **Worker LLM + Reflection LLM tùy chọn:** Worker chọn hành động ở mỗi bước; Reflection tự kiểm tra tiến độ/sai lệch sau hành động (mặc định dùng chung cấu hình Worker nếu không ghi đè).
- **Kỷ luật 1 hành động mỗi lượt & kết thúc tường minh:** `validate_worker_response` ép Worker chỉ phát **đúng 1 hành động thiết bị/UI mỗi lượt** (vòng lặp retry không làm bẩn lịch sử hội thoại); cấm hoàn tất ngầm bằng văn bản thuần — bắt buộc gọi tường minh **`finish_task`** hoặc **`fail_task`** (nếu có `save_note` đi kèm sẽ thực thi `save_note` trước tool kết thúc trong khi vẫn bảo toàn đúng thứ tự vị trí của `ToolResults`).
- **Đánh dấu vị trí thao tác trên ảnh Reflection (`visual_marker.rs`) & tỉa ngữ cảnh cũ:** Khi `max_trajectory_images >= 2`, hệ thống vẽ trực tiếp marker lên ảnh chụp trước đó trong `reflection_history` (vòng tròn/tâm chữ thập màu **đỏ** cho click/tap/scroll/`type_text(target)`/`click_node`; đường nối **xanh dương → xanh lá** cho thao tác kéo thả `drag_screen`) trong khi vẫn giữ sạch `worker_history`. Đồng thời `TrajectoryHistory` tự động tỉa các ngữ cảnh UI / `ui_tree` cũ đã lỗi thời.
- **Trajectory Image Windowing:** Chỉ giữ lại tối đa `N` ảnh chụp màn hình gần nhất trong context (`PROMPT_MAX_TRAJECTORY_IMAGES`, mặc định `8`) để kiểm soát chi phí token và bộ nhớ; ảnh post-action dùng `PostActionFrameSpec::HIGH_DETAIL` (`1280px / q85`).
- **Working Memory & meta-tools:** Tích hợp sẵn **`save_note`**, **`finish_task`**, **`fail_task`** giúp lưu ghi chú giữa các bước và kết thúc tác vụ minh bạch.
- **Desktop (`apps/prompt-control-desktop`):** Hỗ trợ Linux Wayland + Windows; hỗ trợ chọn một trong hai backend grounding (`GROUNDING_LLM_*` hoặc `VLM_*`, loại trừ lẫn nhau).
- **Android (`promptControlMobile`):** Chỉ yêu cầu **4 quyền** (không `RECORD_AUDIO`, không `FOREGROUND_SERVICE_MICROPHONE`), chạy nền qua `PromptForegroundService` (`dataSync`).

## Tính năng chỉ dành cho `gewibu-voice-control-desktop` & `gewibuVoiceControlMobile`

- **Biến đổi giọng nói Anime thời gian thực (`Voice FX`, feature `voice-fx`):** Có mặt trên cả Desktop (`gewibu-voice-control-desktop`) và Android (`android-bridge-gewibu-voice-control-mobile` / flavor `gewibuVoiceControlMobile`) ngay trên luồng phát 24 kHz, tương thích AEC3 và lip-sync.
- **Hệ thống nhân vật 3D VRM 0.0 / 1.0, PMX 2.0 / 2.1 & `.vrma` (chạy trên cả Desktop `gewibu-voice-control-desktop` và Android `gewibuVoiceControlMobile` via `android-bridge-gewibu-voice-control-mobile`, feature `avatar` + `playback-reference`; `cursor-tracking` chỉ có trên Desktop):**
  - Kích thước cơ sở `260×320` với các mức phóng nhanh (`0.5x`, `1x`, `1.3x`, `1.6x`, `2x`), bảng điều khiển HUD phong cách *Warm Porcelain*.
  - Retarget chuẩn hóa **55 xương**, bắt buộc có `idle.vrma`, hỗ trợ tùy chọn vòng lặp trạng thái và tự động nhận diện clip hành động `.vrma` qua tool **`set_avatar_state`** (`NON_BLOCKING` + `scheduling: SILENT` ở chế độ nhanh).
  - Tầng phản xạ thời gian thực (ánh mắt & đầu/cổ dõi theo con trỏ chuột, chớp mắt, lip-sync 5 nguyên âm + `Jaw`, **10 cảm xúc khuôn mặt**, cử chỉ đầu) và vật lý **SpringBone có va chạm** (Sphere & Capsule colliders).
