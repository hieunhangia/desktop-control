use desktop_platform::notice::NoticeBanner;
use desktop_ui::hud::{
    ComposerPanelConfig, HudAction, HudAnchor, HudOutput, HudStatusTone, draw_composer_area,
    draw_notice_banner_area, measure_text_width, paint_chat_toggle_button, paint_close_icon,
    paint_divider, paint_move_corner_icon, paint_stop_icon, pill_button, pill_frame,
    status_dot_color,
};
use egui::{
    Align2, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, RichText, Sense, Stroke,
    Vec2,
};

use crate::ui::app_state::{LogEntry, LogEntryKind};
use crate::ui::theme;

const PILL_BG_ALPHA: u8 = 212;
const PILL_STROKE_ALPHA: u8 = 48;
const PANEL_BG_ALPHA: u8 = 228;
const LOG_MAX_SCROLL_HEIGHT: f32 = 140.0;
const COMPOSER_HINT_FULL: &str = "Nhập lệnh điều khiển máy tính...";

pub struct PromptHudViewState<'a> {
    pub status_label: &'a str,
    pub status_tone: HudStatusTone,
    pub running: bool,
    pub cancelling: bool,
    pub notice: Option<&'a NoticeBanner>,
    pub logs: &'a [LogEntry],
    pub window_scale: theme::WindowScalePreset,
    pub anchor: HudAnchor,
    pub show_corner_button: bool,
    pub text_input_open: bool,
    pub focus_text_input: bool,
    pub ime_preedit_active: bool,
}

pub fn draw_hud(
    ctx: &egui::Context,
    state: &PromptHudViewState<'_>,
    text_draft: &mut String,
) -> HudOutput {
    let mut actions = Vec::new();
    let mut interactive_rects = Vec::with_capacity(4);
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

    // 1. Horizontal toolbar pill (no mic / voice session controls).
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

                    let status_scope = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let dot_hit_size = if compact {
                            Vec2::new(18.0, 20.0)
                        } else {
                            Vec2::splat(7.0)
                        };
                        let (dot_rect, _) = ui.allocate_exact_size(dot_hit_size, Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            status_dot_color(state.status_tone),
                        );
                        if !compact {
                            let label_max_w = 132.0;
                            ui.add_sized(
                                [label_max_w, 16.0],
                                egui::Label::new(
                                    RichText::new(state.status_label)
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

                    if state.running {
                        let stop_enabled = !state.cancelling;
                        let stop_color = Color32::from_rgb(0xFC, 0xA5, 0xA5);
                        if compact {
                            if pill_button(
                                ui,
                                Vec2::new(20.0, 20.0),
                                stop_enabled,
                                |painter, rect, ink| {
                                    let icon_rect =
                                        Rect::from_center_size(rect.center(), Vec2::splat(10.0));
                                    paint_stop_icon(painter, icon_rect, ink);
                                },
                                stop_color,
                            ) {
                                actions.push(HudAction::CancelActiveTools);
                            }
                        } else {
                            let stop_label = if state.cancelling {
                                "Đang dừng"
                            } else {
                                "Dừng"
                            };
                            let text_w = measure_text_width(ui, stop_label, 11.5);
                            let total_w = 14.0 + 11.0 + 4.0 + text_w;
                            if pill_button(
                                ui,
                                Vec2::new(total_w, 24.0),
                                stop_enabled,
                                |painter, rect, ink| {
                                    let icon_rect = Rect::from_center_size(
                                        Pos2::new(rect.left() + 7.0 + 5.5, rect.center().y),
                                        Vec2::splat(11.0),
                                    );
                                    paint_stop_icon(painter, icon_rect, ink);
                                    painter.text(
                                        Pos2::new(icon_rect.right() + 4.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        stop_label,
                                        egui::FontId::proportional(11.5),
                                        ink,
                                    );
                                },
                                stop_color,
                            ) {
                                actions.push(HudAction::CancelActiveTools);
                            }
                        }
                    }

                    paint_divider(ui, if compact { 12.0 } else { 14.0 });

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

    let panel_max_w = (screen_rect.width() - margin * 2.0).clamp(116.0, 508.0);
    let align = state.anchor.egui_align_for_bar();
    let x_offset = state.anchor.x_offset(margin);
    let show_log = !compact && !state.logs.is_empty();
    let allow_send = !state.running && !state.cancelling;

    // 2. Stack optional notice, step log, and composer without overlap.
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
        if show_log {
            let log_rect = draw_log_panel_area(
                ctx,
                align,
                Vec2::new(x_offset, cursor_y),
                panel_max_w,
                state.logs,
            );
            interactive_rects.push(log_rect);
            cursor_y += log_rect.height() + panel_gap;
        }
        if state.text_input_open {
            let composer_rect = draw_composer_area(
                ctx,
                &ComposerPanelConfig {
                    align,
                    offset: Vec2::new(x_offset, cursor_y),
                    width: panel_max_w,
                    compact,
                    bg_alpha: PANEL_BG_ALPHA,
                    hint_full: COMPOSER_HINT_FULL,
                    allow_send,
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
                    bg_alpha: PANEL_BG_ALPHA,
                    hint_full: COMPOSER_HINT_FULL,
                    allow_send,
                    focus_text_input: state.focus_text_input,
                    ime_preedit_active: state.ime_preedit_active,
                },
                text_draft,
                &mut actions,
            );
            interactive_rects.push(composer_rect);
            cursor_offset -= composer_rect.height() + panel_gap;
        }
        if show_log {
            let log_rect = draw_log_panel_area(
                ctx,
                align,
                Vec2::new(x_offset, cursor_offset),
                panel_max_w,
                state.logs,
            );
            interactive_rects.push(log_rect);
            cursor_offset -= log_rect.height() + panel_gap;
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

fn log_entry_style(kind: LogEntryKind) -> (&'static str, Color32) {
    match kind {
        LogEntryKind::User => ("Bạn", Color32::from_rgb(0x93, 0xC5, 0xFD)),
        LogEntryKind::Step => ("Bước", Color32::from_rgb(0xE5, 0xE7, 0xEB)),
        LogEntryKind::Reflection => ("Suy ngẫm", Color32::from_rgb(0xC4, 0xB5, 0xFD)),
        LogEntryKind::Tool => ("Công cụ", Color32::from_rgb(0xFC, 0xD3, 0x4D)),
        LogEntryKind::Note => ("Ghi chú", Color32::from_rgb(0xD1, 0xD5, 0xDB)),
        LogEntryKind::Result => ("Kết quả", Color32::from_rgb(0x6E, 0xE7, 0xB7)),
        LogEntryKind::Error => ("Lỗi", Color32::from_rgb(0xFC, 0xA5, 0xA5)),
    }
}

fn draw_log_panel_area(
    ctx: &egui::Context,
    align: Align2,
    offset: Vec2,
    width: f32,
    logs: &[LogEntry],
) -> Rect {
    let inner_w = (width - 16.0).max(80.0);
    let resp = egui::Area::new(Id::new("hud_step_log"))
        .anchor(align, offset)
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(width);
            Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(24, 22, 30, PILL_BG_ALPHA))
                .stroke(Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(255, 255, 255, PILL_STROKE_ALPHA),
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    egui::ScrollArea::vertical()
                        .id_salt("hud_step_log_scroll")
                        .max_height(LOG_MAX_SCROLL_HEIGHT)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            for entry in logs {
                                let (prefix, color) = log_entry_style(entry.kind);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{prefix}: {}", entry.text))
                                            .size(10.5)
                                            .color(color),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                });
        });

    resp.response.rect
}

#[cfg(test)]
mod tests {
    use desktop_platform::notice::NoticeKind;
    use desktop_ui::hud::configure_hud_fonts;

    use super::*;

    fn run_settled(
        ctx: &egui::Context,
        screen_w: u32,
        screen_h: u32,
        state: &PromptHudViewState<'_>,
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
    fn draw_hud_stacks_toolbar_notice_log_and_composer_without_overlap() {
        let notice = NoticeBanner {
            kind: NoticeKind::Warning,
            message: "Thông báo thử nghiệm".to_string(),
        };
        let logs = vec![
            LogEntry {
                kind: LogEntryKind::User,
                text: "Mở cài đặt hệ thống".to_string(),
            },
            LogEntry {
                kind: LogEntryKind::Reflection,
                text: "[B2] Đã thấy biểu tượng bánh răng".to_string(),
            },
            LogEntry {
                kind: LogEntryKind::Tool,
                text: "✓ click_screen: ok".to_string(),
            },
        ];

        for anchor in [
            HudAnchor::TopCenter,
            HudAnchor::TopRight,
            HudAnchor::BottomRight,
            HudAnchor::BottomLeft,
        ] {
            let ctx = egui::Context::default();
            configure_hud_fonts(&ctx);
            let scale = theme::WindowScalePreset::Normal;
            let (w, h) = scale.window_size_px(true, true, true);
            let state = PromptHudViewState {
                status_label: "Bước 2/20",
                status_tone: HudStatusTone::Busy,
                running: true,
                cancelling: false,
                notice: Some(&notice),
                logs: &logs,
                window_scale: scale,
                anchor,
                show_corner_button: anchor != HudAnchor::TopCenter,
                text_input_open: true,
                focus_text_input: false,
                ime_preedit_active: false,
            };
            let mut draft = String::new();
            let out = run_settled(&ctx, w, h, &state, &mut draft);

            assert_eq!(out.interactive_rects.len(), 4);
            let r0 = out.interactive_rects[0]; // toolbar
            let r1 = out.interactive_rects[1];
            let r2 = out.interactive_rects[2];
            let r3 = out.interactive_rects[3];

            if !anchor.is_bottom() {
                assert!(r0.bottom() <= r1.top() + 0.5, "{anchor:?}: {r0:?} vs {r1:?}");
                assert!(r1.bottom() <= r2.top() + 0.5, "{anchor:?}: {r1:?} vs {r2:?}");
                assert!(r2.bottom() <= r3.top() + 0.5, "{anchor:?}: {r2:?} vs {r3:?}");
            } else {
                assert!(r1.bottom() <= r0.top() + 0.5, "{anchor:?}: {r1:?} vs {r0:?}");
                assert!(r2.bottom() <= r1.top() + 0.5, "{anchor:?}: {r2:?} vs {r1:?}");
                assert!(r3.bottom() <= r2.top() + 0.5, "{anchor:?}: {r3:?} vs {r2:?}");
            }
        }
    }

    #[test]
    fn draw_hud_compact_mode_fits_toolbar_within_bounds() {
        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);
        let scale = theme::WindowScalePreset::Compact;
        let (w, h) = scale.window_size_px(false, false, true);
        let logs = vec![LogEntry {
            kind: LogEntryKind::User,
            text: "ẩn trong chế độ gọn".to_string(),
        }];
        let state = PromptHudViewState {
            status_label: "Bước 3/20",
            status_tone: HudStatusTone::Busy,
            running: true,
            cancelling: false,
            notice: None,
            logs: &logs,
            window_scale: scale,
            anchor: HudAnchor::TopRight,
            show_corner_button: true,
            text_input_open: false,
            focus_text_input: false,
            ime_preedit_active: false,
        };
        let mut draft = String::new();
        let out = run_settled(&ctx, w, h, &state, &mut draft);

        assert_eq!(out.interactive_rects.len(), 1);
        let bar = out.interactive_rects[0];
        assert!(bar.left() >= -1.0 && bar.right() <= w as f32 + 1.0, "{bar:?} overflows {w}");
        assert!(bar.top() >= -1.0 && bar.bottom() <= h as f32 + 1.0, "{bar:?} overflows {h}");
        let grip = out.drag_handle_rect.expect("drag handle");
        assert!(grip.width() >= 18.0 && grip.height() >= 20.0, "compact grip too small: {grip:?}");
    }

    #[test]
    fn draw_hud_long_multiline_notice_keeps_all_panels_non_overlapping_and_in_bounds() {
        let long_notice = NoticeBanner {
            kind: NoticeKind::Error,
            message: (0..20)
                .map(|i| format!("Dòng lỗi chi tiết số {i}: không thể kết nối tới dịch vụ LLM nền."))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        let logs = vec![
            LogEntry {
                kind: LogEntryKind::User,
                text: "Mở cài đặt hệ thống".to_string(),
            },
            LogEntry {
                kind: LogEntryKind::Error,
                text: "Lỗi kết nối máy chủ".to_string(),
            },
        ];

        for anchor in [HudAnchor::TopCenter, HudAnchor::BottomRight] {
            let ctx = egui::Context::default();
            configure_hud_fonts(&ctx);
            let scale = theme::WindowScalePreset::Normal;
            let (w, h) = scale.window_size_px(true, true, true);
            let state = PromptHudViewState {
                status_label: "Lỗi",
                status_tone: HudStatusTone::Error,
                running: false,
                cancelling: false,
                notice: Some(&long_notice),
                logs: &logs,
                window_scale: scale,
                anchor,
                show_corner_button: anchor != HudAnchor::TopCenter,
                text_input_open: true,
                focus_text_input: false,
                ime_preedit_active: false,
            };
            let mut draft = String::new();
            let out = run_settled(&ctx, w, h, &state, &mut draft);

            assert_eq!(out.interactive_rects.len(), 4);
            for (idx, r) in out.interactive_rects.iter().enumerate() {
                assert!(
                    r.left() >= -1.0
                        && r.right() <= w as f32 + 1.0
                        && r.top() >= -1.0
                        && r.bottom() <= h as f32 + 1.0,
                    "{anchor:?} panel {idx} {r:?} out of bounds ({w}x{h})"
                );
            }
            let r0 = out.interactive_rects[0];
            let r1 = out.interactive_rects[1];
            let r2 = out.interactive_rects[2];
            let r3 = out.interactive_rects[3];
            if !anchor.is_bottom() {
                assert!(r0.bottom() <= r1.top() + 0.5, "{anchor:?}: {r0:?} vs {r1:?}");
                assert!(r1.bottom() <= r2.top() + 0.5, "{anchor:?}: {r1:?} vs {r2:?}");
                assert!(r2.bottom() <= r3.top() + 0.5, "{anchor:?}: {r2:?} vs {r3:?}");
            } else {
                assert!(r1.bottom() <= r0.top() + 0.5, "{anchor:?}: {r1:?} vs {r0:?}");
                assert!(r2.bottom() <= r1.top() + 0.5, "{anchor:?}: {r2:?} vs {r1:?}");
                assert!(r3.bottom() <= r2.top() + 0.5, "{anchor:?}: {r3:?} vs {r2:?}");
            }
        }
    }
}
