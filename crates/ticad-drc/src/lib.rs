//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], board-edge clearance
//! [copper_edge_clearance], track width [track_width], via diameter [via_diameter],
//! annular ring [annular_width], minimum hole [drill_out_of_range], hole-to-hole
//! [hole_to_hole], unconnected [unconnected_items].

use rayon::prelude::*;
use ticad_geom::prim::{seg_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

/// KiCad's DRC epsilon (ADVANCED_CFG m_DRCEpsilon = 0.5 µm): violations must exceed this.
pub const DRC_EPSILON: f64 = 500.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub kind: &'static str,
    pub items: Vec<ItemRef>,
    pub pos: Point,
    pub layer: Option<LayerId>,
    /// Required value (nm), if applicable.
    pub required: Option<Nm>,
    /// Actual value (nm), if applicable.
    pub actual: Option<Nm>,
}

#[derive(Default, Clone, Debug)]
pub struct DrcOptions {
    pub skip_unconnected: bool,
    /// Restrict copper checks to items intersecting this region.
    pub region: Option<Rect>,
}

/// Effective clearance of one item: local override else netclass.
pub fn item_clearance(b: &Board, it: ItemRef, net: NetId) -> Nm {
    let local = match it {
        ItemRef::Pad { fp, pad } => b.footprints[fp as usize].pads[pad as usize].clearance,
        ItemRef::ZoneFill { zone, .. } => {
            let z = &b.zones[zone as usize];
            (z.clearance > 0).then_some(z.clearance)
        }
        _ => None,
    };
    local.unwrap_or_else(|| b.net_clearance(net)).max(b.rules.min_clearance)
}

/// Required clearance between two items.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    item_clearance(b, a, an).max(item_clearance(b, c, cn))
}

fn anchor(prims: &[Prim]) -> Point {
    match prims.first() {
        Some(Prim::Cap { a, b, .. }) => Point::new(((a.x + b.x) / 2.0) as i64, ((a.y + b.y) / 2.0) as i64),
        Some(Prim::Poly { pts }) => Point::new(pts[0].x as i64, pts[0].y as i64),
        None => Point::ZERO,
    }
}

pub fn run(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let mut out = copper_clearance(b, idx, opt);
    out.extend(edge_clearance(b, idx, opt));
    out.extend(sizes(b));
    out.extend(hole_to_hole(b));
    if !opt.skip_unconnected {
        for e in ticad_conn::compute(b, idx).ratsnest {
            out.push(Violation {
                kind: "unconnected_items",
                items: vec![e.a_item, e.b_item],
                pos: e.a,
                layer: None,
                required: None,
                actual: Some(e.length as Nm),
            });
        }
    }
    out
}

pub fn copper_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let max_clear = b
        .rules
        .netclasses
        .iter()
        .map(|c| c.clearance)
        .chain([b.rules.clearance])
        .chain(b.zones.iter().map(|z| z.clearance))
        .chain(b.footprints.iter().flat_map(|f| f.pads.iter().filter_map(|p| p.clearance)))
        .max()
        .unwrap_or(0);
    (0..idx.items.len() as u32)
        .into_par_iter()
        .flat_map_iter(|i| {
            let it = &idx.items[i as usize];
            let mut v = Vec::new();
            if opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
                return v.into_iter();
            }
            let mut cand = Vec::new();
            for l in it.layers.iter() {
                cand.clear();
                idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
                cand.sort_unstable();
                cand.dedup_by_key(|e| e.0);
                for &(j, _) in &cand {
                    if j <= i {
                        continue;
                    }
                    let jt = &idx.items[j as usize];
                    if jt.net == it.net && !it.net.is_none() {
                        continue;
                    }
                    // Items of the same footprint without nets (e.g. NPTH-less mechanical pads) are skipped.
                    if it.net.is_none() && jt.net.is_none() {
                        if let (ItemRef::Pad { fp: f1, .. }, ItemRef::Pad { fp: f2, .. }) = (it.item, jt.item) {
                            if f1 == f2 {
                                continue;
                            }
                        }
                    }
                    let req = pair_clearance(b, it.item, it.net, jt.item, jt.net);
                    if !it.bbox.inflate(req).intersects(&jt.bbox) {
                        continue;
                    }
                    let g = idx.gap_items(i, j, l, req as f64);
                    if g < req as f64 - DRC_EPSILON {
                        let short = g <= 0.0 && !it.net.is_none() && !jt.net.is_none();
                        v.push(Violation {
                            kind: if short { "shorting_items" } else { "clearance" },
                            items: vec![it.item, jt.item],
                            pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                            layer: Some(l),
                            required: Some(req),
                            actual: Some(g.max(0.0) as Nm),
                        });
                    }
                }
            }
            v.into_iter()
        })
        .collect()
}

/// Edge.Cuts segments approximated as capsules of zero radius.
pub fn edge_prims(b: &Board) -> Vec<Prim> {
    let mut v = Vec::new();
    let mut add = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        v.extend(ticad_geom::index::graphic_prims(&g).into_iter().filter(|p| matches!(p, Prim::Cap { .. })));
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        add(g);
    }
    for f in &b.footprints {
        for g in f.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
            add(g);
        }
    }
    v
}

pub fn edge_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    let edges = edge_prims(b);
    let req = b.rules.min_copper_edge_clearance;
    if edges.is_empty() || req <= 0 {
        return Vec::new();
    }
    let ebox: Vec<Rect> = edges.iter().map(|e| e.bbox()).collect();
    idx.items
        .par_iter()
        .filter(|it| it.fill.is_none() && opt.region.is_none_or(|r| r.intersects(&it.bbox)))
        .filter_map(|it| {
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(req).intersects(&it.bbox) {
                    continue;
                }
                for p in &it.prims {
                    best = best.min(ticad_geom::gap(p, e));
                }
            }
            (best < req as f64 - DRC_EPSILON).then(|| Violation {
                kind: "copper_edge_clearance",
                items: vec![it.item],
                pos: anchor(&it.prims),
                layer: it.layers.iter().next(),
                required: Some(req),
                actual: Some(best.max(0.0) as Nm),
            })
        })
        .collect()
}

pub fn sizes(b: &Board) -> Vec<Violation> {
    let r = &b.rules;
    let mut v = Vec::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if t.width < r.min_track_width {
            let (a, _) = t.endpoints();
            v.push(Violation { kind: "track_width", items: vec![ItemRef::Track(i as u32)], pos: a, layer: Some(t.layer), required: Some(r.min_track_width), actual: Some(t.width) });
        }
    }
    for (i, via) in b.vias.iter().enumerate() {
        let it = vec![ItemRef::Via(i as u32)];
        if via.size < r.min_via_diameter {
            v.push(Violation { kind: "via_diameter", items: it.clone(), pos: via.pos, layer: None, required: Some(r.min_via_diameter), actual: Some(via.size) });
        }
        let ring = (via.size - via.drill) / 2;
        if ring < r.min_annular_ring {
            v.push(Violation { kind: "annular_width", items: it.clone(), pos: via.pos, layer: None, required: Some(r.min_annular_ring), actual: Some(ring) });
        }
        if via.drill < r.min_through_hole {
            v.push(Violation { kind: "drill_out_of_range", items: it, pos: via.pos, layer: None, required: Some(r.min_through_hole), actual: Some(via.drill) });
        }
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if let Some(d) = &p.drill {
                let m = d.size.0.min(d.size.1);
                if m > 0 && m < r.min_through_hole {
                    v.push(Violation {
                        kind: "drill_out_of_range",
                        items: vec![ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                        pos: p.pos,
                        layer: None,
                        required: Some(r.min_through_hole),
                        actual: Some(m),
                    });
                }
            }
        }
    }
    v
}

/// Holes as capsules (centreline + radius).
pub fn holes(b: &Board) -> Vec<(ItemRef, P, P, f64)> {
    let mut h = Vec::new();
    for (i, v) in b.vias.iter().enumerate() {
        h.push((ItemRef::Via(i as u32), P::from(v.pos), P::from(v.pos), v.drill as f64 / 2.0));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, hh) = d.size;
                let half = Point::new((w - w.min(hh)) / 2, (hh - hh.min(w)) / 2).rotated(p.angle);
                h.push((ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, P::from(c - half), P::from(c + half), w.min(hh) as f64 / 2.0));
            }
        }
    }
    h
}

pub fn hole_to_hole(b: &Board) -> Vec<Violation> {
    let req = b.rules.min_hole_to_hole as f64;
    if req <= 0.0 {
        return Vec::new();
    }
    let mut hs = holes(b);
    hs.sort_by(|x, y| x.1.x.total_cmp(&y.1.x));
    let maxr = hs.iter().map(|h| h.3 + (h.2.sub(h.1)).len()).fold(0.0, f64::max);
    let mut v = Vec::new();
    for i in 0..hs.len() {
        for j in i + 1..hs.len() {
            if hs[j].1.x - hs[i].1.x > 2.0 * maxr + req {
                break;
            }
            let d = seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) - hs[i].3 - hs[j].3;
            // Co-located identical holes are a different check (holes_co_located); skip them.
            if d < req - DRC_EPSILON && seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) > 1.0 {
                v.push(Violation {
                    kind: "hole_to_hole",
                    items: vec![hs[i].0, hs[j].0],
                    pos: Point::new(hs[i].1.x as i64, hs[i].1.y as i64),
                    layer: None,
                    required: Some(req as Nm),
                    actual: Some(d.max(0.0) as Nm),
                });
            }
        }
    }
    v
}

/// Human-readable description of an item for reports and tool results.
pub fn describe(b: &Board, it: ItemRef) -> String {
    match it {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            let (a, e) = t.endpoints();
            format!("track [{}] {} {}->{} w{}", b.net_name(t.net), t.layer, a, e, fmt_mm(t.width))
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            format!("via [{}] at {} d{}", b.net_name(v.net), v.pos, fmt_mm(v.size))
        }
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            let p = &f.pads[pad as usize];
            format!("pad {}.{} [{}] at {}", f.reference, p.number, b.net_name(p.net), p.pos)
        }
        ItemRef::ZoneFill { zone, .. } => {
            let z = &b.zones[zone as usize];
            format!("zone [{}] {}", b.net_name(z.net), z.name)
        }
        ItemRef::Graphic(i) => format!("copper graphic #{i} on {}", b.graphics[i as usize].layer),
        ItemRef::FpGraphic { fp, idx } => format!("copper graphic of {} #{idx}", b.footprints[fp as usize].reference),
    }
}
