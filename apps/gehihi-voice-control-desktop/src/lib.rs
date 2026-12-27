//! Core library for `gehihi-voice-control-desktop`.

pub const WINDOW_TITLE: &str = "gehihi voice control desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_LAYER_NAMESPACE: &str = "gehihi-voice-control-desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_EIS_CLIENT_NAME: &str = "gehihi-voice-control-desktop";
#[cfg(target_os = "linux")]
pub const WAYLAND_STATE_DIR: &str = "gehihi-voice-control-desktop";

pub mod config;
pub mod platform;
pub mod tools;
pub mod ui;
