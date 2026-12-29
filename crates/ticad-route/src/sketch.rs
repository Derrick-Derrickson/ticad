//! Sketch routing (REQ_RTE_031): a freehand polyline, widened by a tolerance, is the channel that
//! the chosen connections are routed through.
//!
//! The search is the walkaround router confined to the channel, so every track passes the exact
//! rule check and nothing is ripped up. Several connections are ordered across the path: each
//! first gets a lane of its own, side by side in the order of its pads. If a lane is blocked, the
//! connections share the whole channel, the inner side of the bends first.
//!
//! Where an end of the sketch does not reach a pad, the channel runs straight from the pad to
//! that end.

use crate::auto::{AutoOptions, Corridor};
use crate::bundle::inside;
use crate::finish::{auto_opts_for, reached_with, route_edge_with, FinishOptions};
use crate::scope::{self, RouteScope};
use ticad_conn::RatsnestEdge;
use ticad_core::ops::Op;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use ticad_rules::stored::{self, StoredRule};

/// How far a track may stray from the sketch when the caller does not say.
pub const DEFAULT_TOLERANCE: Nm = 2_000_000;

/// The longest mitre of an offset path, as a multiple of the offset. A sharper corner is bevelled.
const MITRE_LIMIT: f64 = 2.0;

/// What to route along which sketch.
#[derive(Clone, Debug)]
pub struct SketchParams {
    /// The sketched polyline.
    pub path: Vec<Point>,
    /// Each a net name, a pad ("REF.PAD" or a UUID), a footprint UUID or a connection
    /// ("REF.PAD-REF.PAD").
    pub connections: Vec<String>,
    /// How far either side of the path the channel reaches.
    pub tolerance: Nm,
    /// Copper layers tracks may use (None: the board's routing layers).
    pub layers: Option<Vec<LayerId>>,
}

/// A connection the sketch could not take.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchFailure {
    pub net: String,
    /// The two ends, "A.1 -> B.1", in the direction of the sketch.
    pub connection: String,
    /// The furthest point along the channel the search reached, when the channel is blocked.
    pub at: Option<Point>,
    pub why: String,
}

impl std::fmt::Display for SketchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: ", self.net, self.connection)?;
        match self.at {
            Some(at) => write!(f, "the sketch is blocked: no track gets further than {at} ({})", self.why),
            None => f.write_str(&self.why),
        }
    }
}

/// The result of routing a sketch.
#[derive(Debug, Default)]
pub struct Sketched {
    /// The new copper, as the operations of one commit.
    pub ops: Vec<Op>,
    /// The connections routed, "NET A.1 -> B.1".
    pub routed: Vec<String>,
    pub failed: Vec<SketchFailure>,
}

/// Squared distance from `p` to the segment `a` to `b`, times the segment's squared length (or 1
/// for a point), in exact integers.
fn scaled_distance2(p: Point, a: Point, b: Point) -> i128 {
    let (dx, dy) = (i128::from(b.x - a.x), i128::from(b.y - a.y));
    let (px, py) = (i128::from(p.x - a.x), i128::from(p.y - a.y));
    let len2 = dx * dx + dy * dy;
    let dot = px * dx + py * dy;
    if len2 == 0 || dot <= 0 {
        (px * px + py * py).saturating_mul(len2.max(1))
    } else if dot >= len2 {
        let (qx, qy) = (px - dx, py - dy);
        (qx * qx + qy * qy).saturating_mul(len2)
    } else {
        let cross = dx * py - dy * px;
        cross.saturating_mul(cross)
    }
}

/// Reduce a pointer trail to the points that keep it within `tolerance` of itself
/// (Ramer-Douglas-Peucker). Integer arithmetic only, so equal trails give equal paths.
pub fn simplify(trail: &[Point], tolerance: Nm) -> Vec<Point> {
    let mut pts = trail.to_vec();
    pts.dedup();
    if pts.len() <= 2 {
        return pts;
    }
    let tol2 = i128::from(tolerance.max(0)).pow(2);
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut spans = vec![(0, pts.len() - 1)];
    while let Some((lo, hi)) = spans.pop() {
        let (a, b) = (pts[lo], pts[hi]);
        let (dx, dy) = (i128::from(b.x - a.x), i128::from(b.y - a.y));
        let limit = tol2.saturating_mul((dx * dx + dy * dy).max(1));
        // The furthest point of the span; the first of equals.
        let mut far = None;
        let mut most = limit;
        for (i, &p) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let d = scaled_distance2(p, a, b);
            if d > most {
                (most, far) = (d, Some(i));
            }
        }
        if let Some(i) = far {
            keep[i] = true;
            spans.push((lo, i));
            spans.push((i, hi));
        }
    }
    pts.into_iter().zip(keep).filter_map(|(p, k)| k.then_some(p)).collect()
}

/// The unit direction from `a` to `b` (two different points).
fn direction(a: Point, b: Point) -> (f64, f64) {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = dx.hypot(dy);
    (dx / len, dy / len)
}

/// Signed distance of `p` from the line through `a` to `b`; positive on the side that
/// [`offset_path`] takes a positive offset to.
fn side_of(p: Point, a: Point, b: Point) -> f64 {
    let (ux, uy) = direction(a, b);
    ux * (p.y - a.y) as f64 - uy * (p.x - a.x) as f64
}

/// The polyline `path` (no repeated points) moved `offset` to one side, with mitred corners.
fn offset_path(path: &[Point], offset: f64) -> Vec<Point> {
    let normals: Vec<(f64, f64)> = path.windows(2).map(|w| direction(w[0], w[1])).map(|(x, y)| (-y, x)).collect();
    let moved = |p: Point, n: (f64, f64), by: f64| Point::new((p.x as f64 + n.0 * by).round() as Nm, (p.y as f64 + n.1 * by).round() as Nm);
    let mut out = Vec::with_capacity(path.len());
    for (i, &p) in path.iter().enumerate() {
        let before = normals.get(i.wrapping_sub(1)).copied();
        let after = normals.get(i).copied();
        match (before, after) {
            (Some(a), Some(b)) => {
                let m = (a.0 + b.0, a.1 + b.1);
                let len2 = m.0 * m.0 + m.1 * m.1;
                // The mitre is `offset * 2 / |m|` long.
                if len2 * MITRE_LIMIT * MITRE_LIMIT >= 4.0 {
                    out.push(moved(p, m, offset * 2.0 / len2));
                } else {
                    out.push(moved(p, a, offset));
                    out.push(moved(p, b, offset));
                }
            }
            (Some(n), None) | (None, Some(n)) => out.push(moved(p, n, offset)),
            (None, None) => out.push(p),
        }
    }
    out
}

/// Which way the path turns in total: positive towards positive offsets.
fn turn(path: &[Point]) -> f64 {
    path.windows(3)
        .map(|w| {
            let (a, b) = (direction(w[0], w[1]), direction(w[1], w[2]));
            (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1)
        })
        .sum()
}

/// One connection to route, turned to run the same way as the sketch.
struct Link {
    edge: RatsnestEdge,
    /// Where its ends lie across the path: the sum of their offsets at the two ends.
    side: f64,
}

impl Link {
    fn new(path: &[Point], mut edge: RatsnestEdge) -> Link {
        let (first, last) = (path[0], path[path.len() - 1]);
        if edge.a.dist(first) + edge.b.dist(last) > edge.b.dist(first) + edge.a.dist(last) {
            std::mem::swap(&mut edge.a, &mut edge.b);
            std::mem::swap(&mut edge.a_item, &mut edge.b_item);
        }
        let side = side_of(edge.a, first, path[1]) + side_of(edge.b, path[path.len() - 2], last);
        Link { edge, side }
    }

    /// The channel along `path` from one end of this connection to the other.
    fn corridor(&self, path: &[Point], width: Nm) -> Corridor {
        let points = std::iter::once(self.edge.a).chain(path.iter().copied()).chain([self.edge.b]).collect();
        Corridor { points, width }
    }

    fn name(&self, b: &Board) -> String {
        let end = |item: ItemRef, at: Point| match item {
            ItemRef::Pad { fp, pad } => {
                let f = &b.footprints[fp as usize];
                format!("{}.{}", f.reference, f.pads[pad as usize].number)
            }
            _ => at.to_string(),
        };
        format!("{} -> {}", end(self.edge.a_item, self.edge.a), end(self.edge.b_item, self.edge.b))
    }
}

/// The selection tokens `connections` stands for: a net name becomes the net's pads.
fn items_of(b: &Board, connections: &[String]) -> Result<Vec<String>, String> {
    let mut items = Vec::new();
    for token in connections.iter().map(|c| c.trim()).filter(|c| !c.is_empty()) {
        let Some(net) = b.net(token).filter(|n| !n.is_none()) else {
            items.push(token.to_owned());
            continue;
        };
        for f in b.footprints.iter() {
            for p in f.pads.iter().filter(|p| p.net == net) {
                items.push(if p.uuid.is_empty() { format!("{}.{}", f.reference, p.number) } else { p.uuid.clone() });
            }
        }
    }
    if items.is_empty() {
        return Err("no connections chosen: name nets, pads (REF.PAD) or connections (REF.PAD-REF.PAD)".into());
    }
    Ok(items)
}

/// The one connection a sketch from the pad `start` (a UUID) to `end` asks for, as an entry of
/// [`SketchParams::connections`]: to `under_end`, the pad the sketch ends on, if that is another
/// pad of the net; else along the ratsnest line of `start` whose other end is nearest `end`.
/// None when there is no such line.
pub fn connection_from(b: &Board, start: &str, end: Point, under_end: Option<&str>) -> Option<String> {
    let (fp, pad) = scope::pad_by_uuid(b, start)?;
    let net = b.footprints[fp].pads[pad].net;
    if let Some(other) = under_end.filter(|&u| u != start)
        && scope::pad_by_uuid(b, other).is_some_and(|(f, p)| b.footprints[f].pads[p].net == net)
    {
        return Some(format!("{start}-{other}"));
    }
    let ItemRef::Pad { fp, pad } = scope::far_pad(b, ItemRef::Pad { fp: fp as u32, pad: pad as u32 }, end)? else {
        return None;
    };
    let f = &b.footprints[fp as usize];
    let far = &f.pads[pad as usize];
    let other = if far.uuid.is_empty() { format!("{}.{}", f.reference, far.number) } else { far.uuid.clone() };
    Some(format!("{start}-{other}"))
}

/// Whether copper already joins the two ends of `e`.
fn joined(b: &Board, idx: &CopperIndex, e: &RatsnestEdge) -> bool {
    let conn = ticad_conn::compute(b, idx);
    let cluster = |item: ItemRef| idx.items.iter().position(|x| x.item == item && !x.hole_only).map(|i| conn.cluster[i]);
    let a = cluster(e.a_item);
    a.is_some() && a == cluster(e.b_item)
}

/// Route `plan` in order, each connection in its own channel. With `locate`, a failure says how
/// far along the channel the search got.
fn attempt(b: &Board, plan: &[(&Link, Corridor)], options: &FinishOptions, rules: &[StoredRule], locate: bool) -> Sketched {
    let mut work = b.clone();
    let mut done = Sketched::default();
    for (link, corridor) in plan {
        let e = &link.edge;
        let idx = CopperIndex::build(&work);
        if joined(&work, &idx, e) {
            continue;
        }
        let ao = AutoOptions { corridor: Some(corridor.clone()), ..auto_opts_for(options, &work, rules, e.net) };
        let why = match route_edge_with(&work, &idx, e, &ao) {
            Ok(r) if inside(corridor, &r) => {
                for t in &r.tracks {
                    work.tracks.push(t.clone());
                }
                for v in &r.vias {
                    work.vias.push(v.clone());
                }
                for g in &r.groups {
                    work.groups.push(g.clone());
                }
                done.routed.push(format!("{} {}", work.net_name(e.net), link.name(&work)));
                done.ops.extend(r.commit_ops());
                continue;
            }
            Ok(_) => "the path left the corridor".to_owned(),
            Err(why) => why,
        };
        let at = if locate { reached_with(&work, &idx, e, &ao) } else { None };
        done.failed.push(SketchFailure { net: work.net_name(e.net).to_owned(), connection: link.name(&work), at, why });
    }
    done
}

/// Route the chosen connections along the sketch. Connections already routed are left alone; the
/// ones that do not fit are reported and get no copper.
pub fn route(b: &Board, p: &SketchParams) -> Result<Sketched, String> {
    if p.tolerance <= 0 {
        return Err("the tolerance must be positive".into());
    }
    let mut path = p.path.clone();
    path.dedup();
    if path.len() < 2 {
        return Err("sketch at least two different points".into());
    }
    let rules = stored::stored_rules(b);
    let targets = scope::resolve(b, &RouteScope::Selection(items_of(b, &p.connections)?), &rules)?;
    let mut links: Vec<Link> = targets.missing(b, &rules).into_iter().map(|e| Link::new(&path, e)).collect();
    if links.is_empty() {
        return Ok(Sketched::default());
    }
    links.sort_by(|x, y| x.side.total_cmp(&y.side));
    let options = FinishOptions { layers: p.layers.clone(), ..Default::default() };
    let width = p.tolerance.saturating_mul(2);

    let lanes = (links.len() > 1).then(|| {
        let lane = width / links.len() as Nm;
        let plan: Vec<(&Link, Corridor)> = links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                let offset = -(p.tolerance as f64) + (i as f64 + 0.5) * lane as f64;
                (link, link.corridor(&offset_path(&path, offset), lane))
            })
            .collect();
        attempt(b, &plan, &options, &rules, false)
    });
    if let Some(done) = &lanes
        && done.failed.is_empty()
    {
        return Ok(lanes.unwrap_or_default());
    }

    let mut plan: Vec<(&Link, Corridor)> = links.iter().map(|link| (link, link.corridor(&path, width))).collect();
    if turn(&path) > 0.0 {
        plan.reverse();
    }
    let shared = attempt(b, &plan, &options, &rules, true);
    Ok(match lanes {
        Some(l) if l.routed.len() > shared.routed.len() => l,
        _ => shared,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(v: &[(f64, f64)]) -> Vec<Point> {
        v.iter().map(|&(x, y)| Point::mm(x, y)).collect()
    }

    #[test]
    fn simplify_keeps_corners_and_drops_jitter() {
        let trail = pts(&[(0.0, 0.0), (1.0, 0.05), (1.0, 0.05), (2.0, -0.05), (5.0, 0.0), (5.02, 2.0), (5.0, 5.0)]);
        let got = simplify(&trail, mm_f64(0.25));
        assert_eq!(got, pts(&[(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)]));
        assert_eq!(got, simplify(&trail, mm_f64(0.25)));
    }

    #[test]
    fn simplify_keeps_a_closed_stroke() {
        let trail = pts(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 0.0)]);
        assert_eq!(simplify(&trail, mm_f64(0.25)), trail);
    }

    #[test]
    fn offset_path_mitres_a_right_angle() {
        let path = pts(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        assert_eq!(offset_path(&path, mm_f64(1.0) as f64), pts(&[(0.0, 1.0), (9.0, 1.0), (9.0, 10.0)]));
        assert!(turn(&path) > 0.0);
        assert!(side_of(Point::mm(1.0, 1.0), path[0], path[1]) > 0.0);
    }

    #[test]
    fn offset_path_bevels_a_reversal() {
        let path = pts(&[(0.0, 0.0), (10.0, 0.0), (0.0, 0.0)]);
        assert_eq!(offset_path(&path, mm_f64(1.0) as f64), pts(&[(0.0, 1.0), (10.0, 1.0), (10.0, -1.0), (0.0, -1.0)]));
    }
}
