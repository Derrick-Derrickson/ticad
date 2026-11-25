//! Angular, radius, diameter and centre-mark dimensions.
//!
//! An angular dimension is anchored to three points: the end of the first line or edge (`a`), the
//! common apex (`b`) and the end of the second (`c`). The angle is taken from the exact integer
//! cross and dot products of the two rays; only the final `atan2` is floating point, and the
//! result is rounded to the micro-degree. `reflex` selects the larger of the two angles the rays
//! make, so both the acute and the reflex case can be chosen.
//!
//! Limits: both rays must start at the same apex point (`b`). Two edges that only meet at an
//! extended intersection (the lines do not share an end) cannot be measured, and the value is
//! then absent. The unsigned angle `inner` is in [0, 180] degrees, so it can be obtuse.
//!
//! A radius, diameter or centre mark is anchored to the centre of an arc or circle (`a`, an
//! [`Anchor::ArcCentre`]) and optionally to a point of its rim (`b`). Without a rim anchor the
//! rim is the circle's point at zero degrees or the start of the arc, so the dimension follows
//! the size of its item.

use crate::annot::anchor::Anchor;
use crate::annot::dimension::{arrowhead, unit, value, DimKind, DimLayout};
use crate::board::{Board, Graphic, GraphicGeom, Shape};
use crate::units::{fmt_mm, Nm, Point};
use std::f64::consts::TAU;

/// Arm half-length of a centre mark, and radius of an angular dimension's arc, when `height` is 0.
const DEFAULT_LEN: Nm = 1_000_000;

/// The arm half-length of a centre mark with stored `height`: the default when `height` is 0.
pub fn arm_length(height: Nm) -> Nm {
    if height == 0 {
        DEFAULT_LEN
    } else {
        height.abs()
    }
}
/// Segments of the angular dimension's arc.
const ARC_STEPS: usize = 24;

/// The rim point an arc or circle with centre `uuid` gives a radial dimension that names no rim
/// anchor: the circle's point at zero degrees, or the start of an arc.
pub fn default_rim(b: &Board, uuid: &str) -> Option<Point> {
    let g: Option<&Graphic> = b.graphics.iter().chain(b.footprints.iter().flat_map(|f| f.graphics.iter())).find(|g| g.uuid == uuid);
    if let Some(Graphic { geom: GraphicGeom::Simple(Shape::Circle { center, radius }), .. }) = g {
        return Some(Point::new(center.x + radius, center.y));
    }
    Anchor::TrackEnd { uuid: uuid.to_owned(), end: 0 }.resolve(b).or_else(|| Anchor::Vertex { uuid: uuid.to_owned(), index: 0 }.resolve(b))
}

/// Measured angle at the apex of an angular dimension, in micro-degrees; the reflex angle when
/// `reflex`. None when a ray has no length.
pub fn angle_udeg(pts: &[Point; 3], reflex: bool) -> Option<Nm> {
    let (u, v) = rays(pts);
    if u == (0, 0) || v == (0, 0) {
        return None;
    }
    let (cross, dot) = cross_dot(u, v);
    // Unsigned angle between the rays, in [0, 180] degrees (it can be obtuse); exact inputs, so the
    // only rounding is the atan2 and the last one.
    let inner = (cross.unsigned_abs() as f64).atan2(dot as f64).to_degrees();
    let inner = (inner * 1e6).round() as Nm;
    Some(if reflex { 360_000_000 - inner } else { inner })
}

/// The lines and the text of an angular dimension: an arc of radius `height` (default
/// [`DEFAULT_LEN`]) at the apex from the first ray to the second, extension lines from the ray
/// ends to the arc, arrowheads at both ends of the arc.
pub fn angular_layout(pts: [Point; 3], height: Nm, reflex: bool, arrow: f64) -> DimLayout {
    let apex = pts[1];
    let (u, v) = rays(&pts);
    let (cross, dot) = cross_dot(u, v);
    let s = (cross as f64).atan2(dot as f64);
    // The signed sweep from the first ray to the second, or the other way round for a reflex angle.
    let sweep = match (reflex, s >= 0.0) {
        (true, true) => s - TAU,
        (true, false) => s + TAU,
        (false, _) => s,
    };
    let a0 = (u.1 as f64).atan2(u.0 as f64);
    let r = arm_length(height) as f64;
    let at = |ang: f64| Point::new(apex.x + (r * ang.cos()).round() as Nm, apex.y + (r * ang.sin()).round() as Nm);
    let (start, end) = (at(a0), at(a0 + sweep));
    let mut lines = Vec::new();
    let mut prev = start;
    for i in 1..=ARC_STEPS {
        let p = at(a0 + sweep * i as f64 / ARC_STEPS as f64);
        lines.push((prev, p));
        prev = p;
    }
    for (tip, arc) in [(pts[0], start), (pts[2], end)] {
        if tip != arc {
            lines.push((tip, arc));
        }
    }
    // Arrowheads point along the arc: into it from its start, and back into it from its end.
    let dir = if sweep >= 0.0 { 1.0 } else { -1.0 };
    lines.extend(arrowhead(start, (-dir * a0.sin(), dir * a0.cos()), arrow));
    let a1 = a0 + sweep;
    lines.extend(arrowhead(end, (dir * a1.sin(), -dir * a1.cos()), arrow));
    let text = format_udeg(angle_udeg(&pts, reflex).unwrap_or(0));
    DimLayout { lines, texts: vec![(at(a0 + sweep / 2.0), text)], anchored: true, ..Default::default() }
}

/// The lines and text of a radius, diameter or centre mark from its centre `pts[0]` and rim point
/// `pts[1]`. A radius is a line from the centre to the rim with an arrowhead on the rim; a
/// diameter runs through the centre with arrowheads at both rims; a centre mark is a cross whose
/// arms have length `height` (default [`DEFAULT_LEN`]).
pub fn radial_layout(kind: DimKind, pts: [Point; 3], height: Nm, arrow: f64) -> DimLayout {
    let (c, rim) = (pts[0], pts[1]);
    let r = value(DimKind::Aligned, c, rim);
    let mut lines = Vec::new();
    let mut texts = Vec::new();
    match kind {
        DimKind::Diameter => {
            let opp = Point::new(2 * c.x - rim.x, 2 * c.y - rim.y);
            let (ux, uy) = unit(((c.x - rim.x) as f64, (c.y - rim.y) as f64));
            lines.push((opp, rim));
            lines.extend(arrowhead(rim, (ux, uy), arrow));
            lines.extend(arrowhead(opp, (-ux, -uy), arrow));
            texts.push((c, format!("D{}", fmt_mm(2 * r))));
        }
        DimKind::CentreMark => {
            let arm = arm_length(height);
            lines.push((Point::new(c.x - arm, c.y), Point::new(c.x + arm, c.y)));
            lines.push((Point::new(c.x, c.y - arm), Point::new(c.x, c.y + arm)));
        }
        _ => {
            let (ux, uy) = unit(((c.x - rim.x) as f64, (c.y - rim.y) as f64));
            lines.push((c, rim));
            lines.extend(arrowhead(rim, (ux, uy), arrow));
            texts.push((Point::new((c.x + rim.x) / 2, (c.y + rim.y) / 2), format!("R{}", fmt_mm(r))));
        }
    }
    DimLayout { lines, texts, anchored: true, ..Default::default() }
}

/// `micro-degrees` as `deg.mmm deg`, for example `90.000 deg`.
pub fn format_udeg(v: Nm) -> String {
    format!("{}.{:03} deg", v / 1_000_000, (v % 1_000_000) / 1_000)
}

/// The rays from the apex (`pts[1]`) to `pts[0]` and to `pts[2]`, in nm.
fn rays(pts: &[Point; 3]) -> ((i128, i128), (i128, i128)) {
    let ap = pts[1];
    let u = ((pts[0].x - ap.x) as i128, (pts[0].y - ap.y) as i128);
    let v = ((pts[2].x - ap.x) as i128, (pts[2].y - ap.y) as i128);
    (u, v)
}

/// Cross and dot products of two rays, exact in 128-bit integers.
fn cross_dot(u: (i128, i128), v: (i128, i128)) -> (i128, i128) {
    (u.0 * v.1 - u.1 * v.0, u.0 * v.0 + u.1 * v.1)
}
