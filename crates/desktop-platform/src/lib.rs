//! Voice-free desktop platform dispatch, notice types, env helpers, and desktop tools.

pub mod env;
pub mod notice;
pub mod platform;
pub mod tools;

pub use env::parse_bool_env_or_default;
pub use notice::{NoticeBanner, NoticeKind, WakeCallback};
