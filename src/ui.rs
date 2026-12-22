use egui::{
    Align2, CentralPanel, Color32, FontFamily, FontId, Frame, Margin, Pos2, Sense, Stroke, Vec2,
};
use jiff::civil::Date;

use crate::calendar::CalendarMonth;

pub const CORNER_RADIUS: f64 = 14.0;
pub const WINDOW_WIDTH: f64 = 224.0;

const PADDING: f32 = 12.0;
const HEADER_HEIGHT: f32 = 22.0;
const HEADER_GAP: f32 = 8.0;
const WEEKDAY_HEIGHT: f32 = 18.0;
const WEEKDAY_GAP: f32 = 3.0;
const ROW_HEIGHT: f32 = 25.0;

fn font_regular(size: f32) -> FontId {
    FontId::proportional(size)
}

fn font_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn window_height(weeks: usize) -> f64 {
    let fixed = PADDING * 2.0 + HEADER_HEIGHT + HEADER_GAP + WEEKDAY_HEIGHT + WEEKDAY_GAP;
    (fixed + weeks as f32 * ROW_HEIGHT) as f64
}

pub fn render_calendar(
    ui: &mut egui::Ui,
    month: &mut CalendarMonth,
    today: Date,
    selected: &mut Option<Date>,
) {
    let panel_frame = Frame::NONE.inner_margin(Margin::same(PADDING as i8));

    CentralPanel::default_margins()
        .frame(panel_frame)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.spacing_mut().interact_size = Vec2::ZERO;

            let full_width = ui.available_width();
            let col_width = full_width / 7.0;

            // Symmetrical Swiss header: bare < on left, centered "Dec 2026" (click to jump to today), bare > on right
            let (header_rect, _) =
                ui.allocate_exact_size(Vec2::new(full_width, HEADER_HEIGHT), Sense::hover());

            let btn_size = Vec2::splat(HEADER_HEIGHT);
            let prev_rect = egui::Rect::from_min_size(
                Pos2::new(header_rect.left() + 2.0, header_rect.top()),
                btn_size,
            );
            let next_rect = egui::Rect::from_min_size(
                Pos2::new(header_rect.right() - 2.0 - HEADER_HEIGHT, header_rect.top()),
                btn_size,
            );
            let title_rect = egui::Rect::from_min_max(
                Pos2::new(prev_rect.right(), header_rect.top()),
                Pos2::new(next_rect.left(), header_rect.bottom()),
            );

            if nav_chevron(ui, prev_rect, "nav_prev", false) {
                *month = month.prev();
            }
            if nav_chevron(ui, next_rect, "nav_next", true) {
                *month = month.next();
            }

            let title_resp = ui.interact(title_rect, ui.id().with("month_title"), Sense::click());
            let title_color = if title_resp.hovered() {
                Color32::WHITE
            } else {
                Color32::from_white_alpha(245)
            };
            ui.painter().text(
                header_rect.center(),
                Align2::CENTER_CENTER,
                month.short_title(),
                font_semibold(13.5),
                title_color,
            );
            if title_resp.clicked() {
                *month = month.reset_to_today();
            }

            ui.add_space(HEADER_GAP);

            // Two-letter Swiss weekday headers (Mo Tu We Th Fr Sa Su)
            ui.horizontal(|ui| {
                for header in month.short_weekday_headers() {
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::new(col_width, WEEKDAY_HEIGHT), Sense::hover());
                    let color = if matches!(header, "Sa" | "Su") {
                        Color32::from_rgba_unmultiplied(255, 118, 108, 210)
                    } else {
                        Color32::from_white_alpha(145)
                    };
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        header,
                        font_medium(10.5),
                        color,
                    );
                }
            });

            ui.add_space(WEEKDAY_GAP);

            // Compact 4–6 week date grid
            let cell_size = Vec2::new(col_width, ROW_HEIGHT);
            let cells = month.cells();
            for week in cells.chunks(7) {
                ui.horizontal(|ui| {
                    for cell in week {
                        let (rect, response) = ui.allocate_exact_size(cell_size, Sense::click());
                        if response.clicked() {
                            if *selected == Some(cell.date) {
                                *selected = None;
                            } else {
                                *selected = Some(cell.date);
                            }
                        }

                        let is_today = cell.date == today;
                        let is_selected = *selected == Some(cell.date);

                        if is_selected && is_today {
                            ui.painter().circle_filled(
                                rect.center(),
                                10.8,
                                Color32::from_rgb(255, 69, 58),
                            );
                        } else if is_selected {
                            ui.painter().circle_filled(
                                rect.center(),
                                10.8,
                                Color32::from_white_alpha(230),
                            );
                        } else if is_today {
                            ui.painter().circle_filled(
                                rect.center(),
                                10.8,
                                Color32::from_rgba_unmultiplied(255, 69, 58, 26),
                            );
                            ui.painter().circle_stroke(
                                rect.center(),
                                10.8,
                                Stroke::new(1.3, Color32::from_rgb(255, 69, 58)),
                            );
                        } else if response.hovered() {
                            ui.painter().circle_filled(
                                rect.center(),
                                10.8,
                                Color32::from_white_alpha(30),
                            );
                        }

                        let (font, color) = if is_selected && is_today {
                            (font_semibold(12.0), Color32::WHITE)
                        } else if is_selected {
                            (font_semibold(12.0), Color32::from_rgb(20, 22, 28))
                        } else if is_today {
                            (font_semibold(12.0), Color32::WHITE)
                        } else if cell.in_month && cell.is_weekend() {
                            (
                                font_regular(12.0),
                                Color32::from_rgba_unmultiplied(255, 130, 120, 215),
                            )
                        } else if cell.in_month {
                            (font_regular(12.0), Color32::from_white_alpha(238))
                        } else {
                            (font_regular(12.0), Color32::from_white_alpha(100))
                        };

                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            cell.date.day().to_string(),
                            font,
                            color,
                        );
                    }
                });
            }
        });
}

fn nav_chevron(ui: &mut egui::Ui, rect: egui::Rect, id: &str, is_next: bool) -> bool {
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    if response.hovered() {
        ui.painter()
            .circle_filled(rect.center(), 10.5, Color32::from_white_alpha(28));
    }

    let c = rect.center();
    let dx = 2.2;
    let dy = 4.2;
    let (tip_x, tail_x) = if is_next {
        (c.x + dx, c.x - dx)
    } else {
        (c.x - dx, c.x + dx)
    };
    let color = if response.hovered() {
        Color32::WHITE
    } else {
        Color32::from_white_alpha(210)
    };
    let stroke = Stroke::new(1.5, color);
    ui.painter()
        .line_segment([Pos2::new(tail_x, c.y - dy), Pos2::new(tip_x, c.y)], stroke);
    ui.painter()
        .line_segment([Pos2::new(tip_x, c.y), Pos2::new(tail_x, c.y + dy)], stroke);

    response.clicked()
}
