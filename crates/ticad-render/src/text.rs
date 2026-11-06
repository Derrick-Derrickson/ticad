//! KiCad "newstroke" stroke-font text (glyph data: MIT-licensed, from KiCad's
//! common/newstroke_font.cpp; first 224 glyphs = U+0020..U+00FF).

use crate::scene::{cap, LayerGeom};
use std::sync::OnceLock;
use ticad_model::{NetId, Nm, Point};

const SCALE: f64 = 1.0 / 21.0;
const OFFSET: i32 = -8;

struct Glyph {
    width: f64,
    strokes: Vec<Vec<(f64, f64)>>,
}

fn glyphs() -> &'static [Glyph] {
    static G: OnceLock<Vec<Glyph>> = OnceLock::new();
    G.get_or_init(|| {
        include_str!("newstroke_latin1.txt")
            .lines()
            .map(|l| {
                let b: Vec<i32> = l.chars().map(|c| c as i32).collect();
                let r = 'R' as i32;
                if b.len() < 2 {
                    return Glyph { width: 0.5, strokes: vec![] };
                }
                let start = (b[0] - r) as f64 * SCALE;
                let width = (b[1] - b[0]) as f64 * SCALE;
                let mut strokes = vec![Vec::new()];
                for pair in b[2..].chunks(2) {
                    if pair.len() < 2 {
                        break;
                    }
                    if pair[0] == ' ' as i32 && pair[1] == r {
                        strokes.push(Vec::new());
                        continue;
                    }
                    let x = (pair[0] - r) as f64 * SCALE - start;
                    let y = (pair[1] - r + OFFSET) as f64 * SCALE;
                    strokes.last_mut().unwrap().push((x, y));
                }
                strokes.retain(|s| !s.is_empty());
                Glyph { width, strokes }
            })
            .collect()
    })
}

fn glyph(c: char) -> &'static Glyph {
    let g = glyphs();
    let i = (c as u32).wrapping_sub(0x20) as usize;
    g.get(i).unwrap_or(&g['?' as usize - 0x20])
}

/// Width of a single line of text in units of the glyph width scale.
pub fn line_width(s: &str) -> f64 {
    s.chars().map(|c| glyph(c).width).sum()
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_text(
    g: &mut LayerGeom,
    at: Point,
    text: &str,
    size: (Nm, Nm),
    thickness: Nm,
    angle: f64,
    mirror: bool,
    justify: &str,
) {
    let (sx, sy) = (size.0 as f64, size.1 as f64);
    let r = (thickness as f64 / 2e6) as f32;
    let lines: Vec<&str> = text.split('\n').collect();
    let interline = sy * 1.62;
    let total_h = sy + interline * (lines.len() as f64 - 1.0);
    let y0 = if justify.contains("top") {
        sy
    } else if justify.contains("bottom") {
        -(total_h - sy)
    } else {
        sy / 2.0 - (total_h - sy) / 2.0
    };
    for (li, line) in lines.iter().enumerate() {
        let w = line_width(line) * sx;
        let mut x = if justify.contains("left") {
            0.0
        } else if justify.contains("right") {
            -w
        } else {
            -w / 2.0
        };
        let base = y0 + li as f64 * interline;
        for c in line.chars() {
            let gl = glyph(c);
            for s in &gl.strokes {
                let pts: Vec<Point> = s
                    .iter()
                    .map(|&(gx, gy)| {
                        let mut px = x + gx * sx;
                        if mirror {
                            px = -px;
                        }
                        Point::new(px.round() as Nm, (base + gy * sy).round() as Nm).rotated(angle) + at
                    })
                    .collect();
                if pts.len() == 1 {
                    g.caps.push(cap(pts[0], pts[0], r, NetId::NONE));
                }
                for w in pts.windows(2) {
                    g.caps.push(cap(w[0], w[1], r, NetId::NONE));
                }
            }
            x += gl.width * sx;
        }
    }
}
