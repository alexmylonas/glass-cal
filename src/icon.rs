use std::ffi::c_void;

use objc2_core_foundation::{
    CFAttributedString, CFBoolean, CFDictionary, CFString, CFType, CGAffineTransform, CGFloat,
};
use objc2_core_graphics::{CGBitmapContextCreate, CGContext, CGImageAlphaInfo};
use objc2_core_text::{
    CTFont, CTFontUIFontType, CTLine, kCTFontAttributeName,
    kCTForegroundColorFromContextAttributeName,
};
use tray_icon::Icon;

const ICON_PX: u32 = 40; // 20x20 pt @ 2x Retina
const ICON_SCALE: f64 = 2.0;

/// Offscreen alpha buffer size for rasterizing 1-2 day digits before optical centering.
/// Large enough to fit 24px bold digits with generous margin and zero heap allocation.
const RASTER_SIZE: usize = 64;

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

/// Renders a crisp 20x20pt (40x40 @ 2x) macOS template calendar icon with the day number inside.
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

    // 2. Rasterize the day numeral natively with macOS SF Pro Bold (CoreText/CoreGraphics)
    // and center it by tight ink bounds. No persistent font atlas or heap cache is kept.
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
    let mut buf = [0u8; RASTER_SIZE * RASTER_SIZE];

    // Rasterize inside a nested scope so the CGContext referencing `buf` is guaranteed
    // to be flushed and released before we read `buf`.
    {
        let Some(font) = (unsafe {
            CTFont::new_ui_font_for_language(
                CTFontUIFontType::EmphasizedSystem,
                font_size_px as CGFloat,
                None,
            )
        }) else {
            return;
        };

        let cf_text = CFString::from_str(text);
        let fg_from_ctx = CFBoolean::new(true);
        let keys: [&CFString; 2] = unsafe {
            [
                kCTFontAttributeName,
                kCTForegroundColorFromContextAttributeName,
            ]
        };
        let values: [&CFType; 2] = [font.as_ref(), fg_from_ctx.as_ref()];
        let attrs = CFDictionary::from_slices(&keys, &values);

        let Some(attr_str) =
            (unsafe { CFAttributedString::new(None, Some(&cf_text), Some(attrs.as_opaque())) })
        else {
            return;
        };

        let line = unsafe { CTLine::with_attributed_string(&attr_str) };

        // SAFETY: `buf` is a valid 64x64 1-byte-per-pixel buffer (4096 bytes) that outlives `ctx`.
        // `CGImageAlphaInfo::Only` uses a NULL colorspace (1 byte/pixel pure alpha mask).
        let Some(ctx) = (unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr().cast::<c_void>(),
                RASTER_SIZE,
                RASTER_SIZE,
                8,
                RASTER_SIZE,
                None,
                CGImageAlphaInfo::Only.0,
            )
        }) else {
            return;
        };

        CGContext::set_allows_antialiasing(Some(&ctx), true);
        CGContext::set_should_antialias(Some(&ctx), true);
        CGContext::set_allows_font_smoothing(Some(&ctx), false);
        CGContext::set_should_smooth_fonts(Some(&ctx), false);
        CGContext::set_alpha(Some(&ctx), 1.0);
        CGContext::set_text_matrix(
            Some(&ctx),
            CGAffineTransform {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: 0.0,
                ty: 0.0,
            },
        );
        CGContext::set_text_position(Some(&ctx), 8.0, 16.0);

        unsafe {
            line.draw(&ctx);
        }
        CGContext::flush(Some(&ctx));
    }

    // Measure actual non-transparent ink pixels so centering is optically exact.
    let mut min_x = usize::MAX;
    let mut min_y = usize::MAX;
    let mut max_x = 0usize;
    let mut max_y = 0usize;

    for y in 0..RASTER_SIZE {
        for x in 0..RASTER_SIZE {
            if buf[y * RASTER_SIZE + x] > 16 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }

    if min_x == usize::MAX {
        return;
    }

    let ink_cx = (min_x + max_x) as f32 * 0.5;
    let ink_cy = (min_y + max_y) as f32 * 0.5;
    let shift_x = (target_cx - ink_cx).round() as isize;
    let shift_y = (target_cy - ink_cy).round() as isize;

    for sy in 0..RASTER_SIZE {
        let dy = sy as isize + shift_y;
        if dy < 0 || dy >= h as isize {
            continue;
        }
        for sx in 0..RASTER_SIZE {
            let alpha_byte = buf[sy * RASTER_SIZE + sx];
            if alpha_byte == 0 {
                continue;
            }
            let dx = sx as isize + shift_x;
            if dx < 0 || dx >= w as isize {
                continue;
            }
            let src_a = alpha_byte as f32 / 255.0;
            let dst = &mut canvas[dy as usize * w + dx as usize];
            *dst = (*dst + src_a * (1.0 - *dst)).min(1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn digit_ink_bounds(canvas: &[f32]) -> Option<(usize, usize, usize, usize, usize)> {
        let w = ICON_PX as usize;
        let h = ICON_PX as usize;
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut count = 0usize;
        for y in 0..h {
            for x in 0..w {
                if canvas[y * w + x] > (16.0 / 255.0) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x + 1);
                    max_y = max_y.max(y + 1);
                    count += 1;
                }
            }
        }
        (count > 0).then_some((min_x, min_y, max_x, max_y, count))
    }

    #[test]
    fn renders_all_days_with_centered_distinct_digits() {
        let w = ICON_PX as usize;
        let h = ICON_PX as usize;
        let mut unique_icons = HashSet::new();

        for day in 1_i8..=31 {
            // 1. Verify raw digit rasterization is optically centered and fits inside the frame
            let text = day.to_string();
            let font_size = if text.len() == 1 { 24.0 } else { 21.0 };
            let mut digits_only = vec![0.0_f32; w * h];
            draw_centered_digits(&mut digits_only, w, h, &text, font_size, 20.0, 23.0);

            let (min_x, min_y, max_x, max_y, ink_count) = digit_ink_bounds(&digits_only)
                .unwrap_or_else(|| panic!("day {day} drew no digits"));
            assert!(
                ink_count >= 35,
                "day {day} had too few digit pixels ({ink_count})"
            );
            assert!(
                min_x >= 5 && max_x <= 35 && min_y >= 12 && max_y <= 35,
                "day {day} digits overflowed calendar interior: x={min_x}..{max_x}, y={min_y}..{max_y}"
            );

            let cx = (min_x + max_x) as f32 * 0.5;
            let cy = (min_y + max_y) as f32 * 0.5;
            assert!(
                (cx - 20.0).abs() <= 1.0,
                "day {day} horizontally off-center: cx={cx} (bounds {min_x}..{max_x})"
            );
            assert!(
                (cy - 23.0).abs() <= 1.0,
                "day {day} vertically off-center: cy={cy} (bounds {min_y}..{max_y})"
            );

            // 2. Verify full template icon RGBA output and public API
            let rgba = render_calendar_rgba(day);
            assert_eq!(rgba.len(), w * h * 4);
            assert!(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| px[0] == 255 && px[1] == 255 && px[2] == 255),
                "day {day} icon had non-white RGB channel"
            );

            let _ = calendar_icon(day);

            assert!(
                unique_icons.insert(rgba),
                "day {day} produced a duplicate icon"
            );
        }
    }

    #[test]
    fn digits_are_rendered_upright() {
        // Digit '7' has its heavy horizontal bar near the top, so top half must have more ink
        // than bottom half.
        let w = ICON_PX as usize;
        let h = ICON_PX as usize;
        let mut digits = vec![0.0_f32; w * h];
        draw_centered_digits(&mut digits, w, h, "7", 24.0, 20.0, 23.0);
        let digits = digits.as_slice();

        let top_sum: f32 = (12..23)
            .flat_map(|y| (5..35).map(move |x| digits[y * w + x]))
            .sum();
        let bottom_sum: f32 = (23..35)
            .flat_map(|y| (5..35).map(move |x| digits[y * w + x]))
            .sum();
        assert!(
            top_sum > bottom_sum,
            "digit '7' appears upside-down: top_sum={top_sum}, bottom_sum={bottom_sum}"
        );
    }
}
