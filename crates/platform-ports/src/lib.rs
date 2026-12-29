//! OS-agnostic platform control, pointer, typing, system, and device port traits and DTOs.

pub mod device;
pub mod pointer;
pub mod system;
pub mod typing;

pub use device::{
    ClickNodeResult, ClickNodeTarget, DeviceControlPort, DeviceNavAction, InstalledAppInfo,
    LaunchedAppInfo, SettingsTarget, UiBounds, UiNodeInfo, UiTreeSnapshot,
};
pub use pointer::{
    DEFAULT_VLM_JPEG_QUALITY, DEFAULT_VLM_MAX_DIMENSION, MAX_SCROLL_TICKS, MouseButton,
    NormalizedPoint, PointerPort, ScreenSnapshot, ScreenSnapshotPort, ScrollDirection,
    validate_scroll_ticks,
};
pub use system::{
    BatteryInfo, BrightnessInfo, ConnectivityInfo, MediaAction, SystemControlPort, SystemStatus,
    VolumeInfo, clamp_delta_percent,
};
pub use typing::{
    ClipboardPort, HeldKeysGuard, KeyCode, KeyCombo, KeyboardPort, MAX_HOLD_KEYS,
    MAX_TYPE_TEXT_CHARS, PasteShortcut, TextTyper, TypeTextResult, parse_hold_keys_list,
    validate_printable_text,
};
