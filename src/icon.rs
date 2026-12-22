use std::sync::{Arc, Mutex, OnceLock};

use egui::Color32;
use egui::epaint::text::{
    FontData, FontDefinitions, FontFamily, FontId, FontTweak, Fonts, TextOptions, VariationCoords,
};
use tray_icon::Icon;

const ICON_PX: u32 = 40; // 20x20 pt @ 2x Retina
const ICON_SCALE: f64 = 2.0;

static ICON_FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();

fn icon_fonts() -> &'static Mutex<Fonts> {
    ICON_FONTS.get_or_init(|| {
        let mut defs = FontDefinitions::empty();
        if let Some(bytes) = crate::renderer::sf_font_bytes() {
            let mut data = FontData::from_static(bytes);
            data.tweak = FontTweak {
                coords: VariationCoords::new([(b"wght", 700.0), (b"opsz", 17.0)]),
                ..Default::default()
            };
            defs.font_data.insert("sf_bold".into(), Arc::new(data));
            defs.families
                .insert(FontFamily::Proportional, vec!["sf_bold".into()]);
        }
        if defs.font_data.is_empty() {
            defs = FontDefinitions::default();
        }

        let options = TextOptions {
            max_texture_side: 1024,
            ..Default::default()
        };
        Mutex::new(Fonts::new(options, defs))
    })
}

/// Signed distance to a rounded rectangle centered at the origin.
fn sd_rounded_box(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let qx = px.abs() - half_w + radius;
    let qy = py.abs() - half_h + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

/// Smoothly convert a signed distance (negative = inside) into [0, 1] alpha coverage.
fn cov(sd: f32) -> f32 {
    (0.5 - sd).clamp(0.0, 1.0)
}

/// Renders a crisp 18x18pt (36x36 @ 2x) macOS template calendar icon with the day number inside.
pub fn calendar_icon(day: i8) -> Icon {
    let rgba = render_calendar_rgba(day);
    Icon::from_rgba_with_scale(rgba, ICON_PX, ICON_PX, ICON_SCALE)
        .expect("failed to build tray calendar icon")
}

fn render_calendar_rgba(day: i8) -> Vec<u8> {
    let w = ICON_PX as usize;
    let h = ICON_PX as usize;
    let mut alpha = vec![0.0_f32; w * h];

    // 1. Draw anti-aliased rounded calendar frame + solid top header bar
    let cx = 20.0_f32;
    let cy = 20.0_f32;
    let half_w = 18.0_f32;
    let half_h = 17.5_f32;
    let radius = 7.0_f32;
    let border = 2.6_f32;
    let header_bottom = 11.2_f32;

    for y in 0..h {
        for x in 0..w {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            let sd_outer = sd_rounded_box(px - cx, py - cy, half_w, half_h, radius);
            let outer_cov = cov(sd_outer);
            if outer_cov <= 0.0 {
                continue;
            }

            // Border ring: inside outer, outside (outer - border)
            let inner_cov = cov(sd_outer + border);
            let stroke_cov = (outer_cov - inner_cov).clamp(0.0, 1.0);

            // Solid top header bar clipped cleanly inside outer rounded rectangle
            let header_cov = outer_cov * cov(py - header_bottom);

            alpha[y * w + x] = stroke_cov.max(header_cov);
        }
    }

    // 2. Rasterize the day numeral using SF Pro Bold and center it by tight ink bounds
    let text = day.to_string();
    let font_size = if text.len() == 1 { 24.0 } else { 21.0 };
    draw_centered_digits(&mut alpha, w, h, &text, font_size, cx, 23.0);

    // Template icons on macOS ignore RGB and use only alpha (use pure white + alpha for clarity).
    let mut rgba = Vec::with_capacity(w * h * 4);
    for a in alpha {
        let byte = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        rgba.extend_from_slice(&[255, 255, 255, byte]);
    }
    rgba
}

fn draw_centered_digits(
    canvas: &mut [f32],
    w: usize,
    h: usize,
    text: &str,
    font_size_px: f32,
    target_cx: f32,
    target_cy: f32,
) {
    let mut fonts = icon_fonts().lock().expect("icon fonts mutex poisoned");
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(
        text.to_owned(),
        FontId::proportional(font_size_px),
        Color32::WHITE,
    );
    let atlas = fonts.texture_atlas().image();
    let atlas_w = atlas.width();

    struct PlacedGlyph {
        dx: f32,
        dy: f32,
        u0: usize,
        v0: usize,
        gw: usize,
        gh: usize,
    }

    let mut placed = Vec::new();
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    if let Some(row) = galley.rows.first() {
        for glyph in &row.glyphs {
            let uv = glyph.uv_rect;
            let u0 = uv.min[0] as usize;
            let v0 = uv.min[1] as usize;
            let u1 = uv.max[0] as usize;
            let v1 = uv.max[1] as usize;
            let gw = u1.saturating_sub(u0);
            let gh = v1.saturating_sub(v0);
            if gw == 0 || gh == 0 {
                continue;
            }
            let dx = glyph.pos.x + uv.offset.x;
            let dy = glyph.pos.y + uv.offset.y;

            // Measure actual non-transparent ink pixels so centering is optically exact
            let pixels = atlas.pixels();
            for py in 0..gh {
                for px in 0..gw {
                    if pixels[(v0 + py) * atlas_w + (u0 + px)].a() > 16 {
                        let gx = dx + px as f32;
                        let gy = dy + py as f32;
                        min_x = min_x.min(gx);
                        min_y = min_y.min(gy);
                        max_x = max_x.max(gx + 1.0);
                        max_y = max_y.max(gy + 1.0);
                    }
                }
            }

            placed.push(PlacedGlyph {
                dx,
                dy,
                u0,
                v0,
                gw,
                gh,
            });
        }
    }

    if !min_x.is_finite() {
        return;
    }

    let ink_cx = (min_x + max_x) * 0.5;
    let ink_cy = (min_y + max_y) * 0.5;
    let shift_x = (target_cx - ink_cx).round();
    let shift_y = (target_cy - ink_cy).round();

    let pixels = atlas.pixels();
    for g in placed {
        let base_x = (g.dx + shift_x).round() as isize;
        let base_y = (g.dy + shift_y).round() as isize;
        for py in 0..g.gh {
            let cy = base_y + py as isize;
            if cy < 0 || cy >= h as isize {
                continue;
            }
            for px in 0..g.gw {
                let cx = base_x + px as isize;
                if cx < 0 || cx >= w as isize {
                    continue;
                }
                let src_a = pixels[(g.v0 + py) * atlas_w + (g.u0 + px)].a() as f32 / 255.0;
                if src_a > 0.0 {
                    let dst = &mut canvas[cy as usize * w + cx as usize];
                    *dst = (*dst + src_a * (1.0 - *dst)).min(1.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_single_and_double_digit_icons() {
        for day in [1_i8, 9, 21, 31] {
            let rgba = render_calendar_rgba(day);
            assert_eq!(rgba.len(), (ICON_PX * ICON_PX * 4) as usize);
            let non_zero = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[3] > 0)
                .count();
            assert!(non_zero > 100, "day {day} icon had too few visible pixels");
        }
    }
}
