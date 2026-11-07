//! KiCad "newstroke" stroke-font text geometry (glyph data: MIT-licensed, from KiCad's
//! common/newstroke_font.cpp; first 224 glyphs = U+0020..U+00FF).

use crate::units::{Nm, Point};
use std::sync::OnceLock;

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

/// Width of one line in units of the glyph-width scale.
pub fn line_width(s: &str) -> f64 {
    s.chars().map(|c| glyph(c).width).sum()
}

/// Stroked text: polylines in board coordinates (each inner Vec is one pen-down stroke),
/// plus the text's bounding box corners (4 points, rotated) including the stroke thickness.
#[allow(clippy::too_many_arguments)]
pub fn stroke(at: Point, text: &str, size: (Nm, Nm), thickness: Nm, angle: f64, mirror: bool, justify: &str) -> (Vec<Vec<Point>>, [Point; 4]) {
    // KiCad writes (size HEIGHT WIDTH).
    let (sy, sx) = (size.0 as f64, size.1 as f64);
    let lines: Vec<&str> = text.split('\n').collect();
    // KiCad FONT::getLinePositions (stroke font): interline = 1.68 * 0.9583 * h; first line
    // counts 1.17 * h; baseline offset = h - 0.052 * stroke; left text shifts by stroke / 1.52.
    let t_w = thickness as f64;
    let interline = sy * 1.68 * 0.9583;
    let height = sy * 1.17 + interline * (lines.len() as f64 - 1.0);
    let y0 = sy - t_w * 0.052
        - if justify.contains("top") {
            0.0
        } else if justify.contains("bottom") {
            height
        } else {
            height / 2.0
        };
    let mut out = Vec::new();
    let (mut lx, mut ly, mut hx, mut hy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let xf = |x: f64, y: f64| {
        let px = if mirror { -x } else { x };
        Point::new(px.round() as Nm, y.round() as Nm).rotated(angle) + at
    };
    for (li, line) in lines.iter().enumerate() {
        let w = line_width(line) * sx;
        let mut x = if justify.contains("left") {
            t_w / 1.52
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
                        let (px, py) = (x + gx * sx, base + gy * sy);
                        lx = lx.min(px);
                        hx = hx.max(px);
                        ly = ly.min(py);
                        hy = hy.max(py);
                        xf(px, py)
                    })
                    .collect();
                out.push(pts);
            }
            x += gl.width * sx;
        }
    }
    if lx > hx {
        (lx, ly, hx, hy) = (0.0, 0.0, 0.0, 0.0);
    }
    let t = thickness as f64 / 2.0;
    let bbox = [xf(lx - t, ly - t), xf(hx + t, ly - t), xf(hx + t, hy + t), xf(lx - t, hy + t)];
    (out, bbox)
}
