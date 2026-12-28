use egui::{Align2, Color32, Id, Order, Pos2, Rect, RichText, Sense, Vec2};

pub use desktop_core::app_state::{compact_status_label, status_pill_label};
pub use desktop_ui::hud::{
    CLICK_THROUGH_ENV, ComposerPanelConfig, HudAction, HudOutput, HudStatusTone,
    click_through_from_env, compute_input_region_rects, configure_hud_fonts, draw_composer_area,
    draw_notice_banner_area, measure_text_width, paint_chat_toggle_button, paint_close_icon,
    paint_divider, paint_mic_icon, paint_move_corner_icon, paint_play_icon, paint_stop_icon,
    parse_click_through_with, pill_button, pill_frame, point_in_interactive_rects,
    status_dot_color,
};

fn hud_status_tone(tone: UiStatusTone) -> HudStatusTone {
    match tone {
        UiStatusTone::Idle => HudStatusTone::Idle,
        UiStatusTone::Connecting => HudStatusTone::Connecting,
        UiStatusTone::Listening => HudStatusTone::Active,
        UiStatusTone::Speaking => HudStatusTone::Speaking,
        UiStatusTone::Busy => HudStatusTone::Busy,
        UiStatusTone::Muted => HudStatusTone::Muted,
        UiStatusTone::Stopping => HudStatusTone::Stopping,
    }
}

use crate::ui::controller::NoticeBanner;
use crate::ui::theme;
use live_session::ui_state::{ConnectionPhase, UiStatusKind, UiStatusTone};

const PILL_BG_ALPHA: u8 = 212;
const PILL_STROKE_ALPHA: u8 = 48;
const COMPOSER_BG_ALPHA: u8 = 228;
const COMPOSER_HINT_FULL: &str = "Nhập lệnh cho trợ lý...";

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

pub struct HudViewState<'a> {
    pub status_kind: UiStatusKind,
    pub status_tone: UiStatusTone,
    pub tool_status_label: Option<&'a str>,
    pub connection: ConnectionPhase,
    pub mic_muted: bool,
    pub notice: Option<&'a NoticeBanner>,
    pub window_scale: theme::WindowScalePreset,
    pub anchor: HudAnchor,
    pub show_corner_button: bool,
    pub text_input_open: bool,
    pub focus_text_input: bool,
    pub ime_preedit_active: bool,
}

pub fn draw_hud(
    ctx: &egui::Context,
    state: &HudViewState<'_>,
    text_draft: &mut String,
) -> HudOutput {
    let mut actions = Vec::new();
    let mut interactive_rects = Vec::with_capacity(3);
    let mut drag_handle_rect = None;

    let compact = state.window_scale.is_compact();
    let margin = if compact { 4.0 } else { 6.0 };
    let panel_gap = 6.0;
    let screen_rect = ctx.content_rect();
    let bar_y = if state.anchor.is_bottom() {
        -margin
    } else {
        margin
    };
    let bar_max_w = (screen_rect.width() - margin * 2.0).max(160.0);

    // 1. Unified horizontal toolbar pill: status + all controls standing side-by-side.
    let toolbar_resp = egui::Area::new(Id::new("hud_toolbar"))
        .anchor(
            state.anchor.egui_align_for_bar(),
            Vec2::new(state.anchor.x_offset(margin), bar_y),
        )
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(bar_max_w);
            let frame = if compact {
                pill_frame(6, 4, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            } else {
                pill_frame(8, 5, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            };
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact { 3.0 } else { 5.0 };

                    // Status segment (also serves as drag handle on non-layer-shell windows).
                    let status_scope = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            status_dot_color(hud_status_tone(state.status_tone)),
                        );
                        if !compact {
                            let label_max_w = 108.0;
                            ui.add_sized(
                                [label_max_w, 16.0],
                                egui::Label::new(
                                    RichText::new(status_pill_label(
                                        state.status_kind,
                                        state.tool_status_label,
                                    ))
                                    .size(11.0)
                                    .color(Color32::WHITE),
                                )
                                .truncate(),
                            );
                        }
                    });
                    if !state.show_corner_button && status_scope.response.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    drag_handle_rect = Some(status_scope.response.rect);

                    // Cancel active tools button (only visible when ToolRunning).
                    if state.status_kind == UiStatusKind::ToolRunning
                        && pill_button(
                            ui,
                            Vec2::new(
                                if compact { 18.0 } else { 20.0 },
                                if compact { 18.0 } else { 20.0 },
                            ),
                            true,
                            |painter, rect, ink| {
                                let icon_rect =
                                    Rect::from_center_size(rect.center(), Vec2::splat(9.0));
                                paint_stop_icon(painter, icon_rect, ink);
                            },
                            Color32::from_rgb(0xFC, 0xA5, 0xA5),
                        )
                    {
                        actions.push(HudAction::CancelActiveTools);
                    }

                    paint_divider(ui, if compact { 12.0 } else { 14.0 });

                    // Primary Start / Stop / Cancel button.
                    let is_stopping = state.connection == ConnectionPhase::Stopping;
                    let is_idle = state.connection == ConnectionPhase::Idle;
                    let primary_enabled = !is_stopping;

                    if compact {
                        if pill_button(
                            ui,
                            Vec2::new(22.0, 20.0),
                            primary_enabled,
                            |painter, rect, ink| {
                                let icon_rect =
                                    Rect::from_center_size(rect.center(), Vec2::splat(11.0));
                                if is_idle {
                                    paint_play_icon(painter, icon_rect, ink);
                                } else {
                                    paint_stop_icon(painter, icon_rect, ink);
                                }
                            },
                            Color32::WHITE,
                        ) {
                            actions.push(HudAction::ToggleSession);
                        }
                    } else {
                        let primary_label = match state.connection {
                            ConnectionPhase::Idle => "Bắt đầu",
                            ConnectionPhase::Connecting => "Hủy",
                            ConnectionPhase::Stopping => "Đang dừng",
                            ConnectionPhase::Active => "Dừng",
                        };
                        let text_w = measure_text_width(ui, primary_label, 11.5);
                        let total_w = 16.0 + 12.0 + 4.0 + text_w;
                        if pill_button(
                            ui,
                            Vec2::new(total_w, 24.0),
                            primary_enabled,
                            |painter, rect, ink| {
                                let icon_rect = Rect::from_center_size(
                                    Pos2::new(rect.left() + 8.0 + 6.0, rect.center().y),
                                    Vec2::splat(12.0),
                                );
                                if is_idle {
                                    paint_play_icon(painter, icon_rect, ink);
                                } else {
                                    paint_stop_icon(painter, icon_rect, ink);
                                }
                                painter.text(
                                    Pos2::new(icon_rect.right() + 4.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    primary_label,
                                    egui::FontId::proportional(11.5),
                                    ink,
                                );
                            },
                            Color32::WHITE,
                        ) {
                            actions.push(HudAction::ToggleSession);
                        }
                    }

                    // Mic toggle button.
                    let mic_enabled = !is_stopping;
                    let mic_base_color = if state.mic_muted {
                        Color32::from_rgb(0xFC, 0xA5, 0xA5)
                    } else {
                        Color32::WHITE
                    };

                    if compact {
                        if pill_button(
                            ui,
                            Vec2::new(22.0, 20.0),
                            mic_enabled,
                            |painter, rect, ink| {
                                let icon_rect =
                                    Rect::from_center_size(rect.center(), Vec2::splat(11.0));
                                paint_mic_icon(painter, icon_rect, ink, state.mic_muted);
                            },
                            mic_base_color,
                        ) {
                            actions.push(HudAction::ToggleMic);
                        }
                    } else {
                        let mic_label = if state.mic_muted { "Tắt mic" } else { "Mic" };
                        let text_w = measure_text_width(ui, mic_label, 11.5);
                        let total_w = 14.0 + 12.0 + 4.0 + text_w;
                        if pill_button(
                            ui,
                            Vec2::new(total_w, 24.0),
                            mic_enabled,
                            |painter, rect, ink| {
                                let icon_rect = Rect::from_center_size(
                                    Pos2::new(rect.left() + 7.0 + 6.0, rect.center().y),
                                    Vec2::splat(12.0),
                                );
                                paint_mic_icon(painter, icon_rect, ink, state.mic_muted);
                                painter.text(
                                    Pos2::new(icon_rect.right() + 4.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    mic_label,
                                    egui::FontId::proportional(11.5),
                                    ink,
                                );
                            },
                            mic_base_color,
                        ) {
                            actions.push(HudAction::ToggleMic);
                        }
                    }

                    // Text-input toggle button.
                    let chat_btn_size = if compact {
                        Vec2::new(22.0, 20.0)
                    } else {
                        Vec2::new(26.0, 24.0)
                    };
                    if paint_chat_toggle_button(
                        ui,
                        chat_btn_size,
                        if compact { 11.0 } else { 13.0 },
                        state.text_input_open,
                    ) {
                        actions.push(HudAction::ToggleTextInput);
                    }

                    paint_divider(ui, if compact { 12.0 } else { 14.0 });

                    // Optional Wayland corner cycle button.
                    if state.show_corner_button {
                        if compact {
                            if pill_button(
                                ui,
                                Vec2::new(21.0, 20.0),
                                true,
                                |painter, rect, ink| {
                                    let icon_rect =
                                        Rect::from_center_size(rect.center(), Vec2::splat(11.0));
                                    paint_move_corner_icon(painter, icon_rect, ink);
                                },
                                Color32::WHITE,
                            ) {
                                actions.push(HudAction::CycleCorner);
                            }
                        } else {
                            let label = "Đổi góc";
                            let text_w = measure_text_width(ui, label, 11.0);
                            let total_w = 10.0 + 11.0 + 3.0 + text_w;
                            if pill_button(
                                ui,
                                Vec2::new(total_w, 22.0),
                                true,
                                |painter, rect, ink| {
                                    let icon_rect = Rect::from_center_size(
                                        Pos2::new(rect.left() + 5.0 + 5.5, rect.center().y),
                                        Vec2::splat(11.0),
                                    );
                                    paint_move_corner_icon(painter, icon_rect, ink);
                                    painter.text(
                                        Pos2::new(icon_rect.right() + 3.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        egui::FontId::proportional(11.0),
                                        ink,
                                    );
                                },
                                Color32::WHITE,
                            ) {
                                actions.push(HudAction::CycleCorner);
                            }
                        }
                    }

                    // Compact / Normal toggle button.
                    let scale_label = state.window_scale.label();
                    let scale_font_size = if compact { 10.0 } else { 11.0 };
                    let scale_text_w = measure_text_width(ui, scale_label, scale_font_size);
                    let scale_size = if compact {
                        Vec2::new(scale_text_w + 10.0, 20.0)
                    } else {
                        Vec2::new(scale_text_w + 12.0, 22.0)
                    };
                    if pill_button(
                        ui,
                        scale_size,
                        true,
                        |painter, rect, ink| {
                            painter.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                scale_label,
                                egui::FontId::proportional(scale_font_size),
                                ink,
                            );
                        },
                        Color32::WHITE,
                    ) {
                        actions.push(HudAction::CycleWindowScale);
                    }

                    // Close button.
                    let close_icon_size = if compact { 11.0 } else { 12.0 };
                    let close_btn_size = if compact {
                        Vec2::new(21.0, 20.0)
                    } else {
                        Vec2::new(24.0, 22.0)
                    };
                    if pill_button(
                        ui,
                        close_btn_size,
                        true,
                        |painter, rect, ink| {
                            let icon_rect = Rect::from_center_size(
                                rect.center(),
                                Vec2::splat(close_icon_size),
                            );
                            paint_close_icon(painter, icon_rect, ink);
                        },
                        Color32::WHITE,
                    ) {
                        actions.push(HudAction::CloseWindow);
                    }
                });
            });
        });

    let toolbar_rect = toolbar_resp.response.rect;
    interactive_rects.push(toolbar_rect);

    let panel_max_w = (screen_rect.width() - margin * 2.0).clamp(116.0, 496.0);
    let align = state.anchor.egui_align_for_bar();
    let x_offset = state.anchor.x_offset(margin);

    // 2. Stack optional notice & text composer relative to toolbar without overlap.
    if !state.anchor.is_bottom() {
        let mut cursor_y = margin + toolbar_rect.height() + panel_gap;
        if let Some(notice) = state.notice {
            let notice_rect = draw_notice_banner_area(
                ctx,
                align,
                Vec2::new(x_offset, cursor_y),
                panel_max_w,
                compact,
                9.5,
                notice,
                &mut actions,
            );
            interactive_rects.push(notice_rect);
            cursor_y += notice_rect.height() + panel_gap;
        }
        if state.text_input_open {
            let composer_rect = draw_composer_area(
                ctx,
                &ComposerPanelConfig {
                    align,
                    offset: Vec2::new(x_offset, cursor_y),
                    width: panel_max_w,
                    compact,
                    bg_alpha: COMPOSER_BG_ALPHA,
                    hint_full: COMPOSER_HINT_FULL,
                    allow_send: state.connection != ConnectionPhase::Stopping,
                    focus_text_input: state.focus_text_input,
                    ime_preedit_active: state.ime_preedit_active,
                },
                text_draft,
                &mut actions,
            );
            interactive_rects.push(composer_rect);
        }
    } else {
        let mut cursor_offset = -(margin + toolbar_rect.height() + panel_gap);
        if state.text_input_open {
            let composer_rect = draw_composer_area(
                ctx,
                &ComposerPanelConfig {
                    align,
                    offset: Vec2::new(x_offset, cursor_offset),
                    width: panel_max_w,
                    compact,
                    bg_alpha: COMPOSER_BG_ALPHA,
                    hint_full: COMPOSER_HINT_FULL,
                    allow_send: state.connection != ConnectionPhase::Stopping,
                    focus_text_input: state.focus_text_input,
                    ime_preedit_active: state.ime_preedit_active,
                },
                text_draft,
                &mut actions,
            );
            interactive_rects.push(composer_rect);
            cursor_offset -= composer_rect.height() + panel_gap;
        }
        if let Some(notice) = state.notice {
            let notice_rect = draw_notice_banner_area(
                ctx,
                align,
                Vec2::new(x_offset, cursor_offset),
                panel_max_w,
                compact,
                9.5,
                notice,
                &mut actions,
            );
            interactive_rects.push(notice_rect);
        }
    }

    HudOutput {
        actions,
        interactive_rects,
        drag_handle_rect,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::controller::NoticeKind;

    fn run_settled(
        ctx: &egui::Context,
        screen_w: u32,
        screen_h: u32,
        state: &HudViewState<'_>,
        draft: &mut String,
    ) -> HudOutput {
        let mut out = HudOutput::default();
        for _ in 0..2 {
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(screen_w as f32, screen_h as f32),
                )),
                ..Default::default()
            };
            let _ = ctx.run(raw_input, |ctx| {
                out = draw_hud(ctx, state, draft);
            });
        }
        out
    }

    #[test]
    fn draw_hud_renders_unified_horizontal_toolbar_across_modes_and_bounds() {
        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);

        for (scale, show_corner, status_kind, tool_label) in [
            (
                theme::WindowScalePreset::Normal,
                false,
                UiStatusKind::Idle,
                None,
            ),
            (
                theme::WindowScalePreset::Normal,
                true,
                UiStatusKind::ToolRunning,
                Some("Đang tra cứu thông tin rất dài trên internet..."),
            ),
            (
                theme::WindowScalePreset::Compact,
                false,
                UiStatusKind::Listening,
                None,
            ),
            (
                theme::WindowScalePreset::Compact,
                true,
                UiStatusKind::ToolRunning,
                Some("Đang chạy..."),
            ),
        ] {
            let (w, h) = scale.window_size_px(false, false);
            let state = HudViewState {
                status_kind,
                status_tone: UiStatusTone::Busy,
                tool_status_label: tool_label,
                connection: ConnectionPhase::Active,
                mic_muted: false,
                notice: None,
                window_scale: scale,
                anchor: HudAnchor::TopCenter,
                show_corner_button: show_corner,
                text_input_open: false,
                focus_text_input: false,
                ime_preedit_active: false,
            };
            let mut draft = String::new();
            let out = run_settled(&ctx, w, h, &state, &mut draft);

            assert_eq!(out.interactive_rects.len(), 1);
            assert!(out.drag_handle_rect.is_some());
            let bar = out.interactive_rects[0];
            assert!(
                bar.left() >= -1.0 && bar.right() <= w as f32 + 1.0,
                "toolbar {bar:?} overflows width {w} for scale {scale:?}, show_corner={show_corner}"
            );
            assert!(
                bar.top() >= -1.0 && bar.bottom() <= h as f32 + 1.0,
                "toolbar {bar:?} overflows height {h} for scale {scale:?}, show_corner={show_corner}"
            );
        }
    }

    #[test]
    fn draw_hud_notice_and_composer_never_overlap_for_top_and_bottom_anchors() {
        let notice = NoticeBanner {
            kind: NoticeKind::Warning,
            message: "Thông báo thử nghiệm tiếng Việt".to_string(),
        };

        for anchor in [
            HudAnchor::TopCenter,
            HudAnchor::TopRight,
            HudAnchor::BottomRight,
            HudAnchor::BottomLeft,
        ] {
            let ctx = egui::Context::default();
            configure_hud_fonts(&ctx);
            let scale = theme::WindowScalePreset::Normal;
            let (w, h) = scale.window_size_px(true, true);
            let state = HudViewState {
                status_kind: UiStatusKind::Listening,
                status_tone: UiStatusTone::Listening,
                tool_status_label: None,
                connection: ConnectionPhase::Active,
                mic_muted: false,
                notice: Some(&notice),
                window_scale: scale,
                anchor,
                show_corner_button: anchor != HudAnchor::TopCenter,
                text_input_open: true,
                focus_text_input: true,
                ime_preedit_active: false,
            };
            let mut draft = "Xin chào".to_string();
            let out = run_settled(&ctx, w, h, &state, &mut draft);

            assert_eq!(out.interactive_rects.len(), 3);
            let r0 = out.interactive_rects[0]; // toolbar
            let r1 = out.interactive_rects[1]; // notice (top) or composer (bottom)
            let r2 = out.interactive_rects[2]; // composer (top) or notice (bottom)
            if !anchor.is_bottom() {
                assert!(
                    r0.bottom() <= r1.top() + 0.5,
                    "top anchor {anchor:?}: toolbar {r0:?} overlaps panel1 {r1:?}"
                );
                assert!(
                    r1.bottom() <= r2.top() + 0.5,
                    "top anchor {anchor:?}: panel1 {r1:?} overlaps panel2 {r2:?}"
                );
            } else {
                assert!(
                    r1.bottom() <= r0.top() + 0.5,
                    "bottom anchor {anchor:?}: panel1 {r1:?} overlaps toolbar {r0:?}"
                );
                assert!(
                    r2.bottom() <= r1.top() + 0.5,
                    "bottom anchor {anchor:?}: panel2 {r2:?} overlaps panel1 {r1:?}"
                );
            }
        }
    }

    #[test]
    fn draw_hud_composer_enter_shift_enter_escape_and_ime_guard() {
        let make_state = |focus: bool, ime_preedit: bool| HudViewState {
            status_kind: UiStatusKind::Listening,
            status_tone: UiStatusTone::Listening,
            tool_status_label: None,
            connection: ConnectionPhase::Active,
            mic_muted: false,
            notice: None,
            window_scale: theme::WindowScalePreset::Normal,
            anchor: HudAnchor::TopCenter,
            show_corner_button: false,
            text_input_open: true,
            focus_text_input: focus,
            ime_preedit_active: ime_preedit,
        };
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(510.0, 180.0)));
        let run_frame = |ctx: &egui::Context,
                         state: &HudViewState<'_>,
                         draft: &mut String,
                         events: Vec<egui::Event>| {
            let raw_input = egui::RawInput {
                screen_rect: screen,
                focused: true,
                events,
                ..Default::default()
            };
            let mut hud_output = HudOutput::default();
            let _ = ctx.run(raw_input, |ctx| {
                hud_output = draw_hud(ctx, state, draft);
            });
            hud_output.actions
        };

        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);
        let mut draft = "Chào".to_string();
        let _ = run_frame(&ctx, &make_state(true, false), &mut draft, vec![]);

        let actions = run_frame(
            &ctx,
            &make_state(false, false),
            &mut draft,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(actions, vec![HudAction::SendText]);
        assert!(!draft.contains('\n'));

        let actions = run_frame(
            &ctx,
            &make_state(false, false),
            &mut draft,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        assert!(actions.is_empty());
        assert!(draft.contains('\n'));

        let actions = run_frame(
            &ctx,
            &make_state(false, true),
            &mut draft,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!actions.contains(&HudAction::SendText));

        let actions = run_frame(
            &ctx,
            &make_state(false, false),
            &mut draft,
            vec![
                egui::Event::Ime(egui::ImeEvent::Commit("tiếng".to_string())),
                egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: Some(egui::Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(!actions.contains(&HudAction::SendText));

        let actions = run_frame(
            &ctx,
            &make_state(false, true),
            &mut draft,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!actions.contains(&HudAction::CloseTextInput));

        let actions = run_frame(
            &ctx,
            &make_state(false, false),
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
    }
}
