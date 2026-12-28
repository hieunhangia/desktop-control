use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeBanner {
    pub kind: NoticeKind,
    pub message: String,
}

pub type WakeCallback = Arc<dyn Fn() + Send + Sync>;
