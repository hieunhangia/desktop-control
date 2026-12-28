use egui::{Align, Align2, Color32, Id, Layout, Order, Pos2, Rect, RichText, Sense, Vec2};

pub use desktop_core::app_state::{compact_status_label, status_pill_label};
pub use desktop_ui::hud::{
    CLICK_THROUGH_ENV, ComposerPanelConfig, HudAction, HudOutput, HudStatusTone,
    click_through_from_env, compute_input_region_rects, configure_hud_fonts, draw_composer_area,
    draw_notice_banner_area, measure_text_width, paint_chat_toggle_button, paint_close_icon,
    paint_mic_icon, paint_move_corner_icon, paint_play_icon, paint_stop_icon,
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

const PILL_BG_ALPHA: u8 = 199;
const PILL_STROKE_ALPHA: u8 = 41;
const COMPOSER_BG_ALPHA: u8 = 226;
const COMPOSER_HINT_FULL: &str = "Nhập lệnh cho Gemini...";

pub struct HudViewState<'a> {
    pub status_kind: UiStatusKind,
    pub status_tone: UiStatusTone,
    pub tool_status_label: Option<&'a str>,
    pub connection: ConnectionPhase,
    pub mic_muted: bool,
    pub notice: Option<&'a NoticeBanner>,
    pub window_scale: theme::WindowScalePreset,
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
    let mut interactive_rects = Vec::with_capacity(5);
    let compact = state.window_scale.is_compact();
    let margin = if compact { 4.0 } else { 8.0 };
    let screen_rect = ctx.content_rect();

    // 1. Top-right action pill (rendered first so top-left knows the safe max width)
    let top_right_resp = egui::Area::new(Id::new("hud_top_right"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-margin, margin))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            let frame = if compact {
                pill_frame(3, 2, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            } else {
                pill_frame(4, 2, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            };
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact { 2.0 } else { 3.0 };

                    if state.show_corner_button {
                        if compact {
                            if pill_button(
                                ui,
                                Vec2::new(21.0, 17.0),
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
                            let total_w = 12.0 + 11.0 + 3.0 + text_w;
                            if pill_button(
                                ui,
                                Vec2::new(total_w, 21.0),
                                true,
                                |painter, rect, ink| {
                                    let icon_rect = Rect::from_center_size(
                                        Pos2::new(rect.left() + 6.0 + 5.5, rect.center().y),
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
                        Vec2::new(scale_text_w + 10.0, 17.0)
                    } else {
                        Vec2::new(scale_text_w + 12.0, 21.0)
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
                        Vec2::new(21.0, 17.0)
                    } else {
                        Vec2::new(24.0, 21.0)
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

    // 2. Top-left status pill (clamped so long tool labels never collide with top-right)
    let max_left_pill_w =
        (screen_rect.width() - top_right_resp.response.rect.width() - margin * 3.0).max(56.0);
    let top_left_resp = egui::Area::new(Id::new("hud_top_left"))
        .anchor(Align2::LEFT_TOP, Vec2::new(margin, margin))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(max_left_pill_w);
            let frame = if compact {
                pill_frame(6, 5, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            } else {
                pill_frame(7, 4, PILL_BG_ALPHA, PILL_STROKE_ALPHA)
            };
            frame.show(ui, |ui| {
                let inner_max_w = (max_left_pill_w - if compact { 12.0 } else { 14.0 }).max(24.0);
                ui.set_max_width(inner_max_w);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if state.status_kind == UiStatusKind::ToolRunning
                        && pill_button(
                            ui,
                            Vec2::new(if compact { 16.0 } else { 18.0 }, 16.0),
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
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            status_dot_color(hud_status_tone(state.status_tone)),
                        );
                        if !compact {
                            ui.add(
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
                });
            });
        });
    if !state.show_corner_button && top_left_resp.response.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    let drag_handle_rect = Some(top_left_resp.response.rect);
    interactive_rects.push(top_left_resp.response.rect);
    interactive_rects.push(top_right_resp.response.rect);

    // 3. Optional notice toast below top bar
    if let Some(notice) = state.notice {
        let top_y = if compact { margin + 27.0 } else { margin + 32.0 };
        let max_w = (screen_rect.width() - margin * 2.0).max(80.0);
        let notice_rect = draw_notice_banner_area(
            ctx,
            Align2::CENTER_TOP,
            Vec2::new(0.0, top_y),
            max_w,
            compact,
            9.0,
            notice,
            &mut actions,
        );
        interactive_rects.push(notice_rect);
    }

    // 4. Bottom-center control pill (Start/Stop + Mic)
    let bottom_resp = egui::Area::new(Id::new("hud_bottom_center"))
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -margin))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            pill_frame(6, 3, PILL_BG_ALPHA, PILL_STROKE_ALPHA).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let is_stopping = state.connection == ConnectionPhase::Stopping;
                    let is_idle = state.connection == ConnectionPhase::Idle;
                    let primary_enabled = !is_stopping;

                    if compact {
                        if pill_button(
                            ui,
                            Vec2::new(26.0, 22.0),
                            primary_enabled,
                            |painter, rect, ink| {
                                let icon_rect =
                                    Rect::from_center_size(rect.center(), Vec2::splat(12.0));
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
                        let text_w = measure_text_width(ui, primary_label, 12.0);
                        let total_w = 20.0 + 13.0 + 5.0 + text_w;
                        if pill_button(
                            ui,
                            Vec2::new(total_w, 26.0),
                            primary_enabled,
                            |painter, rect, ink| {
                                let icon_rect = Rect::from_center_size(
                                    Pos2::new(rect.left() + 10.0 + 6.5, rect.center().y),
                                    Vec2::splat(13.0),
                                );
                                if is_idle {
                                    paint_play_icon(painter, icon_rect, ink);
                                } else {
                                    paint_stop_icon(painter, icon_rect, ink);
                                }
                                painter.text(
                                    Pos2::new(icon_rect.right() + 5.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    primary_label,
                                    egui::FontId::proportional(12.0),
                                    ink,
                                );
                            },
                            Color32::WHITE,
                        ) {
                            actions.push(HudAction::ToggleSession);
                        }
                    }

                    let mic_enabled = !is_stopping;
                    let mic_base_color = if state.mic_muted {
                        Color32::from_rgb(0xFC, 0xA5, 0xA5)
                    } else {
                        Color32::WHITE
                    };

                    if compact {
                        if pill_button(
                            ui,
                            Vec2::new(26.0, 22.0),
                            mic_enabled,
                            |painter, rect, ink| {
                                let icon_rect =
                                    Rect::from_center_size(rect.center(), Vec2::splat(12.0));
                                paint_mic_icon(painter, icon_rect, ink, state.mic_muted);
                            },
                            mic_base_color,
                        ) {
                            actions.push(HudAction::ToggleMic);
                        }
                    } else {
                        let mic_label = if state.mic_muted { "Tắt mic" } else { "Mic" };
                        let text_w = measure_text_width(ui, mic_label, 12.0);
                        let total_w = 18.0 + 13.0 + 4.0 + text_w;
                        if pill_button(
                            ui,
                            Vec2::new(total_w, 26.0),
                            mic_enabled,
                            |painter, rect, ink| {
                                let icon_rect = Rect::from_center_size(
                                    Pos2::new(rect.left() + 9.0 + 6.5, rect.center().y),
                                    Vec2::splat(13.0),
                                );
                                paint_mic_icon(painter, icon_rect, ink, state.mic_muted);
                                painter.text(
                                    Pos2::new(icon_rect.right() + 4.0, rect.center().y),
                                    Align2::LEFT_CENTER,
                                    mic_label,
                                    egui::FontId::proportional(12.0),
                                    ink,
                                );
                            },
                            mic_base_color,
                        ) {
                            actions.push(HudAction::ToggleMic);
                        }
                    }

                    // Text-input toggle button next to Mic
                    let chat_btn_size = if compact {
                        Vec2::new(26.0, 22.0)
                    } else {
                        Vec2::new(28.0, 26.0)
                    };
                    if paint_chat_toggle_button(
                        ui,
                        chat_btn_size,
                        if compact { 12.0 } else { 14.0 },
                        state.text_input_open,
                    ) {
                        actions.push(HudAction::ToggleTextInput);
                    }
                });
            });
        });
    interactive_rects.push(bottom_resp.response.rect);

    // 5. Optional collapsible multiline text composer above bottom pill
    if state.text_input_open {
        let composer_offset_y = -(bottom_resp.response.rect.height() + margin + 6.0);
        let composer_w = (screen_rect.width() - margin * 2.0).clamp(116.0, 360.0);
        let composer_rect = draw_composer_area(
            ctx,
            &ComposerPanelConfig {
                align: Align2::CENTER_BOTTOM,
                offset: Vec2::new(0.0, composer_offset_y),
                width: composer_w,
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

    #[test]
    fn draw_hud_renders_cleanly_across_normal_compact_stopping_and_notice_states() {
        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);

        let notice = NoticeBanner {
            kind: NoticeKind::Warning,
            message: "Thông báo thử nghiệm tiếng Việt".to_string(),
        };

        let cases = [
            (
                theme::WindowScalePreset::OneX,
                ConnectionPhase::Idle,
                false,
                None,
                false,
            ),
            (
                theme::WindowScalePreset::Half,
                ConnectionPhase::Active,
                true,
                None,
                true,
            ),
            (
                theme::WindowScalePreset::OnePointThreeX,
                ConnectionPhase::Stopping,
                false,
                Some(&notice),
                false,
            ),
        ];

        for (scale, connection, mic_muted, notice_opt, show_corner) in cases {
            let (w, h) = scale.window_size_px();
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(w as f32, h as f32),
                )),
                ..Default::default()
            };

            let state = HudViewState {
                status_kind: UiStatusKind::Listening,
                status_tone: UiStatusTone::Listening,
                tool_status_label: None,
                connection,
                mic_muted,
                notice: notice_opt,
                window_scale: scale,
                show_corner_button: show_corner,
                text_input_open: false,
                focus_text_input: false,
                ime_preedit_active: false,
            };

            let mut draft = String::new();
            let mut hud_output = HudOutput::default();
            let output = ctx.run(raw_input, |ctx| {
                hud_output = draw_hud(ctx, &state, &mut draft);
            });

            assert!(hud_output.actions.is_empty());
            assert_eq!(
                hud_output.interactive_rects.len(),
                if notice_opt.is_some() { 4 } else { 3 }
            );
            assert!(hud_output.drag_handle_rect.is_some());
            assert!(
                !output.shapes.is_empty(),
                "draw_hud should emit non-empty shapes for scale {:?}",
                scale
            );
        }
    }

    #[test]
    fn draw_hud_composer_rect_does_not_overlap_bottom_pill() {
        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);

        for scale in [
            theme::WindowScalePreset::Half,
            theme::WindowScalePreset::OneX,
            theme::WindowScalePreset::TwoX,
        ] {
            let (w, h) = scale.window_size_px();
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(w as f32, h as f32),
                )),
                ..Default::default()
            };
            let state = HudViewState {
                status_kind: UiStatusKind::Idle,
                status_tone: UiStatusTone::Idle,
                tool_status_label: None,
                connection: ConnectionPhase::Idle,
                mic_muted: false,
                notice: None,
                window_scale: scale,
                show_corner_button: false,
                text_input_open: true,
                focus_text_input: true,
                ime_preedit_active: false,
            };
            let mut draft = "Xin chào".to_string();
            let mut hud_output = HudOutput::default();
            for _ in 0..2 {
                let frame_input = egui::RawInput {
                    screen_rect: raw_input.screen_rect,
                    ..Default::default()
                };
                let _ = ctx.run(frame_input, |ctx| {
                    hud_output = draw_hud(ctx, &state, &mut draft);
                });
            }
            assert_eq!(hud_output.interactive_rects.len(), 4);
            let bottom_rect = hud_output.interactive_rects[2];
            let composer_rect = hud_output.interactive_rects[3];
            assert!(
                composer_rect.bottom() <= bottom_rect.top(),
                "composer {composer_rect:?} must sit above bottom pill {bottom_rect:?} for scale {scale:?}"
            );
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
            window_scale: theme::WindowScalePreset::OneX,
            show_corner_button: false,
            text_input_open: true,
            focus_text_input: focus,
            ime_preedit_active: ime_preedit,
        };
        let screen = Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 320.0)));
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

    #[test]
    fn draw_hud_tool_status_pill_never_overlaps_top_right_pill() {
        let (w, h) = theme::WindowScalePreset::OneX.window_size_px();
        let screen = Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(w as f32, h as f32),
        ));

        for show_corner_button in [false, true] {
            let ctx = egui::Context::default();
            configure_hud_fonts(&ctx);

            let state = HudViewState {
                status_kind: UiStatusKind::ToolRunning,
                status_tone: UiStatusTone::Busy,
                tool_status_label: Some("Đang tra cứu thông tin..."),
                connection: ConnectionPhase::Active,
                mic_muted: false,
                notice: None,
                window_scale: theme::WindowScalePreset::OneX,
                show_corner_button,
                text_input_open: false,
                focus_text_input: false,
                ime_preedit_active: false,
            };

            let mut draft = String::new();
            let mut hud_output = HudOutput::default();
            for _ in 0..2 {
                let raw_input = egui::RawInput {
                    screen_rect: screen,
                    ..Default::default()
                };
                let _ = ctx.run(raw_input, |ctx| {
                    hud_output = draw_hud(ctx, &state, &mut draft);
                });
            }

            let top_left_rect = hud_output.interactive_rects[0];
            let top_right_rect = hud_output.interactive_rects[1];
            assert!(
                top_left_rect.right() <= top_right_rect.left() + 1.0,
                "top_left {top_left_rect:?} overlaps top_right {top_right_rect:?} (show_corner_button={show_corner_button})"
            );
        }
    }

    #[test]
    fn draw_hud_kill_switch_on_tool_running_registers_interactive_rects() {
        let ctx = egui::Context::default();
        configure_hud_fonts(&ctx);
        let state = HudViewState {
            status_kind: UiStatusKind::ToolRunning,
            status_tone: UiStatusTone::Busy,
            tool_status_label: Some("Đang chạy lệnh..."),
            connection: ConnectionPhase::Active,
            mic_muted: false,
            notice: None,
            window_scale: theme::WindowScalePreset::OneX,
            show_corner_button: false,
            text_input_open: false,
            focus_text_input: false,
            ime_preedit_active: false,
        };
        let mut draft = String::new();
        let mut out = HudOutput::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(260.0, 320.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw_input, |ctx| {
            out = draw_hud(ctx, &state, &mut draft);
        });
        assert!(out.interactive_rects.len() >= 3);
    }
}
