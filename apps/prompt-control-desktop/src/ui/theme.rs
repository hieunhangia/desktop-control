pub const NORMAL_WINDOW_WIDTH: f32 = 520.0;
pub const NORMAL_WINDOW_HEIGHT: f32 = 50.0;
pub const COMPACT_WINDOW_WIDTH: f32 = 240.0;
pub const COMPACT_WINDOW_HEIGHT: f32 = 40.0;
pub const WINDOW_MIN_WIDTH: f32 = 220.0;
pub const WINDOW_MIN_HEIGHT: f32 = 38.0;

pub const NORMAL_NOTICE_HEIGHT: u32 = 76;
pub const NORMAL_LOG_HEIGHT: u32 = 168;
pub const NORMAL_COMPOSER_HEIGHT: u32 = 128;

pub const COMPACT_NOTICE_HEIGHT: u32 = 72;
pub const COMPACT_COMPOSER_HEIGHT: u32 = 96;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowScalePreset {
    #[default]
    Normal,
    Compact,
}

impl WindowScalePreset {
    pub const fn next(self) -> Self {
        match self {
            Self::Normal => Self::Compact,
            Self::Compact => Self::Normal,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "1x",
            Self::Compact => "0.5x",
        }
    }

    pub const fn is_compact(self) -> bool {
        matches!(self, Self::Compact)
    }

    pub fn window_size_px(
        self,
        has_notice: bool,
        text_input_open: bool,
        has_log: bool,
    ) -> (u32, u32) {
        match self {
            Self::Normal => {
                let w = NORMAL_WINDOW_WIDTH.round() as u32;
                let h = NORMAL_WINDOW_HEIGHT.round() as u32
                    + if has_notice { NORMAL_NOTICE_HEIGHT } else { 0 }
                    + if has_log { NORMAL_LOG_HEIGHT } else { 0 }
                    + if text_input_open {
                        NORMAL_COMPOSER_HEIGHT
                    } else {
                        0
                    };
                (w, h)
            }
            Self::Compact => {
                let w = COMPACT_WINDOW_WIDTH.round() as u32;
                let h = COMPACT_WINDOW_HEIGHT.round() as u32
                    + if has_notice { COMPACT_NOTICE_HEIGHT } else { 0 }
                    + if text_input_open {
                        COMPACT_COMPOSER_HEIGHT
                    } else {
                        0
                    };
                (w, h)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_scale_preset_computes_expected_dimensions() {
        assert_eq!(WindowScalePreset::default(), WindowScalePreset::Normal);
        assert_eq!(WindowScalePreset::Normal.label(), "1x");
        assert_eq!(WindowScalePreset::Compact.label(), "0.5x");
        assert!(!WindowScalePreset::Normal.is_compact());
        assert!(WindowScalePreset::Compact.is_compact());
        assert_eq!(
            WindowScalePreset::Normal.next(),
            WindowScalePreset::Compact
        );
        assert_eq!(
            WindowScalePreset::Compact.next(),
            WindowScalePreset::Normal
        );

        assert_eq!(
            WindowScalePreset::Normal.window_size_px(false, false, false),
            (520, 50)
        );
        assert_eq!(
            WindowScalePreset::Normal.window_size_px(true, true, true),
            (520, 50 + 76 + 168 + 128)
        );
        assert_eq!(
            WindowScalePreset::Compact.window_size_px(false, false, true),
            (240, 40)
        );
        assert_eq!(
            WindowScalePreset::Compact.window_size_px(true, true, true),
            (240, 40 + 72 + 96)
        );
    }
}
