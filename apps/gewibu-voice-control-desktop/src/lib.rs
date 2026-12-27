//! Core library for `gewibu-voice-control-desktop`.

pub const WINDOW_TITLE: &str = "gewibu voice control desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_LAYER_NAMESPACE: &str = "gewibu-voice-control-desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_EIS_CLIENT_NAME: &str = "gewibu-voice-control-desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_STATE_DIR: &str = "gewibu-voice-control-desktop";

pub mod avatar;
pub mod config;
pub mod platform;
pub mod tools;
pub mod ui;
