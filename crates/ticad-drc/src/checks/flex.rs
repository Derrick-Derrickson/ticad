//! Rigid-flex bend-area DRC checks (REQ_BRD_027, ARCH_DRC_003):
//! - No via or component in a bend area (`flex_bend_area`)
//! - Coverlay-to-pad clearance (`flex_coverlay_clearance`)
//! - Stiffener-to-bend clearance (`flex_stiffener_clearance`)
//! - Track direction across bend (`flex_bend_track_angle`)
//!
//! All checks short-circuit when the board has no [`RegionKind::Flex`] regions so non-flex
//! boards pay nothing.

use ticad_geom::index::pad_prims;
use ticad_geom::par::{one_task, Cancelled};
use ticad_geom::poly::{intersection, Polys, Rule as PolyRule};
use ticad_geom::prim::{poly_poly, pt_in_poly, pt_seg, seg_intersect, seg_poly, ArcC, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::pad::resolve_mask_paste;
use ticad_model::region::{BendLine, BoardRegion, RegionKind};
use ticad_model::stack::StackKind;
use ticad_model::{Board, Footprint, LayerId, Nm, Point, Rect, Track, TrackGeom};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{Violation, DRC_EPSILON};

/// Default minimum coverlay-to-pad clearance (0.25 mm).
const DEFAULT_COVERLAY_TO_PAD_NM: Nm = 250_000;
/// Default minimum stiffener-to-bend clearance (0.50 mm).
const DEFAULT_STIFFENER_TO_BEND_NM: Nm = 500_000;
/// Default minimum acute crossing angle (degrees) between a track and a bend line (90 deg is perpendicular).
const DEFAULT_MIN_CROSSING_ANGLE_DEG: f64 = 75.0;
/// Default maximum acute crossing angle (degrees).
const DEFAULT_MAX_CROSSING_ANGLE_DEG: f64 = 90.0;
/// Angular tolerance (degrees) to avoid boundary false positives.
const ANGLE_EPS_DEG: f64 = 0.05;

fn has_flex_regions(b: &Board) -> bool {
    b.regions.iter().any(|r| r.kind == RegionKind::Flex)
}

/// Checks that no via or component lies inside a rigid-flex bend area (REQ_BRD_027).
pub struct FlexBendAreaCheck;

impl Check for FlexBendAreaCheck {
    fn id(&self) -> &'static str {
        "flex_bend_area"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_flex_regions(ctx.board)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || bend_area_items(ctx.board, scope))
    }
}

/// Checks coverlay-to-pad clearance on flex boards (REQ_BRD_027).
pub struct FlexCoverlayClearanceCheck;

impl Check for FlexCoverlayClearanceCheck {
    fn id(&self) -> &'static str {
        "flex_coverlay_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_flex_regions(ctx.board)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || coverlay_to_pad_clearance(ctx.board, scope))
    }
}

/// Checks stiffener-to-bend clearance on flex boards (REQ_BRD_027).
pub struct FlexStiffenerClearanceCheck;

impl Check for FlexStiffenerClearanceCheck {
    fn id(&self) -> &'static str {
        "flex_stiffener_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_flex_regions(ctx.board)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || stiffener_to_bend_clearance(ctx.board, scope))
    }
}

/// Checks that tracks crossing a bend area/line do so within the permitted angle range (REQ_BRD_027).
pub struct FlexBendTrackAngleCheck;

impl Check for FlexBendTrackAngleCheck {
    fn id(&self) -> &'static str {
        "flex_bend_track_angle"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_flex_regions(ctx.board)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || track_direction_across_bend(ctx.board, scope))
    }
}

/// Registers rigid-flex bend-area DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(FlexBendAreaCheck);
    reg.register(FlexCoverlayClearanceCheck);
    reg.register(FlexStiffenerClearanceCheck);
    reg.register(FlexBendTrackAngleCheck);
}

struct BendArea {
    line: (P, P),
    unit_dir: P,
    polys: Vec<Vec<P>>,
    bbox: Rect,
}

impl BendArea {
    fn from_bend_line(bl: &BendLine, region: &BoardRegion) -> Option<Self> {
        let a = P::from(bl.line.0);
        let b = P::from(bl.line.1);
        let d = b.sub(a);
        let len = d.len();
        if len <= 0.0 {
            return None;
        }
        let unit_dir = P::new(d.x / len, d.y / len);
        let perp = P::new(-unit_dir.y, unit_dir.x);
        let arc_len = (bl.radius.max(0) as f64) * bl.angle.abs().to_radians();
        let half_w = arc_len * 0.5;

        let polys = if half_w > 0.0 {
            let rect = vec![
                a.add(perp.mul(half_w)),
                b.add(perp.mul(half_w)),
                b.sub(perp.mul(half_w)),
                a.sub(perp.mul(half_w)),
            ];
            if region.outline.len() >= 3 {
                let reg_pts: Vec<P> = region.outline.iter().copied().map(P::from).collect();
                let clipped = intersection(Polys::ring(&rect), Polys::ring(&reg_pts), PolyRule::NonZero).rings();
                if clipped.is_empty() {
                    vec![rect]
                } else {
                    clipped
                }
            } else {
                vec![rect]
            }
        } else {
            Vec::new()
        };

        let bbox = compute_bbox(&polys, a, b);
        Some(Self { line: (a, b), unit_dir, polys, bbox })
    }

    fn contains(&self, p: P) -> bool {
        if self.polys.is_empty() {
            pt_seg(p, self.line.0, self.line.1) <= DRC_EPSILON
        } else {
            self.polys.iter().any(|ring| pt_in_poly(p, ring))
        }
    }

    fn dist_to_pt(&self, p: P) -> f64 {
        if self.polys.is_empty() {
            pt_seg(p, self.line.0, self.line.1)
        } else {
            self.polys.iter().map(|ring| dist_pt_to_poly(p, ring)).fold(f64::INFINITY, f64::min)
        }
    }

    fn dist_to_poly(&self, pts: &[P]) -> f64 {
        if self.polys.is_empty() {
            seg_poly(self.line.0, self.line.1, pts)
        } else {
            self.polys.iter().map(|ring| poly_poly(pts, ring)).fold(f64::INFINITY, f64::min)
        }
    }

    fn dist_to_prim(&self, prim: &Prim) -> f64 {
        if self.polys.is_empty() {
            match *prim {
                Prim::Cap { a, b, r } => (ticad_geom::prim::seg_seg(a, b, self.line.0, self.line.1) - r).max(0.0),
                Prim::Arc { c, rad, a0, sweep, w } => {
                    let half = w * 0.5;
                    let arc = ArcC { c, r: rad, a0, sweep };
                    (ticad_geom::prim::seg_arc(self.line.0, self.line.1, &arc) - half).max(0.0)
                }
                Prim::Poly { ref pts } => seg_poly(self.line.0, self.line.1, pts),
            }
        } else {
            self.polys
                .iter()
                .map(|ring| dist_prim_to_poly(prim, ring))
                .fold(f64::INFINITY, f64::min)
        }
    }

    fn seg_crosses(&self, a: P, b: P) -> bool {
        if seg_intersect(a, b, self.line.0, self.line.1) {
            return true;
        }
        if self.polys.is_empty() {
            return ticad_geom::prim::seg_seg(a, b, self.line.0, self.line.1) <= DRC_EPSILON;
        }
        self.polys.iter().any(|ring| seg_poly(a, b, ring) <= DRC_EPSILON)
    }
}

fn compute_bbox(polys: &[Vec<P>], a: P, b: P) -> Rect {
    let mut min_x = a.x.min(b.x);
    let mut max_x = a.x.max(b.x);
    let mut min_y = a.y.min(b.y);
    let mut max_y = a.y.max(b.y);
    for ring in polys {
        for p in ring {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }
    Rect::from_points(
        Point::new(min_x.floor() as Nm, min_y.floor() as Nm),
        Point::new(max_x.ceil() as Nm, max_y.ceil() as Nm),
    )
}

fn collect_bend_areas(b: &Board) -> Vec<BendArea> {
    if !has_flex_regions(b) || b.bend_lines.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(b.bend_lines.len());
    for bl in &b.bend_lines {
        let Some(region) = b.regions.iter().find(|r| r.uuid == bl.region && r.kind == RegionKind::Flex) else {
            continue;
        };
        if let Some(ba) = BendArea::from_bend_line(bl, region) {
            out.push(ba);
        }
    }
    out
}

fn dist_pt_to_poly(p: P, pts: &[P]) -> f64 {
    if pts.len() < 3 {
        return f64::INFINITY;
    }
    if pt_in_poly(p, pts) {
        return 0.0;
    }
    let n = pts.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let d = pt_seg(p, pts[i], pts[(i + 1) % n]);
        if d < best {
            best = d;
        }
    }
    best
}

fn dist_prim_to_poly(prim: &Prim, pts: &[P]) -> f64 {
    match *prim {
        Prim::Cap { a, b, r } => (seg_poly(a, b, pts) - r).max(0.0),
        Prim::Arc { c, rad, a0, sweep, w } => {
            let half = w * 0.5;
            let arc = ArcC { c, r: rad, a0, sweep };
            let steps = 16usize;
            let mut best = f64::INFINITY;
            let mut prev = arc.point(0.0);
            for i in 1..=steps {
                let cur = arc.point(i as f64 / steps as f64);
                let d = seg_poly(prev, cur, pts);
                if d < best {
                    best = d;
                }
                prev = cur;
            }
            (best - half).max(0.0)
        }
        Prim::Poly { pts: ref q } => poly_poly(q, pts),
    }
}

fn footprint_in_bend_area(fp: &Footprint, ba: &BendArea) -> bool {
    if ba.contains(P::from(fp.pos)) {
        return true;
    }
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        if let Some(poly) = fp.courtyard(side) {
            for ring in poly.rings {
                let pts: Vec<P> = ring.into_iter().map(P::from).collect();
                if pts.len() >= 3 && ba.dist_to_poly(&pts) <= DRC_EPSILON {
                    return true;
                }
            }
        }
    }
    for pad in &fp.pads {
        for prim in pad_prims(pad) {
            if ba.dist_to_prim(&prim) <= DRC_EPSILON {
                return true;
            }
        }
    }
    false
}

fn bend_area_items(b: &Board, scope: Region) -> Vec<Violation> {
    let bend_areas = collect_bend_areas(b);
    if bend_areas.is_empty() {
        return Vec::new();
    }
    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let mut out = Vec::new();

    for (vi, via) in b.vias.iter().enumerate() {
        if !in_scope(via.pos) {
            continue;
        }
        let p = P::from(via.pos);
        let r = via.size() as f64 * 0.5;
        let hit = bend_areas.iter().any(|ba| {
            let expanded = ba.bbox.inflate(via.size());
            expanded.contains(via.pos) && (ba.contains(p) || ba.dist_to_pt(p) < r - DRC_EPSILON)
        });
        if hit {
            out.push(Violation::new(
                b,
                "flex_bend_via",
                "via in bend area",
                vec![ItemRef::Via(vi as u32)],
                via.pos,
                None,
                None,
                None,
            ));
        }
    }

    for fp in &b.footprints {
        if !in_scope(fp.pos) {
            continue;
        }
        if bend_areas.iter().any(|ba| footprint_in_bend_area(fp, ba)) {
            let mut viol = Violation::new(
                b,
                "flex_bend_component",
                "component in bend area",
                Vec::new(),
                fp.pos,
                None,
                None,
                None,
            );
            if !fp.uuid.is_empty() {
                viol.item_uuids.push(fp.uuid.clone());
            }
            out.push(viol);
        }
    }

    out
}

fn resolve_min_clearance(
    res: &Resolver,
    b: &Board,
    primary: &str,
    alias: &str,
    default_nm: Nm,
) -> Option<(Nm, Severity, String)> {
    let dummy = Subject { item: ItemRef::Via(0), net: ticad_model::NetId::NONE, prims: &[] };
    for name in [primary, alias] {
        let kind = RuleKind::Other(name.to_owned());
        let (min, _max, rule, sev) = res.item_limits_rule(b, &kind, dummy, None);
        if let Some(min) = min {
            if sev == Severity::Ignore {
                return None;
            }
            return Some((min, sev, rule.unwrap_or(name).to_owned()));
        }
    }
    Some((default_nm, Severity::Error, primary.to_owned()))
}

/// Check coverlay-to-pad clearance:
/// - For pads inside a coverlay region, `mask_margin` is the coverlay opening around the pad and
///   must meet the required clearance.
/// - For pads outside a coverlay region (including pads in an adjacent rigid region next to a
///   rigid-flex transition), the distance from the pad copper to the coverlay region's outline
///   must meet the required clearance.
fn coverlay_to_pad_clearance(b: &Board, scope: Region) -> Vec<Violation> {
    if !has_flex_regions(b) {
        return Vec::new();
    }
    let coverlays: Vec<(&BoardRegion, Vec<P>)> = b
        .regions
        .iter()
        .filter(|r| r.outline.len() >= 3 && r.stack.layers.iter().any(|l| l.kind == StackKind::Coverlay))
        .map(|r| (r, r.outline.iter().copied().map(P::from).collect()))
        .collect();
    if coverlays.is_empty() {
        return Vec::new();
    }

    let res = Resolver::new(b);
    let Some((required, sev, rule)) = resolve_min_clearance(
        &res,
        b,
        "coverlay_to_pad",
        "coverlay_clearance",
        DEFAULT_COVERLAY_TO_PAD_NM,
    ) else {
        return Vec::new();
    };

    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let mut out = Vec::new();

    for (fi, fp) in b.footprints.iter().enumerate() {
        for (pi, pad) in fp.pads.iter().enumerate() {
            let prims = pad_prims(pad);
            let pos = prims
                .first()
                .map(|pr| {
                    let a = pr.anchor();
                    Point::new(a.x.round() as Nm, a.y.round() as Nm)
                })
                .unwrap_or(pad.pos);
            if !in_scope(pos) {
                continue;
            }

            for (_cr, cr_pts) in &coverlays {
                if pt_in_poly(P::from(pos), cr_pts) {
                    let expansion = resolve_mask_paste(b, fp, pad).mask_margin;
                    if expansion < required - DRC_EPSILON as Nm {
                        out.push(
                            Violation::new(
                                b,
                                "flex_coverlay_to_pad",
                                &rule,
                                vec![ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                                pos,
                                None,
                                Some(required),
                                Some(expansion),
                            )
                            .with_severity(sev),
                        );
                        break;
                    }
                } else {
                    let min_dist = prims
                        .iter()
                        .map(|pr| dist_prim_to_poly(pr, cr_pts))
                        .fold(f64::INFINITY, f64::min);
                    if min_dist < required as f64 - DRC_EPSILON {
                        out.push(
                            Violation::new(
                                b,
                                "flex_coverlay_to_pad",
                                &rule,
                                vec![ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                                pos,
                                None,
                                Some(required),
                                Some(min_dist.round() as Nm),
                            )
                            .with_severity(sev),
                        );
                        break;
                    }
                }
            }
        }
    }

    out
}

fn stiffener_to_bend_clearance(b: &Board, scope: Region) -> Vec<Violation> {
    let bend_areas = collect_bend_areas(b);
    if bend_areas.is_empty() {
        return Vec::new();
    }
    let stiffeners: Vec<(&BoardRegion, Vec<P>)> = b
        .regions
        .iter()
        .filter(|r| r.outline.len() >= 3 && r.stack.layers.iter().any(|l| l.kind == StackKind::Stiffener))
        .map(|r| (r, r.outline.iter().copied().map(P::from).collect()))
        .collect();
    if stiffeners.is_empty() {
        return Vec::new();
    }

    let res = Resolver::new(b);
    let Some((required, sev, rule)) = resolve_min_clearance(
        &res,
        b,
        "stiffener_to_bend",
        "stiffener_clearance",
        DEFAULT_STIFFENER_TO_BEND_NM,
    ) else {
        return Vec::new();
    };

    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let mut out = Vec::new();

    for (sr, sr_pts) in &stiffeners {
        let pos = sr.outline[0];
        if !in_scope(pos) {
            continue;
        }
        let min_dist = bend_areas
            .iter()
            .map(|ba| ba.dist_to_poly(sr_pts))
            .fold(f64::INFINITY, f64::min);
        if min_dist < required as f64 - DRC_EPSILON {
            let mut viol = Violation::new(
                b,
                "flex_stiffener_to_bend",
                &rule,
                Vec::new(),
                pos,
                None,
                Some(required),
                Some(min_dist.round() as Nm),
            )
            .with_severity(sev);
            if !sr.uuid.is_empty() {
                viol.item_uuids.push(sr.uuid.clone());
            }
            out.push(viol);
        }
    }

    out
}

fn seg_intersection_point(a: P, b: P, c: P, d: P) -> Option<Point> {
    let ab = b.sub(a);
    let cd = d.sub(c);
    let denom = ab.cross(cd);
    if denom.abs() < 1e-9 {
        return None;
    }
    let ac = c.sub(a);
    let t = ac.cross(cd) / denom;
    let u = ac.cross(ab) / denom;
    if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
        let p = a.add(ab.mul(t.clamp(0.0, 1.0)));
        Some(Point::new(p.x.round() as Nm, p.y.round() as Nm))
    } else {
        None
    }
}

fn track_bend_crossing(trk: &Track, ba: &BendArea) -> Option<(f64, Point)> {
    match trk.geom {
        TrackGeom::Segment { a, b } => {
            let pa = P::from(a);
            let pb = P::from(b);
            if !ba.seg_crosses(pa, pb) {
                return None;
            }
            let d = pb.sub(pa);
            let len = d.len();
            if len <= 0.0 {
                return None;
            }
            let u = P::new(d.x / len, d.y / len);
            let cos = u.dot(ba.unit_dir).abs().clamp(0.0, 1.0);
            let deg = cos.acos().to_degrees();
            let pos = seg_intersection_point(pa, pb, ba.line.0, ba.line.1)
                .unwrap_or_else(|| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2));
            Some((deg, pos))
        }
        TrackGeom::Arc { start, mid, end } => {
            let ps = P::from(start);
            let pm = P::from(mid);
            let pe = P::from(end);
            let Some(arc) = ArcC::from_3pts(ps, pm, pe) else {
                let d = pe.sub(ps);
                let len = d.len();
                if len <= 0.0 || !ba.seg_crosses(ps, pe) {
                    return None;
                }
                let u = P::new(d.x / len, d.y / len);
                let deg = u.dot(ba.unit_dir).abs().clamp(0.0, 1.0).acos().to_degrees();
                return Some((deg, mid));
            };
            let steps = 16usize;
            let mut prev = arc.point(0.0);
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                let cur = arc.point(t);
                if ba.seg_crosses(prev, cur) {
                    let chord = cur.sub(prev);
                    let len = chord.len();
                    if len > 0.0 {
                        let u = P::new(chord.x / len, chord.y / len);
                        let deg = u.dot(ba.unit_dir).abs().clamp(0.0, 1.0).acos().to_degrees();
                        let m = prev.add(cur).mul(0.5);
                        let pos = Point::new(m.x.round() as Nm, m.y.round() as Nm);
                        return Some((deg, pos));
                    }
                }
                prev = cur;
            }
            None
        }
    }
}

fn track_direction_across_bend(b: &Board, scope: Region) -> Vec<Violation> {
    let bend_areas = collect_bend_areas(b);
    if bend_areas.is_empty() {
        return Vec::new();
    }

    let res = Resolver::new(b);
    let kind = RuleKind::Other("bend_track_angle".to_owned());
    let dummy = Subject { item: ItemRef::Via(0), net: ticad_model::NetId::NONE, prims: &[] };
    let (lim_min, lim_max, custom_rule, sev) = res.item_limits_rule(b, &kind, dummy, None);
    if sev == Severity::Ignore && custom_rule.is_some() {
        return Vec::new();
    }
    let min_deg = lim_min.map_or(DEFAULT_MIN_CROSSING_ANGLE_DEG, |m| m as f64 / 1000.0);
    let max_deg = lim_max.map_or(DEFAULT_MAX_CROSSING_ANGLE_DEG, |m| m as f64 / 1000.0);
    let rule = custom_rule.unwrap_or("bend_track_angle").to_owned();

    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let mut out = Vec::new();

    for (ti, trk) in b.tracks.iter().enumerate() {
        for ba in &bend_areas {
            if let Some((deg, pos)) = track_bend_crossing(trk, ba) {
                let bad_min = deg < min_deg - ANGLE_EPS_DEG;
                let bad_max = deg > max_deg + ANGLE_EPS_DEG;
                if bad_min || bad_max {
                    if in_scope(pos) {
                        let limit_mdeg = if bad_min {
                            (min_deg * 1000.0).round() as Nm
                        } else {
                            (max_deg * 1000.0).round() as Nm
                        };
                        out.push(
                            Violation::new(
                                b,
                                "flex_bend_track_angle",
                                &rule,
                                vec![ItemRef::Track(ti as u32)],
                                pos,
                                Some(trk.layer),
                                Some(limit_mdeg),
                                Some((deg * 1000.0).round() as Nm),
                            )
                            .with_severity(sev),
                        );
                    }
                    break;
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::layer::LayerId;
    use ticad_model::stack::{LayerStack, StackKind, StackLayer};

    fn pt_mm(x: f64, y: f64) -> Point {
        Point::new((x * 1_000_000.0).round() as Nm, (y * 1_000_000.0).round() as Nm)
    }

    fn flex_region() -> BoardRegion {
        let mut stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 200_000);
        stack.layers.push(StackLayer::new("coverlay", StackKind::Coverlay, 25_000));
        stack.assign_uids();
        BoardRegion {
            uuid: "r-flex".into(),
            name: "flex".into(),
            outline: vec![pt_mm(0.0, 0.0), pt_mm(20.0, 0.0), pt_mm(20.0, 10.0), pt_mm(0.0, 10.0)],
            stack,
            kind: RegionKind::Flex,
        }
    }

    #[test]
    fn bend_area_geometry_and_track_crossing_angles() {
        let region = flex_region();
        let bl = BendLine {
            region: "r-flex".into(),
            line: (pt_mm(10.0, 0.0), pt_mm(10.0, 10.0)),
            angle: 90.0,
            radius: 1_000_000,
            sequence: 1,
        };
        let ba = BendArea::from_bend_line(&bl, &region).expect("valid bend area");
        assert!(ba.contains(P::from(pt_mm(10.0, 5.0))));
        assert!(!ba.contains(P::from(pt_mm(5.0, 5.0))));

        let perp = Track {
            geom: TrackGeom::Segment { a: pt_mm(8.0, 5.0), b: pt_mm(12.0, 5.0) },
            width: 200_000,
            layer: LayerId::F_CU,
            net: ticad_model::NetId(1),
            locked: false,
            uuid: "t-perp".into(),
        };
        let (deg_perp, _) = track_bend_crossing(&perp, &ba).expect("perpendicular crosses bend");
        assert!((deg_perp - 90.0).abs() < 1e-3, "got {deg_perp}");

        let diag = Track {
            geom: TrackGeom::Segment { a: pt_mm(8.0, 3.0), b: pt_mm(12.0, 7.0) },
            width: 200_000,
            layer: LayerId::F_CU,
            net: ticad_model::NetId(1),
            locked: false,
            uuid: "t-diag".into(),
        };
        let (deg_diag, _) = track_bend_crossing(&diag, &ba).expect("diagonal crosses bend");
        assert!((deg_diag - 45.0).abs() < 1e-3, "got {deg_diag}");

        let outside = Track {
            geom: TrackGeom::Segment { a: pt_mm(2.0, 2.0), b: pt_mm(4.0, 4.0) },
            width: 200_000,
            layer: LayerId::F_CU,
            net: ticad_model::NetId(1),
            locked: false,
            uuid: "t-out".into(),
        };
        assert!(track_bend_crossing(&outside, &ba).is_none());
    }
}
