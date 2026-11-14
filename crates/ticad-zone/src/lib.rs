//! Native zone filler (Clipper2 polygon booleans, integer nanometres).
//!
//! Per zone and layer: outline ∩ board (inset by edge clearance) − knockouts (other-net
//! copper inflated by resolved clearance, holes, keepouts, higher-priority zones) − thermal
//! gaps + spokes, then island removal and min-width opening; results are fractured into
//! single outlines (KiCad's `filled_polygon` form).

use clipper2::{EndType, FillRule, JoinType, One, Path, Paths};
use rayon::prelude::*;
use ticad_rules::Subject;
use ticad_rules::Resolver;
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

type Pts = Paths<One>;

/// Arc/circle tessellation tolerance (nm), like KiCad's default max error (5 µm).
const MAX_ERR: f64 = 5_000.0;

fn path(pts: &[P]) -> Path<One> {
    pts.iter().map(|p| clipper2::Point::<One>::from((p.x, p.y))).collect()
}

fn paths(v: Vec<Path<One>>) -> Pts {
    Paths::new(v)
}

fn union_all(v: Pts) -> Pts {
    if v.len() == 0 {
        return v;
    }
    clipper2::union::<One>(v, Pts::new(vec![]), FillRule::NonZero).unwrap_or_else(|_| Pts::new(vec![]))
}

fn inflate_open(pts: &[P], r: f64) -> Pts {
    clipper2::inflate::<One>(paths(vec![path(pts)]), r, JoinType::Round, EndType::Round, 2.0)
}

fn inflate_poly(pts: &[P], r: f64) -> Pts {
    // Clipper grows positively-oriented rings and shrinks negative ones: normalise first.
    let n = pts.len();
    let a: f64 = (0..n).map(|i| pts[i].cross(pts[(i + 1) % n])).sum();
    let ring: Vec<P> = if a < 0.0 { pts.iter().rev().copied().collect() } else { pts.to_vec() };
    clipper2::inflate::<One>(paths(vec![path(&ring)]), r, JoinType::Round, EndType::Polygon, 2.0)
}

/// A primitive as a polygon set, inflated by `extra` nm.
fn prim_shape(p: &Prim, extra: f64) -> Pts {
    // Polygonised curves lie inside the true outline; push knockouts out by the chord error.
    let extra = if extra > 0.0 { extra + knock_margin() } else { extra };
    match p {
        Prim::Cap { a, b, r } => {
            let rr = r + extra;
            if rr <= 0.0 {
                return Pts::new(vec![]);
            }
            if a == b {
                // Circle polygon (Clipper's round end on a 1-point path is unreliable).
                let n = circle_segments(rr);
                let pts: Vec<P> = (0..n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        P::new(a.x + rr * t.cos(), a.y + rr * t.sin())
                    })
                    .collect();
                return paths(vec![path(&pts)]);
            }
            inflate_open(&[*a, *b], rr)
        }
        Prim::Poly { pts } => {
            if extra > 0.0 {
                inflate_poly(pts, extra)
            } else {
                paths(vec![path(pts)])
            }
        }
        Prim::Arc { w, .. } => {
            let a = p.arc_c().unwrap();
            let n = ((a.sweep.abs() / (2.0 * (1.0 - MAX_ERR / a.r.max(MAX_ERR * 2.0)).acos())).ceil() as usize).clamp(2, 720);
            let pts: Vec<P> = (0..=n).map(|i| a.point(i as f64 / n as f64)).collect();
            inflate_open(&pts, w + extra)
        }
    }
}

/// Outward margin on knockouts (KiCad: polygonisation error is placed outside clearances).
fn knock_margin() -> f64 {
    std::env::var("TICAD_KNOCK_MARGIN").ok().and_then(|v| v.parse().ok()).unwrap_or(MAX_ERR)
}

fn circle_segments(r: f64) -> usize {
    if r <= MAX_ERR {
        return 8;
    }
    ((std::f64::consts::TAU / (2.0 * (1.0 - MAX_ERR / r).acos())).ceil() as usize).clamp(8, 360)
}

fn area(p: &Path<One>) -> f64 {
    let v: Vec<(f64, f64)> = p.iter().map(|q| (q.x(), q.y())).collect();
    let n = v.len();
    (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<f64>() / 2.0
}

fn to_pts(p: &Path<One>) -> Vec<P> {
    p.iter().map(|q| P::new(q.x(), q.y())).collect()
}

/// Board outline polygon(s) from Edge.Cuts.
fn board_region(b: &Board) -> Option<Pts> {
    let outline = ticad_route_outline(b)?;
    Some(paths(vec![path(&outline)]))
}

// The outline chainer lives in ticad-route; duplicate its small logic here to avoid a dependency
// cycle (route depends on core, not on zone).
fn ticad_route_outline(b: &Board) -> Option<Vec<P>> {
    let edges = ticad_drc::edge_prims(b);
    let mut segs: Vec<(P, P)> = Vec::new();
    for e in &edges {
        match e {
            Prim::Cap { a, b, .. } => segs.push((*a, *b)),
            Prim::Arc { .. } => {
                let c = e.arc_c().unwrap();
                let n = ((c.sweep.abs() * c.r / 100_000.0).ceil() as usize).clamp(2, 256);
                for i in 0..n {
                    segs.push((c.point(i as f64 / n as f64), c.point((i + 1) as f64 / n as f64)));
                }
            }
            _ => {}
        }
    }
    if segs.len() < 3 {
        return None;
    }
    let close = |p: P, q: P| (p.x - q.x).abs() < 10_000.0 && (p.y - q.y).abs() < 10_000.0;
    let mut best: Option<Vec<P>> = None;
    for start in 0..segs.len().min(64) {
        let mut used = vec![false; segs.len()];
        let mut pts = vec![segs[start].0, segs[start].1];
        used[start] = true;
        let ok = loop {
            let last = *pts.last().unwrap();
            if close(last, pts[0]) && pts.len() > 3 {
                pts.pop();
                break true;
            }
            let Some((i, rev)) = segs.iter().enumerate().find_map(|(i, s)| {
                if used[i] {
                    None
                } else if close(s.0, last) {
                    Some((i, false))
                } else if close(s.1, last) {
                    Some((i, true))
                } else {
                    None
                }
            }) else {
                break false;
            };
            used[i] = true;
            pts.push(if rev { segs[i].0 } else { segs[i].1 });
        };
        if ok {
            let a = |v: &Vec<P>| {
                let n = v.len();
                (0..n).map(|i| v[i].cross(v[(i + 1) % n])).sum::<f64>().abs()
            };
            if best.as_ref().is_none_or(|bp| a(bp) < a(&pts)) {
                best = Some(pts);
            }
        }
    }
    best
}

#[derive(Debug, Clone, Default)]
pub struct FillStats {
    pub zones: usize,
    pub polygons: usize,
}

fn effective_connection(z: &Zone, p: &Pad) -> ZoneConnection {
    let c = p.zone_connect.unwrap_or(z.pad_connection);
    match c {
        ZoneConnection::ThtThermal => {
            if p.kind == PadKind::ThruHole {
                ZoneConnection::Thermal
            } else {
                ZoneConnection::Full
            }
        }
        c => c,
    }
}

/// Fill every (non-keepout) zone of the board; returns new fills per zone index.
pub fn fill_all(b: &Board) -> (Vec<Vec<(LayerId, Vec<Point>)>>, FillStats) {
    let idx = CopperIndex::build(&strip_fills(b));
    let res = Resolver::new(b);
    let board = board_region(b);
    let edge_clear = b.rules.min_copper_edge_clearance as f64;
    let board_inset = board.as_ref().map(|r| clipper2::inflate::<One>(r.clone(), -edge_clear, JoinType::Round, EndType::Polygon, 2.0));
    // Higher priority first; other-net zones of higher priority are knocked out.
    let mut order: Vec<usize> = (0..b.zones.len()).filter(|&i| b.zones[i].keepout.is_none()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(b.zones[i].priority));
    let mut out: Vec<Vec<(LayerId, Vec<Point>)>> = vec![Vec::new(); b.zones.len()];
    let mut stats = FillStats::default();
    // Zones are filled priority level by priority level; within a level, in parallel.
    let mut done: Vec<(usize, LayerId, Pts)> = Vec::new();
    let mut k = 0;
    while k < order.len() {
        let pri = b.zones[order[k]].priority;
        let level: Vec<usize> = order[k..].iter().copied().take_while(|&i| b.zones[i].priority == pri).collect();
        k += level.len();
        let results: Vec<(usize, LayerId, Pts)> = level
            .par_iter()
            .flat_map_iter(|&zi| {
                let z = &b.zones[zi];
                let layers: Vec<LayerId> = z.layers.copper().iter().collect();
                let done = &done;
                let board_inset = &board_inset;
                let idx = &idx;
                let res = &res;
                layers.into_iter().map(move |l| (zi, l, fill_zone_layer(b, idx, res, zi, l, board_inset.as_ref(), done)))
            })
            .collect();
        done.extend(results);
    }
    for (zi, l, polys) in done {
        stats.zones += 1;
        for outline in fracture(&polys) {
            stats.polygons += 1;
            out[zi].push((l, outline.into_iter().map(|p| Point::new(p.x.round() as i64, p.y.round() as i64)).collect()));
        }
    }
    (out, stats)
}

/// The board without zone fills (fills must not knock out themselves).
fn strip_fills(b: &Board) -> Board {
    let mut c = b.clone();
    for z in &mut c.zones {
        z.fills.clear();
    }
    c
}

fn zone_subject(zi: usize, z: &Zone) -> Subject<'static> {
    Subject { item: ItemRef::ZoneFill { zone: zi as u32, fill: 0 }, net: z.net, prims: &[] }
}

fn fill_zone_layer(b: &Board, idx: &CopperIndex, res: &Resolver, zi: usize, l: LayerId, board: Option<&Pts>, done: &[(usize, LayerId, Pts)]) -> Pts {
    let z = &b.zones[zi];
    if z.outline.is_empty() {
        return Pts::new(vec![]);
    }
    let rings: Vec<Path<One>> = z.outline.iter().map(|r| path(&smooth(&r.iter().map(|p| P::from(*p)).collect::<Vec<_>>(), z.smoothing.as_ref()))).collect();
    let mut region = clipper2::union::<One>(paths(rings), Pts::new(vec![]), FillRule::EvenOdd)
        .unwrap_or_else(|_| Pts::new(vec![]));
    if let Some(bd) = board {
        region = clipper2::intersect::<One>(region, bd.clone(), FillRule::NonZero).unwrap_or(region_empty());
    }
    let mut zb = Rect::EMPTY;
    for r in &z.outline {
        for p in r {
            zb.add_point(*p);
        }
    }
    let max_clear = res.max_clearance(b).max(5_000_000);
    let mut knock: Vec<Path<One>> = Vec::new();
    // Thermal-gap rings: removed from the fill but *not* from the spokes that cross them.
    let mut gaps: Vec<Path<One>> = Vec::new();
    let mut spokes: Vec<Path<One>> = Vec::new();
    let zs = zone_subject(zi, z);
    for j in idx.query_items(l, &zb.inflate(max_clear)) {
        let it = &idx.items[j as usize];
        if it.fill.is_some() {
            continue;
        }
        let same = !z.net.is_none() && (it.net == z.net || it.has_net(z.net));
        let them = Subject { item: it.item, net: it.net, prims: &it.prims };
        if it.hole_only {
            let hc = res.hole_clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
            for p in &it.prims {
                knock.extend(prim_shape(p, hc).into_iter());
            }
            continue;
        }
        if same {
            if let ItemRef::Pad { fp, pad } = it.item {
                let p = &b.footprints[fp as usize].pads[pad as usize];
                match effective_connection(z, p) {
                    ZoneConnection::Full => {}
                    ZoneConnection::None => {
                        let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
                        for pr in &it.prims {
                            knock.extend(prim_shape(pr, c).into_iter());
                        }
                    }
                    _ => {
                        let gap = p.thermal_gap.unwrap_or(z.thermal_gap) as f64;
                        let spoke_w = p.thermal_bridge_width.unwrap_or(z.thermal_bridge_width).max(z.min_thickness) as f64;
                        for pr in &it.prims {
                            gaps.extend(prim_shape(pr, gap).into_iter());
                        }
                        let ang = p.thermal_bridge_angle.unwrap_or(if matches!(p.shape, PadShape::Circle) { 45.0 } else { 90.0 });
                        let reach = (p.size.0.max(p.size.1) as f64) / 2.0 + gap + z.min_thickness as f64 * 2.0;
                        for k in 0..4 {
                            let a = (p.angle + ang + 90.0 * k as f64).to_radians();
                            let (dx, dy) = (a.cos(), -a.sin());
                            let c = P::from(p.pos);
                            let e = P::new(c.x + dx * reach, c.y + dy * reach);
                            spokes.extend(clipper2::inflate::<One>(paths(vec![path(&[c, e])]), spoke_w / 2.0, JoinType::Square, EndType::Butt, 2.0).into_iter());
                        }
                    }
                }
            }
            continue;
        }
        let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
        // KiCad knocks text out of zones as its bounding box (+ clearance), not glyph by glyph.
        let text_box = match it.item {
            ItemRef::Graphic(gi) => text_bbox(&b.graphics[gi as usize]),
            ItemRef::FpGraphic { fp, idx } => text_bbox(&b.footprints[fp as usize].graphics[idx as usize]),
            _ => None,
        };
        if let Some(bx) = text_box {
            knock.extend(inflate_poly(&bx, c + knock_margin()).into_iter());
            continue;
        }
        for pr in &it.prims {
            knock.extend(prim_shape(pr, c).into_iter());
        }
    }
    // NPTH holes: hole clearance.
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if p.kind != PadKind::NpThruHole {
                continue;
            }
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                if !zb.inflate(max_clear).contains(c) {
                    continue;
                }
                // Pad (or footprint) local clearance wins; otherwise the hole clearance.
                let me = Subject { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, net: p.net, prims: &[] };
                let r = d.size.0.min(d.size.1) as f64 / 2.0 + p.clearance.unwrap_or_else(|| res.hole_clearance(b, zs, me, Some(l))) as f64;
                knock.extend(prim_shape(&Prim::Cap { a: P::from(c), b: P::from(c), r: 0.0 }, r).into_iter());
            }
        }
    }
    // Keepouts that forbid copper pours on this layer.
    for kz in &b.zones {
        if let Some(k) = &kz.keepout {
            if k.copperpour && kz.layers.contains(l) {
                for r in &kz.outline {
                    knock.push(path(&r.iter().map(|p| P::from(*p)).collect::<Vec<_>>()));
                }
            }
        }
    }
    // Already-filled higher-priority zones of other nets on this layer.
    for (oz, ol, polys) in done {
        let o = &b.zones[*oz];
        if *ol == l && o.net != z.net {
            // The clearance the rules require between the two zones (netclasses, custom rules,
            // board minimum), not just their local clearances.
            // +1 um: the inflated polygon's arcs are approximated inside the true curve.
            let c = res.clearance(b, zs, zone_subject(*oz, o), Some(l)).max(z.clearance).max(o.clearance) as f64 + 1_000.0;
            knock.extend(clipper2::inflate::<One>(polys.clone(), c, JoinType::Round, EndType::Polygon, 2.0).into_iter());
        }
    }
    let knock = union_all(paths(knock));
    let all = union_all(paths(knock.iter().cloned().chain(gaps).collect()));
    let mut fill = clipper2::difference::<One>(region.clone(), all, FillRule::NonZero).unwrap_or(region_empty());
    // Min width: opening (deflate, then inflate) removes necks thinner than min_thickness.
    let half = z.min_thickness as f64 / 2.0;
    if half > 0.0 {
        let d = clipper2::inflate::<One>(fill, -half, JoinType::Round, EndType::Polygon, 2.0);
        fill = clipper2::inflate::<One>(d, half, JoinType::Round, EndType::Polygon, 2.0);
    }
    // Thermal spokes, clipped to the zone region.
    if !spokes.is_empty() {
        // Spokes stay inside the zone and out of every knockout (other nets, holes, keepouts).
        let s = clipper2::intersect::<One>(union_all(paths(spokes)), region, FillRule::NonZero).unwrap_or(region_empty());
        let s = clipper2::difference::<One>(s, knock, FillRule::NonZero).unwrap_or(region_empty());
        fill = clipper2::union::<One>(fill, s, FillRule::NonZero).unwrap_or(region_empty());
    }
    if z.island_removal != 1 {
        fill = remove_islands(b, idx, z, l, fill);
    }
    fill
}

fn text_bbox(g: &Graphic) -> Option<Vec<P>> {
    if let GraphicGeom::Text { at, text, size, thickness, angle, mirror, justify, .. } = &g.geom {
        let (_, bx) = ticad_model::text::stroke(*at, text, *size, *thickness, *angle, *mirror, justify);
        return Some(bx.iter().map(|p| P::from(*p)).collect());
    }
    None
}

/// KiCad zone corner smoothing (ZONE::GetSmoothedPoly): chamfer or fillet every corner.
fn smooth(pts: &[P], s: Option<&(String, Nm)>) -> Vec<P> {
    let Some((kind, r)) = s else { return pts.to_vec() };
    let r = *r as f64;
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (a, b) = (prev.sub(cur), next.sub(cur));
        let (la, lb) = (a.len(), b.len());
        if la == 0.0 || lb == 0.0 {
            out.push(cur);
            continue;
        }
        let (ua, ub) = (a.mul(1.0 / la), b.mul(1.0 / lb));
        if kind == "chamfer" {
            let d = r.min(la / 2.0).min(lb / 2.0);
            out.push(cur.add(ua.mul(d)));
            out.push(cur.add(ub.mul(d)));
            continue;
        }
        // Fillet: arc tangent to both edges.
        let cos = ua.dot(ub).clamp(-1.0, 1.0);
        let half = cos.acos() / 2.0;
        if half <= 1e-6 || (std::f64::consts::FRAC_PI_2 - half).abs() < 1e-9 && false {
            out.push(cur);
            continue;
        }
        let t = (r / half.tan()).min(la / 2.0).min(lb / 2.0);
        let rr = t * half.tan();
        let bis = ua.add(ub);
        let bl = bis.len();
        if bl == 0.0 {
            out.push(cur);
            continue;
        }
        let c = cur.add(bis.mul(1.0 / bl).mul(rr / half.sin()));
        let (p0, p1) = (cur.add(ua.mul(t)), cur.add(ub.mul(t)));
        let (a0, mut a1) = ((p0.y - c.y).atan2(p0.x - c.x), (p1.y - c.y).atan2(p1.x - c.x));
        let mut sweep = a1 - a0;
        while sweep > std::f64::consts::PI {
            sweep -= std::f64::consts::TAU;
        }
        while sweep < -std::f64::consts::PI {
            sweep += std::f64::consts::TAU;
        }
        a1 = a0 + sweep;
        let k = circle_segments(rr).max(8) * (sweep.abs() / std::f64::consts::TAU) as usize + 2;
        for j in 0..=k {
            let ang = a0 + (a1 - a0) * j as f64 / k as f64;
            out.push(P::new(c.x + rr * ang.cos(), c.y + rr * ang.sin()));
        }
    }
    out
}

fn region_empty() -> Pts {
    Pts::new(vec![])
}

/// Group outer rings with their holes (Clipper: outers positive area, holes negative).
fn group(polys: &Pts) -> Vec<(Path<One>, Vec<Path<One>>)> {
    let mut outers: Vec<(Path<One>, Vec<Path<One>>)> = Vec::new();
    let mut holes: Vec<Path<One>> = Vec::new();
    for p in polys.iter() {
        if area(p) >= 0.0 {
            outers.push((p.clone(), Vec::new()));
        } else {
            holes.push(p.clone());
        }
    }
    for h in holes {
        let probe = to_pts(&h)[0];
        // Smallest outer containing the hole.
        let mut best: Option<(usize, f64)> = None;
        for (i, (o, _)) in outers.iter().enumerate() {
            if ticad_geom::prim::pt_in_poly(probe, &to_pts(o)) {
                let a = area(o).abs();
                if best.is_none_or(|b| a < b.1) {
                    best = Some((i, a));
                }
            }
        }
        if let Some((i, _)) = best {
            outers[i].1.push(h);
        }
    }
    outers
}

fn remove_islands(b: &Board, idx: &CopperIndex, z: &Zone, l: LayerId, fill: Pts) -> Pts {
    if z.net.is_none() {
        return fill;
    }
    let mut keep: Vec<Path<One>> = Vec::new();
    for (outer, holes) in group(&fill) {
        let op = to_pts(&outer);
        let mut ob = Rect::EMPTY;
        for p in &op {
            ob.add_point(Point::new(p.x as i64, p.y as i64));
        }
        let connected = idx.query_items(l, &ob).into_iter().any(|j| {
            let it = &idx.items[j as usize];
            if it.fill.is_some() || it.hole_only || !(it.net == z.net || it.has_net(z.net)) {
                return false;
            }
            it.prims.iter().any(|pr| {
                let a = pr.anchor();
                ticad_geom::prim::pt_in_poly(a, &op) && !holes.iter().any(|h| ticad_geom::prim::pt_in_poly(a, &to_pts(h)))
                    || ticad_geom::prim::gap(pr, &Prim::Poly { pts: op.clone() }) <= 0.0
            })
        });
        let big = z.island_removal == 2 && area(&outer).abs() / 1e12 >= z.min_island_area;
        if connected || big {
            keep.push(outer);
            keep.extend(holes);
        }
    }
    let _ = b;
    paths(keep)
}

/// Bridge each outline's holes into it (zero-width cuts), KiCad's "fractured" form.
pub fn fracture(polys: &Pts) -> Vec<Vec<P>> {
    let mut out = Vec::new();
    for (outer, holes) in group(polys) {
        let mut ring = to_pts(&outer);
        let mut hs: Vec<Vec<P>> = holes.iter().map(to_pts).collect();
        // Leftmost holes first so bridges never cross later holes.
        hs.sort_by(|a, b| {
            let ma = a.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let mb = b.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            ma.total_cmp(&mb)
        });
        for h in hs {
            let (hi, hp) = h.iter().copied().enumerate().min_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap();
            // Nearest ring edge hit by a ray going left from hp.
            let mut best: Option<(usize, f64)> = None;
            let n = ring.len();
            for i in 0..n {
                let (a, c) = (ring[i], ring[(i + 1) % n]);
                if (a.y > hp.y) == (c.y > hp.y) {
                    continue;
                }
                let x = a.x + (hp.y - a.y) * (c.x - a.x) / (c.y - a.y);
                if x <= hp.x && best.is_none_or(|b| x > b.1) {
                    best = Some((i, x));
                }
            }
            let Some((ei, x)) = best else { continue };
            let bridge = P::new(x, hp.y);
            let mut new = Vec::with_capacity(ring.len() + h.len() + 3);
            new.extend_from_slice(&ring[..=ei]);
            new.push(bridge);
            for k in 0..=h.len() {
                new.push(h[(hi + k) % h.len()]);
            }
            new.push(bridge);
            new.extend_from_slice(&ring[ei + 1..]);
            ring = new;
        }
        if ring.len() >= 3 {
            out.push(ring);
        }
    }
    out
}
