//! Fabrication outputs: Gerber X2 (RS-274X) per layer and Excellon drill files, plus a small
//! Gerber reader/rasteriser used to verify output against KiCad's.
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.

pub mod gerber_read;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::*;

struct Gerber {
    body: String,
    apertures: BTreeMap<i64, u32>, // circle diameter (nm) -> D code
    next_d: u32,
    current: Option<u32>,
    header: String,
}

impl Gerber {
    fn new(function: &str, polarity: &str, name: &str) -> Gerber {
        let mut header = String::new();
        let _ = writeln!(header, "%TF.GenerationSoftware,ticad,ticad,{}*%", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(header, "%TF.FileFunction,{function}*%");
        let _ = writeln!(header, "%TF.FilePolarity,{polarity}*%");
        let _ = writeln!(header, "%TF.ProjectId,{name},00000000-0000-0000-0000-000000000000,1*%");
        header.push_str("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\nG75*\n");
        Gerber { body: String::new(), apertures: BTreeMap::new(), next_d: 10, current: None, header }
    }
    fn circle(&mut self, d: Nm) -> u32 {
        let d = d.max(1);
        if let Some(&c) = self.apertures.get(&d) {
            return c;
        }
        let c = self.next_d;
        self.next_d += 1;
        self.apertures.insert(d, c);
        c
    }
    fn select(&mut self, d: u32) {
        if self.current != Some(d) {
            let _ = writeln!(self.body, "D{d}*");
            self.current = Some(d);
        }
    }
    fn xy(p: Point) -> String {
        format!("X{}Y{}", p.x, -p.y)
    }
    fn line(&mut self, a: Point, b: Point, w: Nm) {
        let d = self.circle(w);
        self.select(d);
        let _ = writeln!(self.body, "{}D02*\n{}D01*", Self::xy(a), Self::xy(b));
    }
    fn polyline(&mut self, pts: &[Point], w: Nm) {
        if pts.len() < 2 {
            return;
        }
        let d = self.circle(w);
        self.select(d);
        let _ = writeln!(self.body, "{}D02*", Self::xy(pts[0]));
        for p in &pts[1..] {
            let _ = writeln!(self.body, "{}D01*", Self::xy(*p));
        }
    }
    fn flash_circle(&mut self, c: Point, dia: Nm) {
        let d = self.circle(dia);
        self.select(d);
        let _ = writeln!(self.body, "{}D03*", Self::xy(c));
    }
    fn region(&mut self, pts: &[Point]) {
        if pts.len() < 3 {
            return;
        }
        let _ = writeln!(self.body, "G36*\n{}D02*", Self::xy(pts[0]));
        for p in &pts[1..] {
            let _ = writeln!(self.body, "{}D01*", Self::xy(*p));
        }
        let _ = writeln!(self.body, "{}D01*\nG37*", Self::xy(pts[0]));
    }
    fn finish(self) -> String {
        let mut s = self.header;
        for (dia, d) in &self.apertures {
            let _ = writeln!(s, "%ADD{d}C,{}*%", fmt_mm(*dia));
        }
        s.push_str(&self.body);
        s.push_str("M02*\n");
        s
    }
}

fn graphic(g: &mut Gerber, gr: &Graphic) {
    let w = gr.width.max(1);
    match &gr.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => g.line(*a, *b, w),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => g.polyline(&arc_points(*start, *mid, *end, 1000.0), w),
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if gr.filled {
                g.flash_circle(*center, 2 * radius + gr.width);
            } else {
                let n = 72;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        Point::new(center.x + (*radius as f64 * t.cos()).round() as i64, center.y + (*radius as f64 * t.sin()).round() as i64)
                    })
                    .collect();
                g.polyline(&pts, w);
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y), *a];
            if gr.filled {
                g.region(&c[..4]);
            }
            if gr.width > 0 || !gr.filled {
                g.polyline(&c, w);
            }
        }
        GraphicGeom::Poly(pts) => {
            if gr.filled {
                g.region(pts);
            }
            if gr.width > 0 {
                let mut p = pts.clone();
                p.push(pts[0]);
                g.polyline(&p, w);
            }
        }
        GraphicGeom::Text { at, text, size, thickness, angle, mirror, justify, .. } => {
            let (strokes, _) = ticad_model::text::stroke(*at, text, *size, *thickness, *angle, *mirror, justify);
            for s in strokes {
                if s.len() == 1 {
                    g.flash_circle(s[0], *thickness);
                } else {
                    g.polyline(&s, *thickness);
                }
            }
        }
    }
}

fn pad(g: &mut Gerber, p: &Pad, expand: Nm) {
    match p.shape {
        PadShape::Circle => g.flash_circle(p.pos, p.size.0 + 2 * expand),
        PadShape::Oval => {
            let (w, h) = p.size;
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
            g.line(p.pos - half, p.pos + half, 2 * (r + expand));
        }
        _ => {
            let mut q = p.clone();
            q.size = (p.size.0 + 2 * expand, p.size.1 + 2 * expand);
            g.region(&pad_polygon(&q, 1000.0));
            if let PadShape::Custom { prims, .. } = &p.shape {
                for pr in prims {
                    let mut pr = pr.clone();
                    if matches!(pr.geom, GraphicGeom::Poly(_)) {
                        pr.filled = true;
                    }
                    graphic(g, &pr);
                }
            }
        }
    }
}

/// Gerber for one board layer.
pub fn gerber_layer(b: &Board, l: LayerId, name: &str) -> String {
    let stack = b.copper_stack();
    let function = if l.is_copper() {
        let i = stack.iter().position(|x| *x == l).unwrap_or(0) + 1;
        format!("Copper,L{i},{}", if l == LayerId::F_CU { "Top" } else if l == LayerId::B_CU { "Bot" } else { "Inr" })
    } else {
        match l {
            LayerId::F_MASK => "Soldermask,Top".into(),
            LayerId::B_MASK => "Soldermask,Bot".into(),
            LayerId::F_SILKS => "Legend,Top".into(),
            LayerId::B_SILKS => "Legend,Bot".into(),
            LayerId::F_PASTE => "Paste,Top".into(),
            LayerId::B_PASTE => "Paste,Bot".into(),
            LayerId::EDGE_CUTS => "Profile,NP".into(),
            _ => "Other,User".into(),
        }
    };
    let polarity = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) { "Negative" } else { "Positive" };
    let mut g = Gerber::new(&function, polarity, name);
    // Zone fills first (as regions).
    for z in &b.zones {
        for (zl, pts) in &z.fills {
            if *zl == l {
                g.region(pts);
            }
        }
    }
    for gr in b.graphics.iter().filter(|g| g.layer == l) {
        graphic(&mut g, gr);
    }
    for f in &b.footprints {
        for gr in f.graphics.iter().filter(|g| g.layer == l) {
            graphic(&mut g, gr);
        }
        for p in &f.pads {
            if !p.layers.contains(l) {
                continue;
            }
            if l.is_copper() && p.kind == PadKind::NpThruHole {
                continue;
            }
            pad(&mut g, p, 0);
        }
    }
    if l.is_copper() {
        for t in b.tracks.iter().filter(|t| t.layer == l) {
            match t.geom {
                TrackGeom::Segment { a, b: e } => g.line(a, e, t.width),
                TrackGeom::Arc { start, mid, end } => g.polyline(&arc_points(start, mid, end, 1000.0), t.width),
            }
        }
        let span = |v: &Via| {
            let (i0, i1) = (stack.iter().position(|x| *x == v.layers.0).unwrap_or(0), stack.iter().position(|x| *x == v.layers.1).unwrap_or(stack.len() - 1));
            stack[i0.min(i1)..=i0.max(i1)].contains(&l)
        };
        for v in b.vias.iter().filter(|v| span(v)) {
            g.flash_circle(v.pos, v.size);
        }
    }
    g.finish()
}

/// Excellon drill file (plated or non-plated holes).
pub fn excellon(b: &Board, plated: bool) -> String {
    let mut holes: Vec<(Nm, Point, Option<(Point, Point)>)> = Vec::new();
    if plated {
        for v in &b.vias {
            holes.push((v.drill, v.pos, None));
        }
    }
    for f in &b.footprints {
        for p in &f.pads {
            let Some(d) = &p.drill else { continue };
            let is_plated = p.kind != PadKind::NpThruHole;
            if is_plated != plated || d.size.0 <= 0 {
                continue;
            }
            let c = p.pos + d.offset.rotated(p.angle);
            let (w, h) = d.size;
            if w == h {
                holes.push((w, c, None));
            } else {
                let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                holes.push((w.min(h), c, Some((c - half, c + half))));
            }
        }
    }
    let mut tools: BTreeMap<Nm, usize> = BTreeMap::new();
    for h in &holes {
        let n = tools.len() + 1;
        tools.entry(h.0).or_insert(n);
    }
    // Renumber in size order.
    let tools: BTreeMap<Nm, usize> = tools.keys().enumerate().map(|(i, k)| (*k, i + 1)).collect();
    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{},1,{},PTH", if plated { "Plated" } else { "NonPlated" }, b.copper_stack().len());
    s.push_str("FMAT,2\nMETRIC\n");
    for (d, t) in &tools {
        let _ = writeln!(s, "T{t}C{}", fmt_mm(*d));
    }
    s.push_str("%\nG90\nG05\n");
    let f = |n: Nm| fmt_mm(n);
    for (d, t) in &tools {
        let _ = writeln!(s, "T{t}");
        for (_, c, slot) in holes.iter().filter(|h| h.0 == *d) {
            match slot {
                None => {
                    let _ = writeln!(s, "X{}Y{}", f(c.x), f(-c.y));
                }
                Some((a, e)) => {
                    let _ = writeln!(s, "X{}Y{}G85X{}Y{}", f(a.x), f(-a.y), f(e.x), f(-e.y));
                }
            }
        }
    }
    s.push_str("M30\n");
    s
}

/// Write a full fabrication set; returns the files written.
/// Natural order for references: R2 before R10.
fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

/// Component placement (pick-and-place) file in KiCad's CSV format: millimetres, Y up,
/// bottom-side parts first, references in natural order. Footprints marked
/// `exclude_from_pos_files` are left out (KiCad keeps `board_only` ones).
pub fn position_csv(b: &Board) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut fps: Vec<&ticad_model::Footprint> = b.footprints.iter().filter(|f| !f.has_attr("exclude_from_pos_files")).collect();
    fps.sort_by_key(|f| (f.layer != LayerId::B_CU, natural_key(&f.reference)));
    let mut s = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n");
    for f in fps {
        let package = f.lib_id.rsplit(':').next().unwrap_or("");
        let mut rot = f.angle % 360.0;
        if rot > 180.0 {
            rot -= 360.0;
        } else if rot <= -180.0 {
            rot += 360.0;
        }
        let side = if f.layer == LayerId::B_CU { "bottom" } else { "top" };
        s.push_str(&format!(
            "{},{},{},{:.6},{:.6},{:.6},{side}\n",
            q(&f.reference),
            q(&f.value),
            q(package),
            ticad_model::to_mm(f.pos.x),
            -ticad_model::to_mm(f.pos.y),
            rot
        ));
    }
    s
}

pub fn write_fab(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    let mut layers: Vec<(LayerId, String)> = b.copper_stack().into_iter().map(|l| (l, l.name().replace('.', "_"))).collect();
    for (l, n) in [
        (LayerId::F_MASK, "F_Mask"),
        (LayerId::B_MASK, "B_Mask"),
        (LayerId::F_SILKS, "F_Silkscreen"),
        (LayerId::B_SILKS, "B_Silkscreen"),
        (LayerId::F_PASTE, "F_Paste"),
        (LayerId::B_PASTE, "B_Paste"),
        (LayerId::EDGE_CUTS, "Edge_Cuts"),
    ] {
        layers.push((l, n.to_string()));
    }
    for (l, n) in layers {
        let p = dir.join(format!("{name}-{n}.gbr"));
        std::fs::write(&p, gerber_layer(b, l, name))?;
        out.push(p);
    }
    for (plated, n) in [(true, "PTH"), (false, "NPTH")] {
        let p = dir.join(format!("{name}-{n}.drl"));
        std::fs::write(&p, excellon(b, plated))?;
        out.push(p);
    }
    let p = dir.join(format!("{name}-pos.csv"));
    std::fs::write(&p, position_csv(b))?;
    out.push(p);
    // JLCPCB assembly: BOM and CPL in their column layout.
    let p = dir.join(format!("{name}-bom-jlc.csv"));
    std::fs::write(&p, jlc_bom(b))?;
    out.push(p);
    let p = dir.join(format!("{name}-cpl-jlc.csv"));
    std::fs::write(&p, jlc_cpl(b))?;
    out.push(p);
    Ok(out)
}

fn assembled(f: &ticad_model::Footprint) -> bool {
    !f.has_attr("exclude_from_bom") && !f.has_attr("dnp") && !f.reference.is_empty() && !f.reference.starts_with('#')
}

/// JLCPCB BOM: one row per (value, footprint, LCSC part), designators comma-joined.
pub fn jlc_bom(b: &Board) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut groups: std::collections::BTreeMap<(String, String, String), Vec<String>> = Default::default();
    for f in b.footprints.iter().filter(|f| assembled(f)) {
        let package = f.lib_id.rsplit(':').next().unwrap_or("").to_owned();
        groups.entry((f.value.clone(), package, f.lcsc().unwrap_or("").to_owned())).or_default().push(f.reference.clone());
    }
    let mut s = String::from("Comment,Designator,Footprint,LCSC Part #\n");
    let mut rows: Vec<_> = groups.into_iter().collect();
    for (_, refs) in rows.iter_mut() {
        refs.sort_by_key(|r| natural_key(r));
    }
    rows.sort_by_key(|(_, refs)| natural_key(&refs[0]));
    for ((value, package, lcsc), refs) in rows {
        s.push_str(&format!("{},{},{},{}\n", q(&value), q(&refs.join(",")), q(&package), q(&lcsc)));
    }
    s
}

/// JLCPCB CPL (pick-and-place): designator, centre (mm, Y up as in KiCad's export), side,
/// rotation 0..360.
pub fn jlc_cpl(b: &Board) -> String {
    let mut fps: Vec<&ticad_model::Footprint> = b.footprints.iter().filter(|f| assembled(f) && !f.has_attr("exclude_from_pos_files")).collect();
    fps.sort_by_key(|f| natural_key(&f.reference));
    let mut s = String::from("Designator,Mid X,Mid Y,Layer,Rotation\n");
    for f in fps {
        let rot = f.angle.rem_euclid(360.0);
        let side = if f.layer == LayerId::B_CU { "Bottom" } else { "Top" };
        s.push_str(&format!("{},{:.4}mm,{:.4}mm,{side},{}\n", f.reference, ticad_model::to_mm(f.pos.x), -ticad_model::to_mm(f.pos.y), fmt_rot(rot)));
    }
    s
}

fn fmt_rot(r: f64) -> String {
    let s = format!("{r:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
