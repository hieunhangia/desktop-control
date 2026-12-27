use std::sync::Arc;

use egui::{Color32, FontData, FontDefinitions, FontFamily, Pos2, Rect, Shadow};

use crate::font_loader::load_vietnamese_system_font;

pub const CLICK_THROUGH_ENV: &str = "GEHIHI_CLICK_THROUGH";

/// Parse `GEHIHI_CLICK_THROUGH` using a custom lookup function.
/// Defaults to `true` when unset, empty, or invalid.
pub fn parse_click_through_with<F>(lookup: F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    desktop_core::config::parse_bool_env_or_default(CLICK_THROUGH_ENV, true, lookup)
}

pub fn click_through_from_env() -> bool {
    parse_click_through_with(|k| std::env::var(k).ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudAction {
    ToggleSession,
    ToggleMic,
    ToggleTextInput,
    CloseTextInput,
    SendText,
    DismissNotice,
    CycleCorner,
    CycleWindowScale,
    CloseWindow,
    CancelActiveTools,
}

#[derive(Debug, Default)]
pub struct HudOutput {
    pub actions: Vec<HudAction>,
    pub interactive_rects: Vec<Rect>,
    pub drag_handle_rect: Option<Rect>,
}

/// Converts egui logical HUD rects into clamped `(x, y, width, height)` rectangles
/// suitable for `wl_region` input masks.
pub fn compute_input_region_rects(
    rects: &[Rect],
    width: u32,
    height: u32,
    pad: f32,
) -> Vec<(i32, i32, i32, i32)> {
    let max_w = width as i32;
    let max_h = height as i32;
    if max_w <= 0 || max_h <= 0 {
        return Vec::new();
    }
    let safe_pad = if pad.is_finite() { pad.max(0.0) } else { 0.0 };
    let mut out = Vec::with_capacity(rects.len());
    for &r in rects {
        if !r.is_finite() || r.width() <= 0.0 || r.height() <= 0.0 {
            continue;
        }
        let expanded = r.expand(safe_pad);
        let x0 = (expanded.min.x.floor() as i32).clamp(0, max_w);
        let y0 = (expanded.min.y.floor() as i32).clamp(0, max_h);
        let x1 = (expanded.max.x.ceil() as i32).clamp(0, max_w);
        let y1 = (expanded.max.y.ceil() as i32).clamp(0, max_h);
        let rw = x1 - x0;
        let rh = y1 - y0;
        if rw > 0 && rh > 0 {
            out.push((x0, y0, rw, rh));
        }
    }
    out
}

pub fn point_in_interactive_rects(pos: Pos2, rects: &[Rect], pad: f32) -> bool {
    if !pos.is_finite() {
        return false;
    }
    let safe_pad = if pad.is_finite() { pad.max(0.0) } else { 0.0 };
    rects.iter().any(|&r| {
        r.is_finite() && r.width() > 0.0 && r.height() > 0.0 && r.expand(safe_pad).contains(pos)
    })
}

pub fn configure_hud_fonts(ctx: &egui::Context) {
    if let Some((label, bytes)) = load_vietnamese_system_font() {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "vietnamese_system".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "vietnamese_system".to_owned());
        ctx.set_fonts(fonts);
        tracing::info!(font = label, "Loaded Vietnamese UI font for egui HUD");
    } else {
        tracing::warn!("No Vietnamese system font found; falling back to egui default fonts");
    }

    ctx.style_mut(|style| {
        style.visuals.panel_fill = Color32::TRANSPARENT;
        style.visuals.window_fill = Color32::TRANSPARENT;
        style.visuals.window_shadow = Shadow::NONE;
        style.visuals.popup_shadow = Shadow::NONE;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_click_through_defaults_true_and_parses_variants() {
        assert!(parse_click_through_with(|_| None));
        assert!(parse_click_through_with(|_| Some(String::new())));
        assert!(parse_click_through_with(|_| Some("  ".to_string())));
        assert!(parse_click_through_with(|_| Some("invalid".to_string())));
        for v in ["true", "1", "yes", "On"] {
            assert!(parse_click_through_with(|_| Some(v.to_string())));
        }
        for v in ["false", "0", "no", "Off"] {
            assert!(!parse_click_through_with(|_| Some(v.to_string())));
        }
    }

    #[test]
    fn compute_input_region_rects_and_hit_testing_clamp_and_pad() {
        let rects = vec![
            Rect::from_min_max(Pos2::new(-5.0, 4.0), Pos2::new(40.0, 30.0)),
            Rect::from_min_max(Pos2::new(100.0, 290.0), Pos2::new(270.0, 330.0)),
            Rect::NOTHING,
        ];
        let clamped = compute_input_region_rects(&rects, 260, 320, 2.0);
        assert_eq!(clamped, vec![(0, 2, 42, 30), (98, 288, 162, 32)]);

        assert!(point_in_interactive_rects(Pos2::new(43.5, 15.0), &rects, 4.0));
        assert!(!point_in_interactive_rects(Pos2::new(130.0, 160.0), &rects, 4.0));
        assert!(!point_in_interactive_rects(Pos2::new(f32::NAN, 10.0), &rects, 4.0));
    }
}
