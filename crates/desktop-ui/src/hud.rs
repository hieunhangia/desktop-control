use std::sync::Arc;

use desktop_platform::notice::{NoticeBanner, NoticeKind};
use egui::{
    Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Id, Layout,
    Margin, Order, Pos2, Rect, RichText, Sense, Shadow, Shape, Stroke, Vec2,
};

use crate::font_loader::load_vietnamese_system_font;

pub const CLICK_THROUGH_ENV: &str = "GEHIHI_CLICK_THROUGH";

/// Parse `GEHIHI_CLICK_THROUGH` using a custom lookup function.
/// Defaults to `true` when unset, empty, or invalid.
pub fn parse_click_through_with<F>(lookup: F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    desktop_platform::env::parse_bool_env_or_default(CLICK_THROUGH_ENV, true, lookup)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudStatusTone {
    Idle,
    Connecting,
    Active,
    Speaking,
    Busy,
    Muted,
    Stopping,
    Error,
}

pub fn status_dot_color(tone: HudStatusTone) -> Color32 {
    match tone {
        HudStatusTone::Idle => Color32::from_rgb(0x9C, 0x94, 0x88),
        HudStatusTone::Connecting => Color32::from_rgb(0xD9, 0x77, 0x06),
        HudStatusTone::Active => Color32::from_rgb(0x05, 0x96, 0x69),
        HudStatusTone::Speaking => Color32::from_rgb(0x25, 0x63, 0xEB),
        HudStatusTone::Busy => Color32::from_rgb(0xB4, 0x53, 0x09),
        HudStatusTone::Muted => Color32::from_rgb(0x78, 0x71, 0x6C),
        HudStatusTone::Stopping => Color32::from_rgb(0x6B, 0x72, 0x80),
        HudStatusTone::Error => Color32::from_rgb(0xDC, 0x26, 0x26),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HudAnchor {
    #[default]
    TopCenter,
    TopRight,
    BottomRight,
    BottomLeft,
    TopLeft,
}

impl HudAnchor {
    pub const fn is_bottom(self) -> bool {
        matches!(self, Self::BottomRight | Self::BottomLeft)
    }

    pub const fn egui_align_for_bar(self) -> Align2 {
        match self {
            Self::TopCenter => Align2::CENTER_TOP,
            Self::TopRight => Align2::RIGHT_TOP,
            Self::BottomRight => Align2::RIGHT_BOTTOM,
            Self::BottomLeft => Align2::LEFT_BOTTOM,
            Self::TopLeft => Align2::LEFT_TOP,
        }
    }

    pub const fn x_offset(self, margin: f32) -> f32 {
        match self {
            Self::TopCenter => 0.0,
            Self::TopRight | Self::BottomRight => -margin,
            Self::BottomLeft | Self::TopLeft => margin,
        }
    }
}

pub fn overlay_corner_to_hud_anchor(corner: crate::shell::OverlayCorner) -> HudAnchor {
    match corner {
        crate::shell::OverlayCorner::TopRight => HudAnchor::TopRight,
        crate::shell::OverlayCorner::BottomRight => HudAnchor::BottomRight,
        crate::shell::OverlayCorner::BottomLeft => HudAnchor::BottomLeft,
        crate::shell::OverlayCorner::TopLeft => HudAnchor::TopLeft,
    }
}

pub fn paint_play_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(rect.width().min(rect.height()) * 0.16);
    let points = vec![
        Pos2::new(r.left() + r.width() * 0.15, r.top()),
        Pos2::new(r.right(), r.center().y),
        Pos2::new(r.left() + r.width() * 0.15, r.bottom()),
    ];
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

pub fn paint_stop_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(rect.width().min(rect.height()) * 0.18);
    painter.rect_filled(r, CornerRadius::same(2), color);
}

pub fn paint_mic_icon(painter: &egui::Painter, rect: Rect, color: Color32, muted: bool) {
    let side = rect.width().min(rect.height());
    let center = rect.center();
    let stroke_w = (side * 0.13).clamp(1.2, 2.0);
    let stroke = Stroke::new(stroke_w, color);

    let cap_w = side * 0.34;
    let cap_h = side * 0.48;
    let cap_rect = Rect::from_center_size(
        Pos2::new(center.x, center.y - side * 0.12),
        Vec2::new(cap_w, cap_h),
    );
    painter.rect_filled(cap_rect, CornerRadius::same(255), color);

    let arc_r = side * 0.28;
    let arc_center = Pos2::new(center.x, center.y - side * 0.04);
    let mut arc_pts = Vec::with_capacity(9);
    for i in 0..=8 {
        let angle = std::f32::consts::PI * (i as f32 / 8.0);
        arc_pts.push(Pos2::new(
            arc_center.x + arc_r * angle.cos(),
            arc_center.y + arc_r * angle.sin(),
        ));
    }
    painter.add(Shape::line(arc_pts, stroke));

    let stem_top = Pos2::new(center.x, arc_center.y + arc_r);
    let stem_bottom = Pos2::new(center.x, rect.bottom() - side * 0.08);
    painter.line_segment([stem_top, stem_bottom], stroke);
    painter.line_segment(
        [
            Pos2::new(center.x - side * 0.18, stem_bottom.y),
            Pos2::new(center.x + side * 0.18, stem_bottom.y),
        ],
        stroke,
    );

    if muted {
        let pad = side * 0.12;
        painter.line_segment(
            [
                Pos2::new(rect.left() + pad, rect.bottom() - pad),
                Pos2::new(rect.right() - pad, rect.top() + pad),
            ],
            Stroke::new((stroke_w * 1.15).max(1.5), color),
        );
    }
}

pub fn paint_close_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(rect.width().min(rect.height()) * 0.22);
    let stroke = Stroke::new((rect.width().min(rect.height()) * 0.14).clamp(1.3, 2.0), color);
    painter.line_segment([r.left_top(), r.right_bottom()], stroke);
    painter.line_segment([r.right_top(), r.left_bottom()], stroke);
}

pub fn paint_move_corner_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    let r = rect.shrink(side * 0.14);
    let stroke = Stroke::new((side * 0.12).clamp(1.2, 1.8), color);

    painter.rect_stroke(r, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);

    let start = Pos2::new(r.left() + r.width() * 0.28, r.bottom() - r.height() * 0.28);
    let end = Pos2::new(r.right() - r.width() * 0.22, r.top() + r.height() * 0.22);
    painter.line_segment([start, end], stroke);
    painter.line_segment([end, Pos2::new(end.x - r.width() * 0.28, end.y)], stroke);
    painter.line_segment([end, Pos2::new(end.x, end.y + r.height() * 0.28)], stroke);
}

pub fn paint_chat_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let side = rect.width().min(rect.height());
    let stroke_w = (side * 0.12).clamp(1.1, 1.8);
    let stroke = Stroke::new(stroke_w, color);

    let bubble = Rect::from_min_max(
        Pos2::new(rect.left() + side * 0.08, rect.top() + side * 0.12),
        Pos2::new(rect.right() - side * 0.08, rect.bottom() - side * 0.28),
    );
    painter.rect_stroke(bubble, CornerRadius::same(3), stroke, egui::StrokeKind::Inside);

    let tail_start = Pos2::new(bubble.left() + bubble.width() * 0.22, bubble.bottom());
    let tail_tip = Pos2::new(bubble.left() + bubble.width() * 0.14, rect.bottom() - side * 0.06);
    let tail_end = Pos2::new(bubble.left() + bubble.width() * 0.44, bubble.bottom());
    painter.line_segment([tail_start, tail_tip], stroke);
    painter.line_segment([tail_tip, tail_end], stroke);

    let y1 = bubble.top() + bubble.height() * 0.36;
    let y2 = bubble.top() + bubble.height() * 0.66;
    painter.line_segment(
        [
            Pos2::new(bubble.left() + bubble.width() * 0.22, y1),
            Pos2::new(bubble.right() - bubble.width() * 0.22, y1),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(bubble.left() + bubble.width() * 0.22, y2),
            Pos2::new(bubble.right() - bubble.width() * 0.38, y2),
        ],
        stroke,
    );
}

pub fn paint_send_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let r = rect.shrink(rect.width().min(rect.height()) * 0.14);
    let tip = Pos2::new(r.right(), r.top() + r.height() * 0.08);
    let tail_top = Pos2::new(r.left(), r.top() + r.height() * 0.44);
    let tail_bottom = Pos2::new(r.left() + r.width() * 0.54, r.bottom());
    let notch = Pos2::new(r.left() + r.width() * 0.46, r.top() + r.height() * 0.54);
    let stroke_w = (rect.width().min(rect.height()) * 0.12).clamp(1.2, 1.8);
    let stroke = Stroke::new(stroke_w, color);

    painter.add(Shape::line(vec![tail_top, tip, tail_bottom, notch, tail_top], stroke));
    painter.line_segment([notch, tip], stroke);
}

pub fn paint_divider(ui: &mut egui::Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.center().x, rect.top()),
            Pos2::new(rect.center().x, rect.bottom()),
        ],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
    );
}

pub fn pill_frame(pad_h: i8, pad_v: i8, bg_alpha: u8, stroke_alpha: u8) -> Frame {
    Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(28, 26, 33, bg_alpha))
        .stroke(Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, stroke_alpha),
        ))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(pad_h, pad_v))
}

pub fn pill_button(
    ui: &mut egui::Ui,
    desired_size: Vec2,
    enabled: bool,
    draw_content: impl FnOnce(&egui::Painter, Rect, Color32),
    base_color: Color32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        desired_size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );

    let bg = if !enabled {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 66)
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 41)
    } else {
        Color32::TRANSPARENT
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(255), bg);
    }

    let ink = if enabled {
        base_color
    } else {
        Color32::from_rgba_unmultiplied(base_color.r(), base_color.g(), base_color.b(), 115)
    };
    draw_content(ui.painter(), rect, ink);

    enabled && resp.clicked()
}

pub fn measure_text_width(ui: &egui::Ui, text: &str, font_size: f32) -> f32 {
    let font_id = egui::FontId::proportional(font_size);
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font_id, Color32::WHITE)
            .size()
            .x
    })
}

pub fn paint_chat_toggle_button(
    ui: &mut egui::Ui,
    size: Vec2,
    icon_size: f32,
    text_input_open: bool,
) -> bool {
    let chat_icon_color = if text_input_open {
        Color32::from_rgb(0x93, 0xC5, 0xFD)
    } else {
        Color32::WHITE
    };
    let (chat_rect, chat_resp) = ui.allocate_exact_size(size, Sense::click());
    let chat_bg = if text_input_open {
        if chat_resp.is_pointer_button_down_on() {
            Color32::from_rgba_unmultiplied(147, 197, 253, 88)
        } else if chat_resp.hovered() {
            Color32::from_rgba_unmultiplied(147, 197, 253, 72)
        } else {
            Color32::from_rgba_unmultiplied(147, 197, 253, 56)
        }
    } else if chat_resp.is_pointer_button_down_on() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 66)
    } else if chat_resp.hovered() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 41)
    } else {
        Color32::TRANSPARENT
    };
    if chat_bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(chat_rect, CornerRadius::same(255), chat_bg);
    }
    let chat_icon_rect = Rect::from_center_size(chat_rect.center(), Vec2::splat(icon_size));
    paint_chat_icon(ui.painter(), chat_icon_rect, chat_icon_color);
    chat_resp.clicked()
}

#[allow(clippy::too_many_arguments)]
pub fn draw_notice_banner_area(
    ctx: &egui::Context,
    align: Align2,
    offset: Vec2,
    max_w: f32,
    compact: bool,
    compact_font_size: f32,
    notice: &NoticeBanner,
    actions: &mut Vec<HudAction>,
) -> Rect {
    let (bg, border, ink) = match notice.kind {
        NoticeKind::Warning => (
            Color32::from_rgb(0xFE, 0xF6, 0xE4),
            Color32::from_rgb(0xF2, 0xD0, 0x8B),
            Color32::from_rgb(0x78, 0x35, 0x0F),
        ),
        NoticeKind::Error => (
            Color32::from_rgb(0xFE, 0xF2, 0xF2),
            Color32::from_rgb(0xFE, 0xCA, 0xCA),
            Color32::from_rgb(0x99, 0x1B, 0x1B),
        ),
        NoticeKind::Info => (
            Color32::from_rgb(0xEF, 0xF6, 0xFF),
            Color32::from_rgb(0xBF, 0xDB, 0xFE),
            Color32::from_rgb(0x1E, 0x3A, 0x8A),
        ),
    };

    let notice_resp = egui::Area::new(Id::new("hud_notice"))
        .anchor(align, offset)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(max_w);
            Frame::NONE
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(if compact {
                    Margin::symmetric(5, 3)
                } else {
                    Margin::symmetric(8, 5)
                })
                .show(ui, |ui| {
                    ui.set_max_width((max_w - if compact { 10.0 } else { 16.0 }).max(40.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (close_rect, close_resp) =
                            ui.allocate_exact_size(Vec2::new(19.0, 15.0), Sense::click());
                        if close_resp.hovered() || close_resp.is_pointer_button_down_on() {
                            ui.painter().rect_filled(
                                close_rect,
                                CornerRadius::same(6),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                            );
                        }
                        paint_close_icon(
                            ui.painter(),
                            Rect::from_center_size(close_rect.center(), Vec2::splat(11.0)),
                            Color32::from_rgb(0x57, 0x53, 0x4E),
                        );
                        if close_resp.clicked() {
                            actions.push(HudAction::DismissNotice);
                        }

                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("hud_notice_scroll")
                                .min_scrolled_height(0.0)
                                .max_height(if compact { 44.0 } else { 54.0 })
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&notice.message)
                                                .size(if compact { compact_font_size } else { 11.0 })
                                                .color(ink),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                    });
                });
        });

    notice_resp.response.rect
}

pub struct ComposerPanelConfig<'a> {
    pub align: Align2,
    pub offset: Vec2,
    pub width: f32,
    pub compact: bool,
    pub bg_alpha: u8,
    pub hint_full: &'a str,
    pub allow_send: bool,
    pub focus_text_input: bool,
    pub ime_preedit_active: bool,
}

pub fn draw_composer_area(
    ctx: &egui::Context,
    cfg: &ComposerPanelConfig<'_>,
    text_draft: &mut String,
    actions: &mut Vec<HudAction>,
) -> Rect {
    let pad_h: i8 = if cfg.compact { 5 } else { 8 };
    let pad_v: i8 = if cfg.compact { 4 } else { 6 };
    let inner_w = (cfg.width - (pad_h as f32) * 2.0).max(80.0);

    let composer_resp = egui::Area::new(Id::new("hud_text_composer"))
        .anchor(cfg.align, cfg.offset)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(cfg.width);
            Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(24, 22, 30, cfg.bg_alpha))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 62),
                ))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(pad_h, pad_v))
                .show(ui, |ui| {
                    // Force dark visuals so Windows Light Mode never renders dark text on dark glass.
                    let mut visuals = egui::Visuals::dark();
                    visuals.override_text_color = Some(Color32::WHITE);
                    visuals.selection.bg_fill = Color32::from_rgb(0x25, 0x63, 0xEB);
                    visuals.text_cursor.stroke = Stroke::new(1.5_f32, Color32::WHITE);
                    ui.style_mut().visuals = visuals;
                    ui.set_width(inner_w);

                    let scroll_out = egui::ScrollArea::vertical()
                        .id_salt("hud_text_scroll")
                        .max_height(if cfg.compact { 46.0 } else { 78.0 })
                        .show(ui, |ui| {
                            let edit = egui::TextEdit::multiline(text_draft)
                                .id(Id::new("hud_text_input"))
                                .char_limit(4000)
                                .desired_rows(if cfg.compact { 2 } else { 3 })
                                .desired_width(f32::INFINITY)
                                .frame(false)
                                .font(egui::FontId::proportional(if cfg.compact {
                                    10.5
                                } else {
                                    12.5
                                }))
                                .text_color(Color32::WHITE)
                                .hint_text(
                                    RichText::new(if cfg.compact {
                                        "Nhập lệnh..."
                                    } else {
                                        cfg.hint_full
                                    })
                                    .color(Color32::from_rgba_unmultiplied(255, 255, 255, 115)),
                                )
                                .return_key(Some(egui::KeyboardShortcut::new(
                                    egui::Modifiers::SHIFT,
                                    egui::Key::Enter,
                                )));
                            ui.add(edit)
                        });

                    let text_resp = scroll_out.inner;
                    if cfg.focus_text_input {
                        text_resp.request_focus();
                    }

                    let can_send = !text_draft.trim().is_empty() && cfg.allow_send;

                    let has_ime_event_this_frame = ctx.input(|i| {
                        i.events
                            .iter()
                            .any(|ev| matches!(ev, egui::Event::Ime(_)))
                    });
                    if !cfg.ime_preedit_active && !has_ime_event_this_frame {
                        if text_resp.has_focus() {
                            let enter_pressed = ctx.input(|i| {
                                i.events.iter().any(|ev| {
                                    matches!(
                                        ev,
                                        egui::Event::Key {
                                            key: egui::Key::Enter,
                                            pressed: true,
                                            modifiers,
                                            ..
                                        } if !modifiers.shift
                                            && !modifiers.ctrl
                                            && !modifiers.alt
                                            && !modifiers.command
                                    )
                                })
                            });
                            if enter_pressed && can_send {
                                actions.push(HudAction::SendText);
                            }
                        }
                        let escape_pressed = ctx.input(|i| {
                            i.events.iter().any(|ev| {
                                matches!(
                                    ev,
                                    egui::Event::Key {
                                        key: egui::Key::Escape,
                                        pressed: true,
                                        ..
                                    }
                                )
                            })
                        });
                        if escape_pressed {
                            actions.push(HudAction::CloseTextInput);
                        }
                    }

                    ui.add_space(if cfg.compact { 2.0 } else { 4.0 });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let send_size = if cfg.compact {
                            Vec2::new(24.0, 20.0)
                        } else {
                            Vec2::new(26.0, 22.0)
                        };
                        let send_color = if can_send {
                            Color32::from_rgb(0x60, 0xA5, 0xFA)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 115)
                        };
                        if pill_button(
                            ui,
                            send_size,
                            can_send,
                            |painter, rect, ink| {
                                let icon_rect = Rect::from_center_size(
                                    rect.center(),
                                    Vec2::splat(if cfg.compact { 12.0 } else { 13.0 }),
                                );
                                paint_send_icon(painter, icon_rect, ink);
                            },
                            send_color,
                        ) {
                            actions.push(HudAction::SendText);
                        }

                        if !cfg.compact {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.label(
                                    RichText::new("Enter gửi · Shift+Enter xuống dòng")
                                        .size(9.5)
                                        .color(Color32::from_rgba_unmultiplied(255, 255, 255, 130)),
                                );
                            });
                        }
                    });
                });
        });

    composer_resp.response.rect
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

    #[test]
    fn status_dot_error_and_overlay_corner_mapping() {
        assert_eq!(
            status_dot_color(HudStatusTone::Error),
            Color32::from_rgb(0xDC, 0x26, 0x26)
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(crate::shell::OverlayCorner::TopRight),
            HudAnchor::TopRight
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(crate::shell::OverlayCorner::BottomRight),
            HudAnchor::BottomRight
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(crate::shell::OverlayCorner::BottomLeft),
            HudAnchor::BottomLeft
        );
        assert_eq!(
            overlay_corner_to_hud_anchor(crate::shell::OverlayCorner::TopLeft),
            HudAnchor::TopLeft
        );
        assert!(!HudAnchor::TopCenter.is_bottom());
        assert!(!HudAnchor::TopRight.is_bottom());
        assert!(HudAnchor::BottomRight.is_bottom());
        assert!(HudAnchor::BottomLeft.is_bottom());
        assert_eq!(HudAnchor::TopCenter.x_offset(6.0), 0.0);
        assert_eq!(HudAnchor::TopRight.x_offset(6.0), -6.0);
        assert_eq!(HudAnchor::BottomLeft.x_offset(6.0), 6.0);
    }

    #[test]
    fn composer_enter_is_gated_on_allow_send_and_non_blank_draft() {
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(480.0, 220.0)));
        let run_frame = |ctx: &egui::Context,
                         allow_send: bool,
                         focus: bool,
                         draft: &mut String,
                         events: Vec<egui::Event>| {
            let mut actions = Vec::new();
            let raw_input = egui::RawInput {
                screen_rect: screen,
                focused: true,
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw_input, |ctx| {
                let _ = draw_composer_area(
                    ctx,
                    &ComposerPanelConfig {
                        align: Align2::CENTER_TOP,
                        offset: Vec2::new(0.0, 8.0),
                        width: 440.0,
                        compact: false,
                        bg_alpha: 228,
                        hint_full: "Hint",
                        allow_send,
                        focus_text_input: focus,
                        ime_preedit_active: false,
                    },
                    draft,
                    &mut actions,
                );
            });
            actions
        };
        let enter_ev = |modifiers: egui::Modifiers| {
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };

        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);

        // Blank draft must not emit SendText even when allow_send == true.
        let mut blank = "   ".to_string();
        let _ = run_frame(&ctx, true, true, &mut blank, vec![]);
        let actions = run_frame(&ctx, true, false, &mut blank, enter_ev(egui::Modifiers::NONE));
        assert!(!actions.contains(&HudAction::SendText));

        // Non-empty draft with allow_send == false must not emit SendText.
        let mut draft = "Xin chào".to_string();
        let _ = run_frame(&ctx, false, true, &mut draft, vec![]);
        let actions = run_frame(&ctx, false, false, &mut draft, enter_ev(egui::Modifiers::NONE));
        assert!(!actions.contains(&HudAction::SendText));

        // Shift+Enter still inserts newline when allow_send == false.
        let actions = run_frame(&ctx, false, false, &mut draft, enter_ev(egui::Modifiers::SHIFT));
        assert!(actions.is_empty());
        assert!(draft.contains('\n'));

        // Escape still closes composer when allow_send == false.
        let actions = run_frame(
            &ctx,
            false,
            false,
            &mut draft,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(actions, vec![HudAction::CloseTextInput]);

        // Non-empty draft with allow_send == true emits SendText (refocus after Escape).
        let mut ready = "Gửi".to_string();
        let _ = run_frame(&ctx, true, true, &mut ready, vec![]);
        let actions = run_frame(&ctx, true, false, &mut ready, enter_ev(egui::Modifiers::NONE));
        assert_eq!(actions, vec![HudAction::SendText]);
    }
}
