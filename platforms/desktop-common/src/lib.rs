//! OS-agnostic helpers shared between desktop platform adapters (Wayland and Windows).

pub mod control;
#[cfg(feature = "cursor-tracking")]
pub mod cursor;
pub mod keys;
pub mod screen;
pub mod screen_frame;
pub mod system_math;
pub mod typing;
