//! NC route file generator for board outlines and internal cut-outs
//! (REQ_OUT_024, ARCH_OUT_003).
//!
//! Exports every board body's outer contour and internal cut-outs from `Edge.Cuts` as an Excellon
//! NC route file (`G00`, `M15`, `G01`, `G02`, `G03`, `M16`), with configurable tool diameter and
//! tool-radius compensation side (`none`, `outside`, `inside`).

use std::fmt::Write as _;

use crate::drill::excellon::{
    fmt_coord, fmt_tool_diameter, header_format_line, CoordinateFormat, ExcellonUnits,
    ZeroSuppression,
};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::origin::{relative_point, resolve_drill_origin, OutputOrigin};
use ticad_geom::poly::{offset_ring, ring_area};
use ticad_geom::prim::{pt_in_poly, ArcC, P};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::board::{Board, Graphic, GraphicGeom, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};

/// Endpoint matching tolerance (10 µm), matching `ticad_geom::contour::CHAIN_EPS`.
const CHAIN_EPS: f64 = 10_000.0;
/// Maximum chord-to-arc deviation (2 µm) when sampling arcs for polygon classification and offsetting.
const ARC_CHORD_TOL_NM: f64 = 2_000.0;
const MIN_CIRCLE_SAMPLE_STEPS: usize = 32;
const MAX_ARC_SAMPLE_STEPS: usize = 16_384;

fn arc_sample_steps(radius_nm: f64, sweep_rad: f64) -> usize {
    let sweep = sweep_rad.abs();
    if radius_nm <= ARC_CHORD_TOL_NM || sweep <= 0.0 {
        return 1;
    }
    let cos_half = (1.0 - ARC_CHORD_TOL_NM / radius_nm).clamp(-1.0, 1.0);
    let max_dtheta = 2.0 * cos_half.acos();
    if max_dtheta <= 0.0 || !max_dtheta.is_finite() {
        return MAX_ARC_SAMPLE_STEPS;
    }
    ((sweep / max_dtheta).ceil() as usize).clamp(1, MAX_ARC_SAMPLE_STEPS)
}

/// Tool-radius compensation side for [`NcRouteGenerator`] (REQ_OUT_024).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ToolCompensation {
    /// Tool centre follows the outline path directly (no radius offset).
    #[default]
    None,
    /// Tool centre is offset outside outer contours and inside internal cut-outs by `tool_diameter / 2`.
    Outside,
    /// Tool centre is offset inside outer contours and outside internal cut-outs by `tool_diameter / 2`.
    Inside,
}

impl ToolCompensation {
    /// Parse a `compensation` setting (`"none"` / `"center"`, `"outside"` / `"offset"`, or `"inside"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "center" | "centre" => Ok(Self::None),
            "outside" | "offset" | "out" => Ok(Self::Outside),
            "inside" | "in" => Ok(Self::Inside),
            other => Err(format!(
                "setting `compensation`: unknown tool compensation `{other}` (expected none, outside, or inside)"
            )),
        }
    }

    fn header_description(self) -> &'static str {
        match self {
            Self::None => "none (path on outline)",
            Self::Outside => "outside (offset outside outline, inside cut-outs by tool radius)",
            Self::Inside => "inside (offset inside outline, outside cut-outs by tool radius)",
        }
    }
}

/// Settings for [`NcRouteGenerator`].
#[derive(Clone, Debug, PartialEq)]
pub struct NcRouteSettings {
    /// Routing bit diameter in nanometres (default: 2.0 mm).
    pub tool_diameter_nm: Nm,
    /// Tool-radius compensation side.
    pub compensation: ToolCompensation,
    /// Coordinate origin mode.
    pub origin: OutputOrigin,
    /// Coordinate units: millimetre or inch.
    pub units: ExcellonUnits,
    /// Zero suppression mode.
    pub zero_suppression: ZeroSuppression,
    /// Coordinate format; `None` uses the unit default (`3.3` mm, `2.4` inch).
    pub coordinate_format: Option<CoordinateFormat>,
    /// Optional output label.
    pub name: Option<String>,
}

impl Default for NcRouteSettings {
    fn default() -> Self {
        Self {
            tool_diameter_nm: 2_000_000,
            compensation: ToolCompensation::None,
            origin: OutputOrigin::Absolute,
            units: ExcellonUnits::Mm,
            zero_suppression: ZeroSuppression::Decimal,
            coordinate_format: None,
            name: None,
        }
    }
}

impl NcRouteSettings {
    /// Parse [`NcRouteSettings`] from validated framework [`Settings`].
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let tool_diameter_nm = match settings.get_float("tool_diameter") {
            Some(mm) => {
                if !mm.is_finite() || mm <= 0.0 {
                    return Err(format!("setting `tool_diameter` must be above 0 mm, not {mm}"));
                }
                (mm * 1_000_000.0).round() as Nm
            }
            None => 2_000_000,
        };

        let compensation = match settings.get_str("compensation") {
            Some(s) => ToolCompensation::parse(s)?,
            None => ToolCompensation::None,
        };

        let mut out = Self {
            tool_diameter_nm,
            compensation,
            origin: OutputOrigin::from_settings(settings)?,
            name: settings.get_str("name").map(str::to_string),
            ..Self::default()
        };

        if let Some(u) = settings.get_str("units") {
            out.units = match u.to_ascii_lowercase().as_str() {
                "mm" | "millimetre" | "millimeter" | "metric" => ExcellonUnits::Mm,
                "inch" | "in" | "imperial" => ExcellonUnits::Inch,
                _ => return Err(format!("setting `units`: unknown units `{u}` (expected mm or inch)")),
            };
        }

        if let Some(z) = settings.get_str("zero_suppression") {
            out.zero_suppression = match z.to_ascii_lowercase().as_str() {
                "decimal" => ZeroSuppression::Decimal,
                "leading" | "suppress_leading" | "tz" => ZeroSuppression::SuppressLeading,
                "trailing" | "suppress_trailing" | "lz" => ZeroSuppression::SuppressTrailing,
                "none" | "keep" | "keep_zeros" => ZeroSuppression::KeepZeros,
                _ => {
                    return Err(format!(
                        "unknown zero_suppression `{z}` (expected decimal, leading, trailing, or none)"
                    ))
                }
            };
        }

        if let Some(cf) = settings.get_str("coordinate_format") {
            out.coordinate_format = Some(CoordinateFormat::parse(cf)?);
        }

        Ok(out)
    }
}

/// NC route file generator (`"nc_route"`) exporting board outlines and internal cut-outs.
pub struct NcRouteGenerator;

impl Generator for NcRouteGenerator {
    fn id(&self) -> &'static str {
        "nc_route"
    }

    fn settings(&self) -> Schema {
        Schema::new()
            .field(
                "tool_diameter",
                SettingKind::Float,
                "Routing bit diameter in mm (default 2.0)",
            )
            .field(
                "compensation",
                SettingKind::Text,
                "Tool compensation side: none (default, path on outline), outside, or inside",
            )
            .field(
                "origin",
                SettingKind::Text,
                "Coordinate origin: absolute (default), user, drill, or aux",
            )
            .field("units", SettingKind::Text, "Coordinate units: mm (default) or inch")
            .field(
                "zero_suppression",
                SettingKind::Text,
                "Zero suppression: decimal (default), leading, trailing, or none",
            )
            .field(
                "coordinate_format",
                SettingKind::Text,
                "Coordinate digit format (e.g. 3.3 for mm, 2.4 for inch)",
            )
            .field("name", SettingKind::Text, "Optional output label")
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let parsed = NcRouteSettings::from_settings(settings)?;
        let origin = resolve_drill_origin(&snapshot.board, parsed.origin);
        let text = render_nc_route(&snapshot.board, origin, &parsed)?;
        sink.push_text(format!("{}.rou", snapshot.name), text);
        Ok(())
    }
}

/// Render an NC route file for `b` using default settings and absolute origin `(0, 0)`.
pub fn nc_route(b: &Board) -> String {
    render_nc_route(b, Point::ZERO, &NcRouteSettings::default())
        .expect("default decimal format cannot overflow")
}

/// One segment in board coordinates (nm, Y-down).
#[derive(Clone, Debug)]
enum RouteSeg {
    Line {
        a: Point,
        b: Point,
    },
    Arc {
        a: Point,
        b: Point,
        center: Point,
        /// True when `G02` (clockwise in Y-up output coordinates).
        cw_out: bool,
    },
}

impl RouteSeg {
    fn start(&self) -> Point {
        match *self {
            Self::Line { a, .. } | Self::Arc { a, .. } => a,
        }
    }

    fn end(&self) -> Point {
        match *self {
            Self::Line { b, .. } | Self::Arc { b, .. } => b,
        }
    }

    fn reversed(&self) -> Self {
        match *self {
            Self::Line { a, b } => Self::Line { a: b, b: a },
            Self::Arc {
                a,
                b,
                center,
                cw_out,
            } => Self::Arc {
                a: b,
                b: a,
                center,
                cw_out: !cw_out,
            },
        }
    }
}

#[derive(Clone, Debug)]
enum LoopGeom {
    Circle { center: Point, radius: Nm },
    Path(Vec<RouteSeg>),
}

fn close_pts(a: Point, b: Point) -> bool {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    dx.abs() < CHAIN_EPS && dy.abs() < CHAIN_EPS
}

fn collect_edge_loops(b: &Board) -> Vec<LoopGeom> {
    let mut open_segs: Vec<RouteSeg> = Vec::new();
    let mut closed_loops: Vec<LoopGeom> = Vec::new();

    let mut process_graphic = |g: &Graphic| match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            if *a != *b {
                open_segs.push(RouteSeg::Line { a: *a, b: *b });
            }
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            if let Some(arc) = ArcC::from_3pts(P::from(*start), P::from(*mid), P::from(*end)) {
                closed_or_open_arc(*start, *end, arc, &mut open_segs);
            } else if *start != *end {
                open_segs.push(RouteSeg::Line { a: *start, b: *end });
            }
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if *radius > 0 {
                closed_loops.push(LoopGeom::Circle {
                    center: *center,
                    radius: *radius,
                });
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let x0 = a.x.min(b.x);
            let x1 = a.x.max(b.x);
            let y0 = a.y.min(b.y);
            let y1 = a.y.max(b.y);
            if x1 > x0 && y1 > y0 {
                let p0 = Point::new(x0, y0);
                let p1 = Point::new(x1, y0);
                let p2 = Point::new(x1, y1);
                let p3 = Point::new(x0, y1);
                closed_loops.push(LoopGeom::Path(vec![
                    RouteSeg::Line { a: p0, b: p1 },
                    RouteSeg::Line { a: p1, b: p2 },
                    RouteSeg::Line { a: p2, b: p3 },
                    RouteSeg::Line { a: p3, b: p0 },
                ]));
            }
        }
        GraphicGeom::Poly(pts) => {
            if pts.len() >= 3 {
                let mut segs = Vec::with_capacity(pts.len());
                let n = if pts.first() == pts.last() {
                    pts.len() - 1
                } else {
                    pts.len()
                };
                for i in 0..n {
                    let p0 = pts[i];
                    let p1 = pts[(i + 1) % n];
                    if p0 != p1 {
                        segs.push(RouteSeg::Line { a: p0, b: p1 });
                    }
                }
                if !segs.is_empty() {
                    closed_loops.push(LoopGeom::Path(segs));
                }
            }
        }
        GraphicGeom::Text { .. } => {}
    };

    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        process_graphic(&resolved_graphic(b, None, g));
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            process_graphic(&resolved_graphic(b, Some(f), g));
        }
    }

    // Chain open segments into closed loops.
    let mut used = vec![false; open_segs.len()];
    for start_idx in 0..open_segs.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let mut chain = vec![open_segs[start_idx].clone()];
        let chain_start = chain[0].start();
        let mut cur_end = chain[0].end();

        while !close_pts(cur_end, chain_start) {
            let mut found = None;
            for (idx, seg) in open_segs.iter().enumerate() {
                if used[idx] {
                    continue;
                }
                if close_pts(cur_end, seg.start()) {
                    found = Some((idx, false));
                    break;
                }
                if close_pts(cur_end, seg.end()) {
                    found = Some((idx, true));
                    break;
                }
            }
            let Some((idx, rev)) = found else {
                break;
            };
            used[idx] = true;
            let next_seg = if rev {
                open_segs[idx].reversed()
            } else {
                open_segs[idx].clone()
            };
            cur_end = next_seg.end();
            chain.push(next_seg);
        }

        if close_pts(cur_end, chain_start) && !chain.is_empty() {
            closed_loops.push(LoopGeom::Path(chain));
        }
    }

    closed_loops
}

fn closed_or_open_arc(start: Point, end: Point, arc: ArcC, out: &mut Vec<RouteSeg>) {
    let center = Point::new(arc.c.x.round() as Nm, arc.c.y.round() as Nm);
    // In board Y-down coordinates, positive sweep is clockwise in Y-up output coordinates (G02).
    let cw_out = arc.sweep > 0.0;
    out.push(RouteSeg::Arc {
        a: start,
        b: end,
        center,
        cw_out,
    });
}

fn sample_loop(lp: &LoopGeom) -> Vec<P> {
    match lp {
        LoopGeom::Circle { center, radius } => {
            let cx = center.x as f64;
            let cy = center.y as f64;
            let r = *radius as f64;
            let steps = arc_sample_steps(r, std::f64::consts::TAU).max(MIN_CIRCLE_SAMPLE_STEPS);
            (0..steps)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64 / steps as f64);
                    P::new(cx + r * a.cos(), cy + r * a.sin())
                })
                .collect()
        }
        LoopGeom::Path(segs) => {
            let mut pts = Vec::new();
            for seg in segs {
                match *seg {
                    RouteSeg::Line { a, .. } => pts.push(P::from(a)),
                    RouteSeg::Arc {
                        a,
                        b,
                        center,
                        cw_out,
                    } => {
                        let c = P::from(center);
                        let pa = P::from(a);
                        let pb = P::from(b);
                        let r = pa.sub(c).len();
                        let a0 = (pa.y - c.y).atan2(pa.x - c.x);
                        let a1 = (pb.y - c.y).atan2(pb.x - c.x);
                        let tau = std::f64::consts::TAU;
                        let sweep = if cw_out {
                            let mut d = (a1 - a0).rem_euclid(tau);
                            if d < 1e-9 {
                                d = tau;
                            }
                            d
                        } else {
                            let mut d = (a1 - a0).rem_euclid(tau);
                            if d > 0.0 {
                                d -= tau;
                            }
                            if d.abs() < 1e-9 {
                                -tau
                            } else {
                                d
                            }
                        };
                        let steps = arc_sample_steps(r, sweep);
                        for s in 0..steps {
                            let ang = a0 + sweep * (s as f64 / steps as f64);
                            pts.push(P::new(c.x + r * ang.cos(), c.y + r * ang.sin()));
                        }
                    }
                }
            }
            pts
        }
    }
}

fn loop_sort_key(pts: &[P]) -> (i64, i64, i64, i64) {
    let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min).round() as i64;
    let min_y = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min).round() as i64;
    let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max).round() as i64;
    let max_y = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max).round() as i64;
    (min_x, min_y, max_x, max_y)
}

/// Render an NC route file from all `Edge.Cuts` bodies and internal cut-outs on `b`.
pub fn render_nc_route(
    b: &Board,
    origin: Point,
    settings: &NcRouteSettings,
) -> Result<String, String> {
    if settings.tool_diameter_nm <= 0 {
        return Err("setting `tool_diameter` must be above 0 mm".into());
    }

    let fmt = settings
        .coordinate_format
        .unwrap_or_else(|| CoordinateFormat::default_for(settings.units));
    let use_default_mm = settings.coordinate_format.is_none();

    let raw_loops = collect_edge_loops(b);
    let sampled: Vec<Vec<P>> = raw_loops.iter().map(sample_loop).collect();

    // Classify outer contours (even nesting depth) vs internal cut-outs (odd nesting depth).
    let mut depths = vec![0usize; raw_loops.len()];
    let mut is_cutout = vec![false; raw_loops.len()];
    for i in 0..raw_loops.len() {
        let Some(&probe) = sampled[i].first() else {
            continue;
        };
        let mut depth = 0usize;
        for (j, other) in sampled.iter().enumerate() {
            if i != j && other.len() >= 3 && pt_in_poly(probe, other) {
                depth += 1;
            }
        }
        depths[i] = depth;
        is_cutout[i] = depth % 2 == 1;
    }

    // Group each cut-out with its immediately enclosing outer contour and emit cut-outs before
    // that body's outer contour (so internal cut-outs are routed before the body is cut free).
    let bboxes: Vec<(i64, i64, i64, i64)> = sampled.iter().map(|pts| loop_sort_key(pts)).collect();
    let mut group_idx = vec![0usize; raw_loops.len()];
    for i in 0..raw_loops.len() {
        if !is_cutout[i] {
            group_idx[i] = i;
            continue;
        }
        let Some(&probe) = sampled[i].first() else {
            group_idx[i] = i;
            continue;
        };
        group_idx[i] = (0..raw_loops.len())
            .filter(|&j| {
                j != i && !is_cutout[j] && sampled[j].len() >= 3 && pt_in_poly(probe, &sampled[j])
            })
            .max_by_key(|&j| depths[j])
            .unwrap_or(i);
    }

    let mut order: Vec<(usize, bool)> = (0..raw_loops.len()).map(|i| (i, is_cutout[i])).collect();
    order.sort_by_key(|&(i, cut)| {
        let g = group_idx[i];
        let is_outer = u8::from(!cut);
        (bboxes[g], g, is_outer, bboxes[i])
    });

    let mut s = String::new();
    s.push_str("M48\n; ROUTE file {ticad}\n; #@! TF.FileFunction,Profile,NP\n");
    let _ = writeln!(
        s,
        "; Tool compensation: {}",
        settings.compensation.header_description()
    );
    s.push_str("FMAT,2\n");
    let _ = writeln!(
        s,
        "{}",
        header_format_line(settings.units, settings.zero_suppression, fmt)
    );
    let _ = writeln!(
        s,
        "T1C{}",
        fmt_tool_diameter(settings.tool_diameter_nm, settings.units)
    );
    s.push_str("%\nG90\nT1\n");

    let f = |n: Nm| fmt_coord(n, settings.units, settings.zero_suppression, fmt, use_default_mm);
    let tool_radius = settings.tool_diameter_nm as f64 / 2.0;

    for (idx, cutout) in order {
        let delta = match (settings.compensation, cutout) {
            (ToolCompensation::None, _) => 0.0,
            (ToolCompensation::Outside, false) | (ToolCompensation::Inside, true) => tool_radius,
            (ToolCompensation::Outside, true) | (ToolCompensation::Inside, false) => -tool_radius,
        };

        let loop_to_emit = if delta == 0.0 {
            vec![raw_loops[idx].clone()]
        } else {
            match &raw_loops[idx] {
                LoopGeom::Circle { center, radius } => {
                    let eff_r = (*radius as f64 + delta).round() as Nm;
                    if eff_r <= 0 {
                        return Err(format!(
                            "tool radius {} nm exceeds circle cut-out radius {} nm",
                            tool_radius.round() as Nm,
                            radius
                        ));
                    }
                    vec![LoopGeom::Circle {
                        center: *center,
                        radius: eff_r,
                    }]
                }
                LoopGeom::Path(_) => {
                    let pts = &sampled[idx];
                    if pts.len() < 3 || ring_area(pts).abs() < 1.0 {
                        continue;
                    }
                    let offset_polys = offset_ring(pts, delta);
                    offset_polys
                        .rings()
                        .iter()
                        .filter(|r| r.len() >= 3)
                        .map(|r| {
                            let mut segs = Vec::with_capacity(r.len());
                            for k in 0..r.len() {
                                let a = Point::new(r[k].x.round() as Nm, r[k].y.round() as Nm);
                                let b = Point::new(
                                    r[(k + 1) % r.len()].x.round() as Nm,
                                    r[(k + 1) % r.len()].y.round() as Nm,
                                );
                                if a != b {
                                    segs.push(RouteSeg::Line { a, b });
                                }
                            }
                            LoopGeom::Path(segs)
                        })
                        .collect()
                }
            }
        };

        for lp in loop_to_emit {
            emit_loop(&mut s, &lp, origin, &f)?;
        }
    }

    s.push_str("M30\n");
    Ok(s)
}

fn emit_loop(
    s: &mut String,
    lp: &LoopGeom,
    origin: Point,
    f: &impl Fn(Nm) -> Result<String, String>,
) -> Result<(), String> {
    match lp {
        LoopGeom::Circle { center, radius } => {
            let p_right = Point::new(center.x + radius, center.y);
            let p_left = Point::new(center.x - radius, center.y);
            let segs = [
                RouteSeg::Arc {
                    a: p_right,
                    b: p_left,
                    center: *center,
                    cw_out: false,
                },
                RouteSeg::Arc {
                    a: p_left,
                    b: p_right,
                    center: *center,
                    cw_out: false,
                },
            ];
            emit_segs(s, &segs, origin, f)
        }
        LoopGeom::Path(segs) => emit_segs(s, segs, origin, f),
    }
}

fn emit_segs(
    s: &mut String,
    segs: &[RouteSeg],
    origin: Point,
    f: &impl Fn(Nm) -> Result<String, String>,
) -> Result<(), String> {
    let Some(first) = segs.first() else {
        return Ok(());
    };
    let start_rel = relative_point(first.start(), origin);
    let _ = writeln!(s, "G00X{}Y{}", f(start_rel.x)?, f(-start_rel.y)?);
    s.push_str("M15\n");

    for seg in segs {
        match *seg {
            RouteSeg::Line { b, .. } => {
                let rb = relative_point(b, origin);
                let _ = writeln!(s, "G01X{}Y{}", f(rb.x)?, f(-rb.y)?);
            }
            RouteSeg::Arc {
                a,
                b,
                center,
                cw_out,
            } => {
                let ra = relative_point(a, origin);
                let rb = relative_point(b, origin);
                let rc = relative_point(center, origin);
                let i = rc.x - ra.x;
                let j = (-rc.y) - (-ra.y);
                let cmd = if cw_out { "G02" } else { "G03" };
                let _ = writeln!(
                    s,
                    "{cmd}X{}Y{}I{}J{}",
                    f(rb.x)?,
                    f(-rb.y)?,
                    f(i)?,
                    f(j)?
                );
            }
        }
    }

    s.push_str("M16\n");
    Ok(())
}
