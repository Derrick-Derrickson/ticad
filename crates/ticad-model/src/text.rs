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

/// Width of one line in units of the glyph-width scale (markup applied).
pub fn line_width(s: &str) -> f64 {
    runs(s).iter().map(|(t, k, _, _)| t.chars().map(|c| glyph(c).width).sum::<f64>() * k).sum()
}

/// KiCad text markup: `_{sub}`, `^{super}` (0.7 size, baseline +0.15 / -0.35 of the small
/// size) and `~{overbar}` (normal size, a bar above). Returns (text, size factor, baseline
/// offset factor, overbar) runs.
pub fn runs(line: &str) -> Vec<(String, f64, f64, bool)> {
    const SUB: f64 = 0.7;
    let mut out: Vec<(String, f64, f64, bool)> = Vec::new();
    let mut cur = String::new();
    let cs: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if matches!(c, '_' | '^' | '~') && cs.get(i + 1) == Some(&'{')
            && let Some(end) = cs[i + 2..].iter().position(|&x| x == '}') {
                if !cur.is_empty() {
                    out.push((std::mem::take(&mut cur), 1.0, 0.0, false));
                }
                let inner: String = cs[i + 2..i + 2 + end].iter().collect();
                out.push(match c {
                    '_' => (inner, SUB, 0.15, false),
                    '^' => (inner, SUB, -0.35, false),
                    _ => (inner, 1.0, 0.0, true),
                });
                i += end + 3;
                continue;
            }
        cur.push(c);
        i += 1;
    }
    if !cur.is_empty() {
        out.push((cur, 1.0, 0.0, false));
    }
    out
}

/// Where each line of `text` starts in the stroke layout: (x of its left end, y of its baseline),
/// nm from the anchor, before italic shear, mirroring and rotation.
pub fn line_origins(text: &str, size: (Nm, Nm), thickness: Nm, justify: &str) -> Vec<(f64, f64)> {
    let (sy, sx) = (size.0 as f64, size.1 as f64);
    let count = text.lines().count();
    // KiCad FONT::getLinePositions (stroke font): interline = 1.68 * 0.9583 * h; first line
    // counts 1.17 * h; baseline offset = h - 0.052 * stroke; left text shifts by stroke / 1.52.
    let t_w = thickness as f64;
    let interline = sy * 1.68 * 0.9583;
    let height = sy * 1.17 + interline * (count as f64 - 1.0);
    let y0 = sy - t_w * 0.052
        - if justify.contains("top") {
            0.0
        } else if justify.contains("bottom") {
            height
        } else {
            height / 2.0
        };
    text.lines()
        .enumerate()
        .map(|(li, line)| {
            let w = line_width(line) * sx;
            let x = if justify.contains("left") {
                t_w / 1.52
            } else if justify.contains("right") {
                // Mirror of the left shift (checked against KiCad's stroked shapes).
                -w - t_w / 1.52
            } else {
                -w / 2.0
            };
            (x, y0 + li as f64 * interline)
        })
        .collect()
}

/// Stroked text: polylines in board coordinates (each inner Vec is one pen-down stroke),
/// plus the text's bounding box corners (4 points, rotated) including the stroke thickness.
/// KiCad's italic shear: horizontal shift per unit of height above the baseline (about 7 degrees).
pub const ITALIC_TILT: f64 = 0.125;

#[allow(clippy::too_many_arguments)]
pub fn stroke(at: Point, text: &str, size: (Nm, Nm), thickness: Nm, angle: f64, mirror: bool, justify: &str) -> (Vec<Vec<Point>>, [Point; 4]) {
    stroke_styled(at, text, size, thickness, angle, mirror, justify, false)
}

/// [`stroke`] with the italic option: each glyph point is sheared by [`ITALIC_TILT`] about its
/// line's baseline before mirroring and rotation.
#[allow(clippy::too_many_arguments)]
pub fn stroke_styled(at: Point, text: &str, size: (Nm, Nm), thickness: Nm, angle: f64, mirror: bool, justify: &str, italic: bool) -> (Vec<Vec<Point>>, [Point; 4]) {
    // KiCad writes (size HEIGHT WIDTH).
    let (sy, sx) = (size.0 as f64, size.1 as f64);
    let lines: Vec<&str> = text.lines().collect();
    let origins = line_origins(text, size, thickness, justify);
    let mut out = Vec::new();
    let (mut lx, mut ly, mut hx, mut hy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let xf = |x: f64, y: f64| {
        let px = if mirror { -x } else { x };
        Point::new(px.round() as Nm, y.round() as Nm).rotated(angle) + at
    };
    for (line, &(mut x, base)) in lines.iter().zip(&origins) {
        for (run, k, off, bar) in runs(line) {
            let (rsx, rsy) = (sx * k, sy * k);
            let rbase = base + off * rsy;
            let x_start = x;
            for c in run.chars() {
                let gl = glyph(c);
                for s in &gl.strokes {
                    let pts: Vec<Point> = s
                        .iter()
                        .map(|&(gx, gy)| {
                            let (px, py) = (x + gx * rsx, rbase + gy * rsy);
                            let px = if italic { px - ITALIC_TILT * (py - base) } else { px };
                            lx = lx.min(px);
                            hx = hx.max(px);
                            ly = ly.min(py);
                            hy = hy.max(py);
                            xf(px, py)
                        })
                        .collect();
                    out.push(pts);
                }
                x += gl.width * rsx;
            }
            if bar && x > x_start {
                // Overbar just above the cap height.
                let y = rbase - rsy * 1.15;
                ly = ly.min(y);
                out.push(vec![xf(x_start, y), xf(x, y)]);
            }
        }
    }
    if lx > hx {
        (lx, ly, hx, hy) = (0.0, 0.0, 0.0, 0.0);
    }
    let t = thickness as f64 / 2.0;
    let bbox = [xf(lx - t, ly - t), xf(hx + t, ly - t), xf(hx + t, hy + t), xf(lx - t, hy + t)];
    (out, bbox)
}
