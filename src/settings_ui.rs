use egui::{
    Align2, CentralPanel, Color32, CornerRadius, Frame, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

use crate::calendar::WeekStart;
use crate::config::{Config, TopBarTitle};
use crate::renderer::{font_medium, font_regular, font_semibold};

pub const SETTINGS_WIDTH: f64 = 340.0;
pub const SETTINGS_HEIGHT: f64 = 322.0;

const H_PAD: f32 = 18.0;
const TITLEBAR_HEIGHT: f32 = 34.0;
const CARD_RADIUS: u8 = 10;
const ROW_HEIGHT: f32 = 38.0;

#[derive(Default)]
pub struct SettingsChange {
    pub config_changed: bool,
    pub login_item_toggled: Option<bool>,
}

/// Renders the macOS Settings window UI and returns which settings changed.
pub fn render_settings(
    ui: &mut egui::Ui,
    config: &mut Config,
    launch_at_login: &mut bool,
) -> SettingsChange {
    let before = config.clone();
    let mut login_item_toggled = None;

    CentralPanel::default_margins()
        .frame(Frame::NONE)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.spacing_mut().interact_size = Vec2::ZERO;

            let full_w = ui.available_width();

            // Transparent titlebar area with centered title aligned to traffic light
            let (tb_rect, _) =
                ui.allocate_exact_size(Vec2::new(full_w, TITLEBAR_HEIGHT), Sense::hover());
            ui.painter().text(
                tb_rect.center(),
                Align2::CENTER_CENTER,
                "Settings",
                font_semibold(13.0),
                Color32::from_white_alpha(235),
            );

            ui.add_space(4.0);

            // Body with horizontal padding
            let card_w = (full_w - H_PAD * 2.0).max(0.0);

            // --- MENU BAR section ---
            section_label(ui, full_w, "MENU BAR");
            ui.add_space(6.0);

            settings_card(ui, full_w, card_w, ROW_HEIGHT * 2.0 + 1.0, |ui, card| {
                // Row 1: Show calendar icon toggle
                let row1 = Rect::from_min_size(card.min, Vec2::new(card.width(), ROW_HEIGHT));
                row_label(ui, row1, "Show calendar icon");
                let toggle_rect = Rect::from_min_size(
                    Pos2::new(row1.right() - 14.0 - 36.0, row1.center().y - 10.0),
                    Vec2::new(36.0, 20.0),
                );
                if toggle_switch(ui, toggle_rect, "toggle_icon", config.show_icon) {
                    config.show_icon = !config.show_icon;
                    config.ensure_visible();
                }

                // Hairline divider between rows
                let div_y = row1.bottom();
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        Pos2::new(card.left() + 14.0, div_y),
                        Vec2::new(card.width() - 28.0, 1.0),
                    ),
                    0.0,
                    Color32::from_white_alpha(22),
                );

                // Row 2: Title display segmented control
                let row2 = Rect::from_min_size(
                    Pos2::new(card.left(), div_y + 1.0),
                    Vec2::new(card.width(), ROW_HEIGHT),
                );
                row_label(ui, row2, "Title");
                let seg_w = 186.0;
                let seg_rect = Rect::from_min_size(
                    Pos2::new(row2.right() - 12.0 - seg_w, row2.center().y - 12.0),
                    Vec2::new(seg_w, 24.0),
                );
                let title_opts = [
                    (TopBarTitle::None, "None"),
                    (TopBarTitle::Date, "Date"),
                    (TopBarTitle::DateTime, "Date & Time"),
                ];
                if let Some(next) =
                    segmented_control(ui, seg_rect, "seg_title", config.title, &title_opts)
                {
                    config.title = next;
                    if next == TopBarTitle::None {
                        config.show_icon = true;
                    }
                    config.ensure_visible();
                }
            });

            ui.add_space(16.0);

            // --- CALENDAR section ---
            section_label(ui, full_w, "CALENDAR");
            ui.add_space(6.0);

            settings_card(ui, full_w, card_w, ROW_HEIGHT, |ui, card| {
                row_label(ui, card, "Start week on");
                let seg_w = 136.0;
                let seg_rect = Rect::from_min_size(
                    Pos2::new(card.right() - 12.0 - seg_w, card.center().y - 12.0),
                    Vec2::new(seg_w, 24.0),
                );
                let week_opts = [(WeekStart::Monday, "Monday"), (WeekStart::Sunday, "Sunday")];
                if let Some(next) =
                    segmented_control(ui, seg_rect, "seg_week", config.week_start, &week_opts)
                {
                    config.week_start = next;
                }
            });

            ui.add_space(16.0);

            // --- GENERAL section ---
            section_label(ui, full_w, "GENERAL");
            ui.add_space(6.0);

            settings_card(ui, full_w, card_w, ROW_HEIGHT, |ui, card| {
                row_label(ui, card, "Launch at login");
                let toggle_rect = Rect::from_min_size(
                    Pos2::new(card.right() - 14.0 - 36.0, card.center().y - 10.0),
                    Vec2::new(36.0, 20.0),
                );
                if toggle_switch(ui, toggle_rect, "toggle_login", *launch_at_login) {
                    let next = !*launch_at_login;
                    *launch_at_login = next;
                    login_item_toggled = Some(next);
                }
            });
        });

    SettingsChange {
        config_changed: *config != before,
        login_item_toggled,
    }
}

fn section_label(ui: &mut egui::Ui, full_w: f32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full_w, 16.0), Sense::hover());
    ui.painter().text(
        Pos2::new(rect.left() + H_PAD + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font_medium(10.5),
        Color32::from_white_alpha(135),
    );
}

fn settings_card(
    ui: &mut egui::Ui,
    full_w: f32,
    card_w: f32,
    card_h: f32,
    draw_rows: impl FnOnce(&mut egui::Ui, Rect),
) {
    let (outer, _) = ui.allocate_exact_size(Vec2::new(full_w, card_h), Sense::hover());
    let card = Rect::from_min_size(
        Pos2::new(outer.left() + H_PAD, outer.top()),
        Vec2::new(card_w, card_h),
    );
    ui.painter().rect_filled(
        card,
        CornerRadius::same(CARD_RADIUS),
        Color32::from_white_alpha(16),
    );
    ui.painter().rect_stroke(
        card,
        CornerRadius::same(CARD_RADIUS),
        Stroke::new(1.0, Color32::from_white_alpha(26)),
        StrokeKind::Inside,
    );
    draw_rows(ui, card);
}

fn row_label(ui: &mut egui::Ui, row: Rect, text: &str) {
    ui.painter().text(
        Pos2::new(row.left() + 14.0, row.center().y),
        Align2::LEFT_CENTER,
        text,
        font_regular(12.5),
        Color32::from_white_alpha(238),
    );
}

fn toggle_switch(ui: &mut egui::Ui, rect: Rect, id: &str, on: bool) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let track_color = if on {
        Color32::from_rgb(255, 69, 58)
    } else if resp.hovered() {
        Color32::from_white_alpha(52)
    } else {
        Color32::from_white_alpha(36)
    };

    let r = rect.height() * 0.5;
    ui.painter()
        .rect_filled(rect, CornerRadius::same(r.round() as u8), track_color);

    let thumb_r = r - 2.0;
    let thumb_x = if on {
        rect.right() - r
    } else {
        rect.left() + r
    };
    ui.painter()
        .circle_filled(Pos2::new(thumb_x, rect.center().y), thumb_r, Color32::WHITE);

    resp.clicked()
}

fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    current: T,
    options: &[(T, &str)],
) -> Option<T> {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(7), Color32::from_white_alpha(18));

    let mut chosen = None;
    let pad = 2.0;
    let inner = rect.shrink(pad);

    // Weight segments slightly by label length so "Date & Time" never feels cramped
    let total_weight: f32 = options.iter().map(|(_, s)| (s.len() as f32).max(5.0)).sum();
    let mut x = inner.left();

    for (idx, (value, label)) in options.iter().enumerate() {
        let weight = (label.len() as f32).max(5.0);
        let seg_w = if idx + 1 == options.len() {
            inner.right() - x
        } else {
            inner.width() * (weight / total_weight)
        };
        let seg_rect =
            Rect::from_min_size(Pos2::new(x, inner.top()), Vec2::new(seg_w, inner.height()));
        x += seg_w;

        let resp = ui.interact(seg_rect, ui.scope_id().with((id, idx)), Sense::click());
        let selected = *value == current;

        if selected {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(5),
                Color32::from_white_alpha(48),
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(5),
                Color32::from_white_alpha(20),
            );
        }

        let (font, color) = if selected {
            (font_medium(11.5), Color32::WHITE)
        } else {
            (font_regular(11.5), Color32::from_white_alpha(175))
        };

        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font,
            color,
        );

        if resp.clicked() && !selected {
            chosen = Some(*value);
        }
    }

    chosen
}
