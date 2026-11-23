//! Push-and-shove: a new segment pushes other nets' tracks aside instead of being rejected.
//!
//! The model follows KiCad's interactive router. A *line* is a chain of same-net,
//! same-layer tracks between fixed points (pads, vias, branch points, free ends). A line in
//! the way is reshaped around an octagonal hull of the pushing segment, inflated by the
//! required clearance plus half of both widths, on the side the line already lies. Its ends
//! never move, so connectivity is unchanged. Whatever the moved line now hits is found with a
//! region DRC (exact rules, custom rules included): another net's track is pushed in turn;
//! anything fixed (pad, locked item, the route being drawn) makes the push fail.
//!
//! A via in the way (or one holding the end of a line that must move) is moved straight away
//! from the pusher until it clears, taking the ends of its attached tracks with it; a moved via
//! pushes whatever it then hits, like a moved line.

use std::collections::{HashMap, HashSet};
use ticad_core::new_uuid;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;

/// The edit a successful push makes.
#[derive(Debug, Clone, Default)]
pub struct Pushed {
    /// Uuids of the original tracks that were reshaped away.
    pub removed: Vec<String>,
    /// Their replacements.
    pub added: Vec<Track>,
    /// Nets whose tracks moved.
    pub nets: Vec<NetId>,
    /// Lines reshaped.
    pub lines: usize,
    /// Uuids of the original vias that moved.
    pub removed_vias: Vec<String>,
    /// The vias at their new positions.
    pub added_vias: Vec<Via>,
}

/// Push other nets' tracks out of the way of `seg`. `pending` are the route's uncommitted
/// tracks and vias (fixed: they may not be pushed). At most `max_lines` lines are reshaped.
pub fn push(b: &Board, pending: &[Track], pending_vias: &[Via], seg: &Track, max_lines: usize) -> Result<Pushed, String> {
    let mut work = b.clone();
    // The route itself goes on the working board as fixed geometry; `seg` pushes.
    let mut fixed: HashSet<String> = HashSet::new();
    let mut movers: HashSet<String> = HashSet::new();
    for t in pending {
        let mut t = t.clone();
        if t.uuid.is_empty() {
            t.uuid = new_uuid();
        }
        fixed.insert(t.uuid.clone());
        work.tracks.push(t);
    }
    for v in pending_vias {
        let mut v = v.clone();
        if v.uuid.is_empty() {
            v.uuid = new_uuid();
        }
        fixed.insert(v.uuid.clone());
        work.vias.push(v);
    }
    let mut s = seg.clone();
    s.uuid = new_uuid();
    let seg_uuid = s.uuid.clone();
    movers.insert(seg_uuid.clone());
    work.tracks.push(s);

    let original: HashSet<String> = b.tracks.iter().map(|t| t.uuid.clone()).collect();
    let original_vias: HashSet<String> = b.vias.iter().map(|v| v.uuid.clone()).collect();
    let mut removed: Vec<String> = Vec::new();
    let mut removed_vias: Vec<String> = Vec::new();
    let mut nets: Vec<NetId> = Vec::new();
    let (mut lines, mut vias_moved) = (0, 0);
    let mut area = ticad_model::geom::track_bbox(seg);
    for _ in 0..max_lines * 3 + 3 {
        let idx = CopperIndex::build(&work);
        let opt = ticad_drc::DrcOptions { region: Some(area.inflate(1_000_000)), skip_unconnected: true };
        let viol = ticad_drc::copper_clearance(&work, &idx, &opt);
        let uuid_of = |it: ItemRef| match it {
            ItemRef::Track(i) => Some(work.tracks[i as usize].uuid.as_str()),
            ItemRef::Via(i) => Some(work.vias[i as usize].uuid.as_str()),
            _ => None,
        };
        // A violation between something that moved and something else.
        // Zone fills are not obstacles while routing (they are refilled afterwards).
        let hit = viol.iter().filter(|v| !v.items.iter().any(|i| matches!(i, ItemRef::ZoneFill { .. }))).find_map(|v| {
            let (a, c) = (v.items[0], v.items[1]);
            let am = uuid_of(a).is_some_and(|u| movers.contains(u));
            let cm = uuid_of(c).is_some_and(|u| movers.contains(u));
            match (am, cm) {
                (true, false) => Some((a, c, v.required.unwrap_or(0), v.kind)),
                (false, true) => Some((c, a, v.required.unwrap_or(0), v.kind)),
                // Two moved items: the new segment always pushes; otherwise the first one does.
                (true, true) if uuid_of(c) == Some(seg_uuid.as_str()) => Some((c, a, v.required.unwrap_or(0), v.kind)),
                (true, true) => Some((a, c, v.required.unwrap_or(0), v.kind)),
                _ => None,
            }
        });
        let Some((mover, other, req, kind)) = hit else {
            // Clean: everything that moved clears everything else. A pushed net must still be
            // connected exactly as before (a track attached mid-segment would come loose).
            let mut check = work.clone();
            check.tracks.retain(|t| !fixed.contains(&t.uuid) && t.uuid != seg_uuid);
            check.vias.retain(|v| !fixed.contains(&v.uuid));
            let count = |bd: &Board, n: NetId| ticad_conn::ratsnest(bd).iter().filter(|e| e.net == n).count();
            for &n in &nets {
                if count(&check, n) != count(b, n) {
                    return Err(format!("pushing [{}] would disconnect it (something joins it mid-track)", b.net_name(n)));
                }
            }
            let added: Vec<Track> = work.tracks.iter().filter(|t| movers.contains(&t.uuid) && t.uuid != seg_uuid).cloned().collect();
            let added_vias: Vec<Via> = work.vias.iter().filter(|v| movers.contains(&v.uuid)).cloned().collect();
            return Ok(Pushed { removed, added, nets, lines, removed_vias, added_vias });
        };
        // The pushing item as a track (a via pushes as a dot as wide as its pad).
        let pusher = match mover {
            ItemRef::Track(mi) => work.tracks[mi as usize].clone(),
            ItemRef::Via(vi) => {
                let v = &work.vias[vi as usize];
                Track { geom: TrackGeom::Segment { a: v.pos, b: v.pos }, width: v.size, layer: v.layers.0, net: v.net, locked: false, uuid: v.uuid.clone() }
            }
            _ => return Err("a moved item is neither a track nor a via".into()),
        };
        let mut st = State { fixed: &fixed, seg_uuid: &seg_uuid, original: &original, original_vias: &original_vias, movers: &mut movers, removed: &mut removed, removed_vias: &mut removed_vias, area: &mut area };
        if let ItemRef::Via(vi) = other {
            if lines + vias_moved >= max_lines {
                return Err(format!("would need to push more than {max_lines} lines"));
            }
            // A hole clearance is measured to the via's drill, anything else to its pad.
            let v = &work.vias[vi as usize];
            let r = if kind == "hole_clearance" { v.drill / 2 } else { v.size / 2 };
            let net = v.net;
            push_via(&mut work, vi as usize, &pusher, req as f64 + (pusher.width / 2 + r) as f64 + 20_000.0, &mut st)?;
            if !nets.contains(&net) {
                nets.push(net);
            }
            vias_moved += 1;
            continue;
        }
        let ItemRef::Track(oi) = other else { return Err(format!("blocked by {}", ticad_drc::describe(&work, other))) };
        let o = &work.tracks[oi as usize];
        // Fixed geometry (the route, locked tracks, the new segment) cannot move; a line that was
        // already pushed can be pushed again.
        if fixed.contains(&o.uuid) || o.uuid == seg_uuid || o.locked {
            let why = if o.locked { "locked " } else if o.uuid == seg_uuid { "the new segment itself: " } else { "the route's own " };
            return Err(format!("blocked by {why}{}", ticad_drc::describe(&work, other)));
        }
        if lines + vias_moved >= max_lines {
            return Err(format!("would need to push more than {max_lines} lines"));
        }
        let line = line_of(&work, oi as usize);
        let new_pts = match reshape(&work, &line, &pusher, req) {
            Ok(p) => p,
            Err(Reshape::EndHeld(end)) => {
                // The line's end sits too close to the pusher. If a via of its own net holds it
                // there, move the via (and the line's end with it) and look again.
                let (net, w) = (o.net, o.width);
                let Some(vi) = work.vias.iter().position(|v| v.net == net && v.pos.dist(end) <= (v.size / 2) as f64) else {
                    return Err("the pushed track ends too close to the new segment (a pad holds it)".into());
                };
                let r = work.vias[vi].size / 2;
                // Far enough for both the via and the track leaving it.
                let d = req as f64 + (pusher.width / 2 + r.max(w / 2)) as f64 + 20_000.0;
                push_via(&mut work, vi, &pusher, d, &mut st)?;
                if !nets.contains(&net) {
                    nets.push(net);
                }
                vias_moved += 1;
                continue;
            }
            Err(Reshape::Failed(why)) => return Err(why),
        };
        // Replace the line's tracks with the reshaped polyline.
        let proto = work.tracks[oi as usize].clone();
        let gone: HashSet<String> = line.tracks.iter().map(|&i| work.tracks[i].uuid.clone()).collect();
        for u in &gone {
            if original.contains(u) {
                removed.push(u.clone());
            }
        }
        work.tracks.retain(|t| !gone.contains(&t.uuid));
        for w in new_pts.windows(2) {
            let t = Track { geom: TrackGeom::Segment { a: w[0], b: w[1] }, uuid: new_uuid(), locked: false, ..proto.clone() };
            area = area.union(&ticad_model::geom::track_bbox(&t));
            movers.insert(t.uuid.clone());
            work.tracks.push(t);
        }
        if !nets.contains(&proto.net) {
            nets.push(proto.net);
        }
        lines += 1;
    }
    Err("push did not converge".into())
}

/// Bookkeeping shared by the push steps.
struct State<'a> {
    fixed: &'a HashSet<String>,
    seg_uuid: &'a str,
    original: &'a HashSet<String>,
    original_vias: &'a HashSet<String>,
    movers: &'a mut HashSet<String>,
    removed: &'a mut Vec<String>,
    removed_vias: &'a mut Vec<String>,
    area: &'a mut Rect,
}

/// Move via `vi` straight away from `pusher` until its centre is `d` from the pusher's axis,
/// dragging the ends of the tracks attached to it.
fn push_via(work: &mut Board, vi: usize, pusher: &Track, d: f64, st: &mut State) -> Result<(), String> {
    let v = work.vias[vi].clone();
    if st.fixed.contains(&v.uuid) || v.locked {
        let why = if v.locked { "locked " } else { "the route's own " };
        return Err(format!("blocked by {why}{}", ticad_drc::describe(work, ItemRef::Via(vi as u32))));
    }
    let (pa, pb) = pusher.endpoints();
    let (a, b, c) = (f(pa), f(pb), f(v.pos));
    // Closest point of the pusher's axis to the via.
    let ab = (b.0 - a.0, b.1 - a.1);
    let l2 = ab.0 * ab.0 + ab.1 * ab.1;
    let t = if l2 > 0.0 { (((c.0 - a.0) * ab.0 + (c.1 - a.1) * ab.1) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = (a.0 + t * ab.0, a.1 + t * ab.1);
    let mut n = (c.0 - q.0, c.1 - q.1);
    let len = (n.0 * n.0 + n.1 * n.1).sqrt();
    if len < 1.0 {
        // Dead centre: go sideways from the pusher's direction.
        let al = l2.sqrt();
        if al < 1.0 {
            return Err("the via sits exactly on the pushing via".into());
        }
        n = (-ab.1 / al, ab.0 / al);
    } else {
        n = (n.0 / len, n.1 / len);
    }
    let new_pos = pt((q.0 + n.0 * d, q.1 + n.1 * d));
    let delta = new_pos - v.pos;
    // Tracks of the via's net ending on it follow it.
    let stack = work.copper_stack();
    let span = ticad_geom::index::via_layers(&stack, &v);
    let mut moved: Vec<Track> = Vec::new();
    let mut gone: HashSet<String> = HashSet::new();
    for t in work.tracks.iter().filter(|t| t.net == v.net && span.contains(t.layer)) {
        let (ta, tb) = t.endpoints();
        let r = (v.size / 2) as f64;
        let (ma, mb) = (ta.dist(v.pos) <= r, tb.dist(v.pos) <= r);
        if !ma && !mb {
            continue;
        }
        if st.fixed.contains(&t.uuid) || t.uuid == st.seg_uuid || t.locked {
            return Err(format!("blocked by {}: a fixed track ends on the via that would have to move", ticad_drc::describe(work, ItemRef::Via(vi as u32))));
        }
        let TrackGeom::Segment { .. } = t.geom else {
            return Err("an arc ends on the via that would have to move".into());
        };
        let na = if ma { ta + delta } else { ta };
        let nb = if mb { tb + delta } else { tb };
        gone.insert(t.uuid.clone());
        if na != nb {
            moved.push(Track { geom: TrackGeom::Segment { a: na, b: nb }, uuid: new_uuid(), locked: false, ..t.clone() });
        }
    }
    for u in &gone {
        if st.original.contains(u) {
            st.removed.push(u.clone());
        }
    }
    work.tracks.retain(|t| !gone.contains(&t.uuid));
    for t in moved {
        *st.area = st.area.union(&ticad_model::geom::track_bbox(&t));
        st.movers.insert(t.uuid.clone());
        work.tracks.push(t);
    }
    if st.original_vias.contains(&v.uuid) {
        st.removed_vias.push(v.uuid.clone());
    }
    st.movers.remove(&v.uuid);
    let nv = Via { pos: new_pos, uuid: new_uuid(), locked: false, ..v };
    *st.area = st.area.union(&Rect::from_points(nv.pos, nv.pos).inflate(nv.size));
    st.movers.insert(nv.uuid.clone());
    let id = work.vias.iter_ids().nth(vi).expect("via index in range").0;
    work.vias.replace(id, nv);
    Ok(())
}

/// Why a line could not be reshaped.
enum Reshape {
    /// This end of the line lies inside the push hull.
    EndHeld(Point),
    Failed(String),
}

/// A chain of same-net, same-layer tracks between joints, in order.
struct Line {
    tracks: Vec<usize>,
    pts: Vec<Point>,
}

fn line_of(b: &Board, start: usize) -> Line {
    let t0 = &b.tracks[start];
    let (net, layer) = (t0.net, t0.layer);
    let mut at: HashMap<Point, Vec<usize>> = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if t.net == net && t.layer == layer && matches!(t.geom, TrackGeom::Segment { .. }) {
            let (a, e) = t.endpoints();
            at.entry(a).or_default().push(i);
            at.entry(e).or_default().push(i);
        }
    }
    // A joint stops the line: a pad or via of the net there, or not exactly two tracks.
    let joint = |p: Point| {
        at.get(&p).is_none_or(|v| v.len() != 2)
            || b.vias.iter().any(|v| v.net == net && v.pos.dist(p) <= (v.size / 2) as f64)
            || b.footprints.iter().flat_map(|f| f.pads.iter()).any(|pd| pd.net == net && pd.layers.contains(layer) && ticad_model::geom::pad_bbox(pd).contains(p))
    };
    let walk = |from: Point, via: usize| {
        let mut pts = vec![from];
        let mut ts = Vec::new();
        let (mut p, mut cur) = (from, via);
        loop {
            ts.push(cur);
            let (a, e) = b.tracks[cur].endpoints();
            let next = if a == p { e } else { a };
            pts.push(next);
            if joint(next) {
                break;
            }
            let Some(&n) = at.get(&next).and_then(|v| v.iter().find(|&&j| j != cur)) else { break };
            if ts.contains(&n) {
                break;
            }
            p = next;
            cur = n;
        }
        (pts, ts)
    };
    let (a, e) = t0.endpoints();
    // Walk from the start track out through `e`, and from `a` the other way.
    let (fwd_pts, fwd_ts) = walk(a, start);
    let mut pts = fwd_pts;
    let mut tracks = fwd_ts;
    if !joint(a) {
        if let Some(&prev) = at.get(&a).and_then(|v| v.iter().find(|&&j| j != start)) {
            let (back_pts, back_ts) = walk(a, prev);
            let mut bp: Vec<Point> = back_pts.into_iter().rev().collect();
            bp.pop(); // `a` is already the first point of the forward walk
            bp.extend(pts);
            pts = bp;
            let mut bt: Vec<usize> = back_ts.into_iter().rev().collect();
            bt.extend(tracks);
            tracks = bt;
        }
    }
    let _ = e;
    Line { tracks, pts }
}

type F = (f64, f64);

fn f(p: Point) -> F {
    (p.x as f64, p.y as f64)
}
fn pt(p: F) -> Point {
    Point::new(p.0.round() as i64, p.1.round() as i64)
}
fn cross(o: F, a: F, b: F) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Convex octagonal hull (counter-clockwise) around segment a-b at distance >= d.
fn hull(a: F, b: F, d: f64) -> Vec<F> {
    let t = d * (std::f64::consts::PI / 8.0).tan();
    let mut v = Vec::new();
    for c in [a, b] {
        for (dx, dy) in [(d, t), (t, d), (-t, d), (-d, t), (-d, -t), (-t, -d), (t, -d), (d, -t)] {
            v.push((c.0 + dx, c.1 + dy));
        }
    }
    v.sort_by(|p, q| p.partial_cmp(q).unwrap());
    v.dedup();
    let mut lower: Vec<F> = Vec::new();
    for &p in &v {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<F> = Vec::new();
    for &p in v.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn inside(h: &[F], p: F) -> bool {
    (0..h.len()).all(|i| cross(h[i], h[(i + 1) % h.len()], p) > 1e-6)
}

/// Intersection parameter (t along p0-p1, u along q0-q1) of two segments, if they cross.
fn seg_x(p0: F, p1: F, q0: F, q1: F) -> Option<(f64, f64)> {
    let r = (p1.0 - p0.0, p1.1 - p0.1);
    let s = (q1.0 - q0.0, q1.1 - q0.1);
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-9 {
        return None;
    }
    let qp = (q0.0 - p0.0, q0.1 - p0.1);
    let t = (qp.0 * s.1 - qp.1 * s.0) / den;
    let u = (qp.0 * r.1 - qp.1 * r.0) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

/// Reshape `line` around the hull of `pusher`. Returns the new polyline (same end points).
fn reshape(b: &Board, line: &Line, pusher: &Track, req: Nm) -> Result<Vec<Point>, Reshape> {
    let w = b.tracks[line.tracks[0]].width;
    let (pa, pb) = pusher.endpoints();
    // 20 um margin: hull corners are rounded to nm and near-collinear points are dropped.
    let d = req as f64 + (w as f64 + pusher.width as f64) / 2.0 + 20_000.0;
    let h = hull(f(pa), f(pb), d);
    let pts: Vec<F> = line.pts.iter().map(|&p| f(p)).collect();
    if inside(&h, pts[0]) {
        return Err(Reshape::EndHeld(line.pts[0]));
    }
    if inside(&h, *pts.last().unwrap()) {
        return Err(Reshape::EndHeld(*line.pts.last().unwrap()));
    }
    // Crossings of the polyline with the hull boundary, in polyline order: (seg index, t, hull edge, point).
    let mut xs: Vec<(usize, f64, usize, F)> = Vec::new();
    for i in 0..pts.len() - 1 {
        for e in 0..h.len() {
            if let Some((t, _)) = seg_x(pts[i], pts[i + 1], h[e], h[(e + 1) % h.len()]) {
                let p = (pts[i].0 + t * (pts[i + 1].0 - pts[i].0), pts[i].1 + t * (pts[i + 1].1 - pts[i].1));
                xs.push((i, t, e, p));
            }
        }
    }
    xs.sort_by(|a, c| (a.0, a.1).partial_cmp(&(c.0, c.1)).unwrap());
    if xs.len() < 2 {
        return Err(Reshape::Failed("could not find where the track meets the push hull".into()));
    }
    let (ein, eout) = (xs[0], *xs.last().unwrap());
    // Two ways round the hull from the entry edge to the exit edge.
    let n = h.len();
    let ccw: Vec<F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            e = (e + 1) % n;
            v.push(h[e]);
        }
        v.push(eout.3);
        v
    };
    let cw: Vec<F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            v.push(h[e]);
            e = (e + n - 1) % n;
        }
        v.push(eout.3);
        v
    };
    // Push to the side the line already lies on (relative to the pusher's axis); if the line
    // runs straight across the pusher, take the shorter way round.
    let removed: Vec<F> = pts[ein.0 + 1..=eout.0].to_vec();
    let side = |v: &[F]| {
        let m = v.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        let m = (m.0 / v.len() as f64, m.1 / v.len() as f64);
        cross(f(pa), f(pb), m)
    };
    let len = |v: &[F]| v.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f64>();
    let line_side = if removed.is_empty() { 0.0 } else { side(&removed) };
    // A path's side is judged by its hull corners (its first and last points lie on the line).
    let path_side = |v: &[F]| if v.len() > 2 { side(&v[1..v.len() - 1]) } else { side(v) };
    let around = if line_side.abs() > 1.0 && pa != pb {
        if path_side(&ccw).signum() == line_side.signum() { ccw } else { cw }
    } else if len(&ccw) <= len(&cw) {
        ccw
    } else {
        cw
    };
    let mut out: Vec<F> = pts[..=ein.0].to_vec();
    out.extend(around);
    out.extend_from_slice(&pts[eout.0 + 1..]);
    // Integer points, without repeats or collinear midpoints.
    let mut ip: Vec<Point> = Vec::new();
    for p in out {
        let q = pt(p);
        if ip.last() != Some(&q) {
            ip.push(q);
        }
    }
    let mut k = 1;
    while k + 1 < ip.len() {
        let (a, m, c) = (f(ip[k - 1]), f(ip[k]), f(ip[k + 1]));
        let l = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt().max(1.0);
        if (cross(a, m, c) / l).abs() < 5.0 {
            ip.remove(k);
        } else {
            k += 1;
        }
    }
    // Ends stay exactly where they were.
    *ip.first_mut().unwrap() = line.pts[0];
    *ip.last_mut().unwrap() = *line.pts.last().unwrap();
    Ok(ip)
}
