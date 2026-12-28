//! Shared variant-neutral desktop core foundation (config, platform dispatch, tools, controller, app state).

pub mod app_state;
pub mod config;
pub mod controller;
pub use desktop_platform::{platform, tools};
