//! Minimal RS-274X reader + rasteriser (circle/rect/obround apertures, D01/D02/D03,
//! G01/G02/G03 + G75, regions, LPD/LPC). Enough to compare ticad's and KiCad's output.

use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Clone, Debug)]
enum MacroPrim {
    Circle { dia: f64, cx: f64, cy: f64 },
    Outline { pts: Vec<(f64, f64)> },
    VectorLine { width: f64, x1: f64, y1: f64, x2: f64, y2: f64 },
}

#[derive(Clone, Debug)]
enum Ap {
    Circle(f64),
    Rect(f64, f64),
    Obround(f64, f64),
    Macro(Vec<MacroPrim>),
}

/// Rasterise a Gerber into a coverage bitmap of `w`x`h` pixels over the board region
/// `[x0, y0]..[x0+span, y0+span*h/w]` (mm, Gerber y-up).
pub fn rasterise(src: &str, x0: f64, y0: f64, span_mm: f64, w: u32, h: u32) -> Vec<u8> {
    let mut pm = Pixmap::new(w, h).unwrap();
    let s = w as f64 / span_mm;
    // Gerber y-up -> image y-down.
    let tf = Transform::from_row(s as f32, 0.0, 0.0, -(s as f32), (-x0 * s) as f32, (h as f64 + y0 * s) as f32);
    let mut paint = Paint { anti_alias: false, ..Default::default() };
    let mut dx = 6u32;
    let mut unit_to_mm = 1.0f64;
    let mut macros: std::collections::HashMap<String, Vec<MacroPrim>> = Default::default();
    let mut in_macro: Option<(String, Vec<MacroPrim>)> = None;
    let mut aps: std::collections::HashMap<u32, Ap> = Default::default();
    let mut cur_ap: Option<Ap> = None;
    let (mut x, mut y) = (0f64, 0f64);
    let mut interp = 1; // 1 linear, 2 cw, 3 ccw
    let mut region: Option<PathBuilder> = None;
    let mut dark = true;
    let toks: Vec<&str> = src.split(['*', '\n']).map(str::trim).filter(|t| !t.is_empty()).collect();
    let num = |t: &str, key: char| -> Option<f64> {
        let i = t.find(key)?;
        let rest = &t[i + 1..];
        let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '+')).unwrap_or(rest.len());
        rest[..end].parse::<i64>().ok().map(|v| v as f64)
    };
    for raw_t in toks {
        if let Some((mname, mut mprims)) = in_macro.take() {
            let trimmed = raw_t.trim();
            if trimmed == "%" {
                macros.insert(mname, mprims);
                continue;
            }
            let body = trimmed.trim_end_matches('%');
            let vals: Vec<f64> = body.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            if let Some(&code) = vals.first() {
                match code as i32 {
                    1 if vals.len() >= 5 => mprims.push(MacroPrim::Circle {
                        dia: vals[2],
                        cx: vals[3],
                        cy: vals[4],
                    }),
                    4 if vals.len() >= 5 => {
                        let n = vals[2] as usize;
                        let mut pts = Vec::with_capacity(n);
                        for i in 0..=n {
                            let idx = 3 + i * 2;
                            if idx + 1 < vals.len() {
                                pts.push((vals[idx], vals[idx + 1]));
                            }
                        }
                        if pts.len() >= 3 {
                            mprims.push(MacroPrim::Outline { pts });
                        }
                    }
                    20 if vals.len() >= 7 => mprims.push(MacroPrim::VectorLine {
                        width: vals[2],
                        x1: vals[3],
                        y1: vals[4],
                        x2: vals[5],
                        y2: vals[6],
                    }),
                    21 if vals.len() >= 6 => {
                        let (w, h, cx, cy) = (vals[2], vals[3], vals[4], vals[5]);
                        let (hw, hh) = (w / 2.0, h / 2.0);
                        mprims.push(MacroPrim::Outline {
                            pts: vec![
                                (cx - hw, cy - hh),
                                (cx + hw, cy - hh),
                                (cx + hw, cy + hh),
                                (cx - hw, cy + hh),
                            ],
                        });
                    }
                    _ => {}
                }
            }
            if trimmed.ends_with('%') {
                macros.insert(mname, mprims);
            } else {
                in_macro = Some((mname, mprims));
            }
            continue;
        }
        if let Some(rest) = raw_t.strip_prefix("%AM") {
            let name = rest.trim_end_matches('%').trim().to_string();
            if raw_t.ends_with('%') {
                macros.insert(name, Vec::new());
            } else {
                in_macro = Some((name, Vec::new()));
            }
            continue;
        }
        let t = raw_t.trim_start_matches('%').trim_end_matches('%');
        if let Some(r) = t.strip_prefix("FSLAX") {
            dx = r[1..2].parse().unwrap_or(6);
            continue;
        }
        if t == "MOMM" {
            unit_to_mm = 1.0;
            continue;
        }
        if t == "MOIN" {
            unit_to_mm = 25.4;
            continue;
        }
        if t == "LPD" {
            dark = true;
            continue;
        }
        if t == "LPC" {
            dark = false;
            continue;
        }
        if let Some(r) = t.strip_prefix("ADD") {
            let code_end = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            let code: u32 = r[..code_end].parse().unwrap_or(0);
            let rest = &r[code_end..];
            let (kind, params) = rest.split_once(',').unwrap_or((rest, ""));
            let p: Vec<f64> = params.split('X').filter_map(|v| v.parse().ok()).collect();
            let ap = match kind {
                "C" => Ap::Circle(*p.first().unwrap_or(&0.0) * unit_to_mm),
                "R" => Ap::Rect(
                    *p.first().unwrap_or(&0.0) * unit_to_mm,
                    *p.get(1).unwrap_or(&0.0) * unit_to_mm,
                ),
                "O" => Ap::Obround(
                    *p.first().unwrap_or(&0.0) * unit_to_mm,
                    *p.get(1).unwrap_or(&0.0) * unit_to_mm,
                ),
                other => Ap::Macro(macros.get(other).cloned().unwrap_or_default()),
            };
            aps.insert(code, ap);
            continue;
        }
        if t.starts_with("G36") {
            region = Some(PathBuilder::new());
            continue;
        }
        if t.starts_with("G37") {
            if let Some(pb) = region.take()
                && let Some(path) = pb.finish() {
                    paint.set_color_rgba8(255, 255, 255, if dark { 255 } else { 0 });
                    paint.blend_mode = if dark { tiny_skia::BlendMode::SourceOver } else { tiny_skia::BlendMode::Clear };
                    pm.fill_path(&path, &paint, FillRule::EvenOdd, tf, None);
                }
            continue;
        }
        let mut t = t;
        for (g, v) in [("G01", 1), ("G02", 2), ("G03", 3)] {
            if let Some(r) = t.strip_prefix(g) {
                interp = v;
                t = r;
            }
        }
        if t.starts_with('D') && !t.contains('X') && !t.contains('Y') {
            if let Ok(code) = t[1..].parse::<u32>()
                && code >= 10 {
                    cur_ap = aps.get(&code).cloned();
                }
            continue;
        }
        if !(t.contains("D01") || t.contains("D02") || t.contains("D03")) {
            continue;
        }
        let sc = 10f64.powi(dx as i32);
        let nx = num(t, 'X').map(|v| (v / sc) * unit_to_mm).unwrap_or(x);
        let ny = num(t, 'Y').map(|v| (v / sc) * unit_to_mm).unwrap_or(y);
        let (ci, cj) = (
            num(t, 'I').unwrap_or(0.0) / sc * unit_to_mm,
            num(t, 'J').unwrap_or(0.0) / sc * unit_to_mm,
        );
        paint.set_color_rgba8(255, 255, 255, 255);
        paint.blend_mode = if dark { tiny_skia::BlendMode::SourceOver } else { tiny_skia::BlendMode::Clear };
        if t.contains("D02") {
            if let Some(pb) = region.as_mut() {
                pb.move_to(nx as f32, ny as f32);
            }
        } else if t.contains("D01") {
            if let Some(pb) = region.as_mut() {
                if interp == 1 {
                    pb.line_to(nx as f32, ny as f32);
                } else {
                    arc_to(pb, x, y, nx, ny, x + ci, y + cj, interp == 2);
                }
            } else if let Some(Ap::Circle(d)) = cur_ap {
                let mut pb = PathBuilder::new();
                pb.move_to(x as f32, y as f32);
                if interp == 1 {
                    pb.line_to(nx as f32, ny as f32);
                } else {
                    arc_to(&mut pb, x, y, nx, ny, x + ci, y + cj, interp == 2);
                }
                if let Some(path) = pb.finish() {
                    let st = Stroke { width: d.max(1e-4) as f32, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
                    pm.stroke_path(&path, &paint, &st, tf, None);
                } else if let Some(c) = PathBuilder::from_circle(nx as f32, ny as f32, (d / 2.0).max(1e-4) as f32) {
                    pm.fill_path(&c, &paint, FillRule::Winding, tf, None);
                }
            }
        } else if t.contains("D03") {
            match &cur_ap {
                Some(Ap::Circle(d)) => {
                    if let Some(p) = PathBuilder::from_circle(nx as f32, ny as f32, (d / 2.0).max(1e-4) as f32) {
                        pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
                    }
                }
                Some(Ap::Rect(w, h)) => {
                    if let Some(p) = tiny_skia::Rect::from_xywh((nx - w / 2.0) as f32, (ny - h / 2.0) as f32, *w as f32, *h as f32).map(PathBuilder::from_rect) {
                        pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
                    }
                }
                Some(Ap::Obround(w, h)) => {
                    let r = w.min(*h) / 2.0;
                    let mut pb = PathBuilder::new();
                    pb.push_rect(tiny_skia::Rect::from_xywh((nx - w / 2.0 + if w > h { r } else { 0.0 }) as f32, (ny - h / 2.0 + if h > w { r } else { 0.0 }) as f32, (w - if w > h { 2.0 * r } else { 0.0 }) as f32, (h - if h > w { 2.0 * r } else { 0.0 }) as f32).unwrap());
                    let off = if w > h { (w / 2.0 - r, 0.0) } else { (0.0, h / 2.0 - r) };
                    pb.push_circle((nx - off.0) as f32, (ny - off.1) as f32, r as f32);
                    pb.push_circle((nx + off.0) as f32, (ny + off.1) as f32, r as f32);
                    if let Some(p) = pb.finish() {
                        pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
                    }
                }
                Some(Ap::Macro(prims)) => {
                    for prim in prims {
                        match prim {
                            MacroPrim::Circle { dia, cx, cy } => {
                                let px = nx + cx * unit_to_mm;
                                let py = ny + cy * unit_to_mm;
                                let r = (dia * unit_to_mm / 2.0).max(1e-4);
                                if let Some(p) = PathBuilder::from_circle(px as f32, py as f32, r as f32) {
                                    pm.fill_path(&p, &paint, FillRule::Winding, tf, None);
                                }
                            }
                            MacroPrim::Outline { pts } => {
                                let mut pb = PathBuilder::new();
                                if let Some(&(x0, y0)) = pts.first() {
                                    pb.move_to((nx + x0 * unit_to_mm) as f32, (ny + y0 * unit_to_mm) as f32);
                                    for &(px, py) in &pts[1..] {
                                        pb.line_to((nx + px * unit_to_mm) as f32, (ny + py * unit_to_mm) as f32);
                                    }
                                    pb.close();
                                }
                                if let Some(p) = pb.finish() {
                                    pm.fill_path(&p, &paint, FillRule::EvenOdd, tf, None);
                                }
                            }
                            MacroPrim::VectorLine { width, x1, y1, x2, y2 } => {
                                let mut pb = PathBuilder::new();
                                pb.move_to((nx + x1 * unit_to_mm) as f32, (ny + y1 * unit_to_mm) as f32);
                                pb.line_to((nx + x2 * unit_to_mm) as f32, (ny + y2 * unit_to_mm) as f32);
                                if let Some(p) = pb.finish() {
                                    let st = Stroke {
                                        width: (width * unit_to_mm).max(1e-4) as f32,
                                        line_cap: tiny_skia::LineCap::Butt,
                                        ..Default::default()
                                    };
                                    pm.stroke_path(&p, &paint, &st, tf, None);
                                }
                            }
                        }
                    }
                }
                None => {}
            }
        }
        x = nx;
        y = ny;
    }
    pm.data().chunks(4).map(|p| p[3]).collect()
}

#[allow(clippy::too_many_arguments)]
fn arc_to(pb: &mut PathBuilder, x: f64, y: f64, nx: f64, ny: f64, cx: f64, cy: f64, cw: bool) {
    let r = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    let a0 = (y - cy).atan2(x - cx);
    let mut a1 = (ny - cy).atan2(nx - cx);
    if cw {
        while a1 >= a0 {
            a1 -= std::f64::consts::TAU;
        }
    } else {
        while a1 <= a0 {
            a1 += std::f64::consts::TAU;
        }
    }
    let n = ((a1 - a0).abs() * 16.0).ceil().max(2.0) as usize;
    for i in 1..=n {
        let a = a0 + (a1 - a0) * i as f64 / n as f64;
        pb.line_to((cx + r * a.cos()) as f32, (cy + r * a.sin()) as f32);
    }
}

/// One `D03` aperture flash read back from a Gerber file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GerberFlash {
    pub x_mm: f64,
    pub y_mm: f64,
    pub aperture: u32,
}

/// Read back all `D03` aperture flashes in `src` with their mm coordinates and D-code.
pub fn read_flashes(src: &str) -> Vec<GerberFlash> {
    let mut dx = 6u32;
    let mut unit_to_mm = 1.0f64;
    let mut cur_code = 0u32;
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    let mut in_macro = false;
    let mut flashes = Vec::new();
    let num = |t: &str, key: char| -> Option<f64> {
        let i = t.find(key)?;
        let rest = &t[i + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '-' || c == '+'))
            .unwrap_or(rest.len());
        rest[..end].parse::<i64>().ok().map(|v| v as f64)
    };
    for raw_t in src.split(['*', '\n']).map(str::trim).filter(|t| !t.is_empty()) {
        if in_macro {
            if raw_t.ends_with('%') {
                in_macro = false;
            }
            continue;
        }
        if raw_t.starts_with("%AM") {
            if !raw_t.ends_with('%') {
                in_macro = true;
            }
            continue;
        }
        let t = raw_t.trim_start_matches('%').trim_end_matches('%');
        if let Some(r) = t.strip_prefix("FSLAX") {
            dx = r.get(1..2).and_then(|s| s.parse().ok()).unwrap_or(6);
            continue;
        }
        if t == "MOMM" {
            unit_to_mm = 1.0;
            continue;
        }
        if t == "MOIN" {
            unit_to_mm = 25.4;
            continue;
        }
        if t.starts_with('D') && !t.contains('X') && !t.contains('Y') {
            if let Ok(code) = t[1..].parse::<u32>()
                && code >= 10
            {
                cur_code = code;
            }
            continue;
        }
        if !(t.contains("D01") || t.contains("D02") || t.contains("D03")) {
            continue;
        }
        let sc = 10f64.powi(dx as i32);
        let nx = num(t, 'X').map(|v| (v / sc) * unit_to_mm).unwrap_or(x);
        let ny = num(t, 'Y').map(|v| (v / sc) * unit_to_mm).unwrap_or(y);
        if t.contains("D03") {
            flashes.push(GerberFlash {
                x_mm: nx,
                y_mm: ny,
                aperture: cur_code,
            });
        }
        x = nx;
        y = ny;
    }
    flashes
}
