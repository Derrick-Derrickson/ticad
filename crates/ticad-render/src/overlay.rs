//! CPU overlays drawn after GPU readback: labelled mm grid, markers, text labels.

use crate::view::{Image, View};

/// "Nice" grid step in mm giving roughly `target` divisions across `span`.
pub fn nice_step(span: f64, target: f64) -> f64 {
    let raw = span / target;
    let p = 10f64.powf(raw.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if raw <= m * p {
            return m * p;
        }
    }
    10.0 * p
}

fn fmt_tick(v: f64, step: f64) -> String {
    let decimals = if step >= 1.0 { 0 } else { (-step.log10().floor()) as usize };
    format!("{:.*}", decimals, v)
}

/// Draw text with the 8x8 bitmap font, scale `s`, with a dark backing box.
pub fn draw_label(img: &mut Image, x: i64, y: i64, text: &str, color: [u8; 3], s: i64) {
    use font8x8::UnicodeFonts;
    let w = text.chars().count() as i64 * 8 * s;
    for yy in y - 1..y + 8 * s + 1 {
        for xx in x - 1..x + w + 1 {
            img.put(xx, yy, [0, 0, 0], 0.7);
        }
    }
    for (ci, ch) in text.chars().enumerate() {
        let Some(g) = font8x8::BASIC_FONTS.get(ch) else { continue };
        for (row, bits) in g.iter().enumerate() {
            for col in 0..8 {
                if bits & (1 << col) != 0 {
                    for dy in 0..s {
                        for dx in 0..s {
                            img.put(x + ci as i64 * 8 * s + col * s + dx, y + row as i64 * s + dy, color, 1.0);
                        }
                    }
                }
            }
        }
    }
}

/// Grid lines every "nice" mm step with absolute-mm labels on the top and left edges.
/// Returns the grid step used (mm), or None if the image is too small for a useful grid.
pub fn draw_grid(img: &mut Image, v: &View) -> Option<f64> {
    if img.width < 96 || img.height < 96 {
        return None;
    }
    let target = (img.width.min(img.height) as f64 / 90.0).clamp(3.0, 12.0);
    let step = nice_step(v.size_mm.0.min(v.size_mm.1), target);
    let (x0, y0) = v.px_to_mm(0.0, 0.0);
    let (x1, y1) = v.px_to_mm(img.width as f64, img.height as f64);
    let gc = [90, 140, 200];
    let mut gx = (x0 / step).ceil() * step;
    while gx <= x1 {
        let (px, _) = v.mm_to_px(gx, 0.0);
        for y in 0..img.height as i64 {
            if y % 4 < 2 {
                img.put(px.round() as i64, y, gc, 0.45);
            }
        }
        draw_label(img, px.round() as i64 + 2, 1, &fmt_tick(gx, step), [170, 210, 255], 1);
        gx += step;
    }
    let mut gy = (y0 / step).ceil() * step;
    while gy <= y1 {
        let (_, py) = v.mm_to_px(0.0, gy);
        for x in 0..img.width as i64 {
            if x % 4 < 2 {
                img.put(x, py.round() as i64, gc, 0.45);
            }
        }
        draw_label(img, 1, py.round() as i64 + 2, &fmt_tick(gy, step), [170, 210, 255], 1);
        gy += step;
    }
    Some(step)
}

/// Cross marker at a board position.
pub fn draw_marker(img: &mut Image, v: &View, at_mm: (f64, f64), color: [u8; 3], label: Option<&str>) {
    let (px, py) = v.mm_to_px(at_mm.0, at_mm.1);
    let (px, py) = (px.round() as i64, py.round() as i64);
    // Arms scale down on tiny images (a 28 px route step must still show the copper).
    let arm = (img.width.min(img.height) as i64 / 16).clamp(1, 6);
    let th = if arm >= 4 { 1 } else { 0 };
    for d in -arm..=arm {
        for t in -th..=th {
            img.put(px + d, py + d + t, color, 1.0);
            img.put(px + d, py - d + t, color, 1.0);
        }
    }
    if let Some(l) = label {
        draw_label(img, px + 8, py - 4, l, color, 1);
    }
}
