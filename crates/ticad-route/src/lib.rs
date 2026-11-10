//! Route mode: an interactive, rule-checked pen.
//!
//! A model proposes one segment (or via) at a time; each proposal is accepted or rejected
//! against the board's clearance rules. Rejections carry the blocking item, required vs actual
//! clearance and the furthest legal point along the attempted segment, so the caller can
//! correct in one step.

pub mod auto;
pub mod shove;
pub mod finish;

use ticad_core::{new_uuid, Op};
use ticad_geom::prim::{gap, pt_in_poly, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

#[derive(Clone, Debug)]
pub struct RouteOptions {
    /// Treat zone fills of other nets as obstacles (KiCad's router ignores them; they refill).
    pub zones_are_obstacles: bool,
    pub check_edges: bool,
}

impl Default for RouteOptions {
    fn default() -> Self {
        RouteOptions { zones_are_obstacles: false, check_edges: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Blocker {
    pub item: Option<ItemRef>,
    pub what: String,
    pub required: Nm,
    pub actual: Nm,
    pub at: Point,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Accepted {
        head: Point,
        /// Same-net pad reached at the head, if any ("U3.7").
        reached_pad: Option<String>,
    },
    Rejected {
        blocker: Blocker,
        /// Furthest legal point along the attempted segment (== head if none).
        furthest: Point,
    },
}

#[derive(Clone, Debug)]
pub struct Route {
    pub net: NetId,
    pub layer: LayerId,
    pub width: Nm,
    pub via_size: Nm,
    pub via_drill: Nm,
    pub head: Point,
    pub start: Point,
    pub start_pad: Option<String>,
    /// Pending items (not yet committed).
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    /// Undo stack of pending steps: true = via, false = track.
    steps: Vec<(bool, Point, LayerId)>,
    pub opts: RouteOptions,
    edges: Vec<Prim>,
    outline: Option<Vec<P>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RouteError(pub String);
impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RouteError {}

/// Where to start a route.
pub enum Start<'a> {
    Pad(&'a str),
    Point { at: Point, layer: LayerId, net: Option<&'a str> },
}

impl Route {
    pub fn begin(b: &Board, idx: &CopperIndex, start: Start, layer: Option<LayerId>, width: Option<Nm>) -> Result<Route, RouteError> {
        let (pos, net, mut lyr, pad) = match start {
            Start::Pad(spec) => {
                let (fi, pi) = b.find_pad(spec).ok_or_else(|| RouteError(format!("no pad '{spec}' (use REF.NUMBER, e.g. U3.7)")))?;
                let p = &b.footprints[fi].pads[pi];
                let cu = p.layers.copper();
                let l = match layer {
                    Some(l) if cu.contains(l) => l,
                    Some(l) => return Err(RouteError(format!("pad {spec} is not on {l} (on {})", cu.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")))),
                    None => cu.iter().next().ok_or_else(|| RouteError(format!("pad {spec} has no copper")))?,
                };
                (p.pos, p.net, l, Some(spec.to_owned()))
            }
            Start::Point { at, layer: l, net } => {
                let net = match net {
                    Some(n) => b.net(n).ok_or_else(|| RouteError(format!("no net '{n}'")))?,
                    None => {
                        // Inherit the net of copper under the point.
                        let pp = P::from(at);
                        let probe = Prim::Cap { a: pp, b: pp, r: 1.0 };
                        let mut found = NetId::NONE;
                        for j in idx.query_items(l, &Rect::from_points(at, at).inflate(10)) {
                            let it = &idx.items[j as usize];
                            if it.fill.is_none() && !it.net.is_none() && idx.gap_prims_item(std::slice::from_ref(&probe), l, j, 10.0) <= 0.0 {
                                found = it.net;
                                break;
                            }
                        }
                        if found.is_none() {
                            return Err(RouteError(format!("no copper with a net at {at} on {l}; pass a net")));
                        }
                        found
                    }
                };
                (at, net, l, None)
            }
        };
        if let Some(l) = layer {
            lyr = l;
        }
        if !b.copper_layers().contains(lyr) {
            return Err(RouteError(format!("{lyr} is not a copper layer of this board")));
        }
        let nc = b.netclass_for(net);
        let r = &b.rules;
        // Netclass defaults, raised to the board minimums so new copper is legal by default.
        let width = match width {
            Some(w) if w < r.min_track_width => {
                return Err(RouteError(format!("width {} is below the board minimum track width {}", fmt_mm(w), fmt_mm(r.min_track_width))))
            }
            Some(w) => w,
            None => b.net_track_width(net).max(r.min_track_width),
        };
        let via_drill = nc.map_or(r.via_drill, |c| c.via_drill).max(r.min_through_hole);
        let via_size = nc.map_or(r.via_size, |c| c.via_diameter).max(r.min_via_diameter).max(via_drill + 2 * r.min_annular_ring);
        Ok(Route {
            net,
            layer: lyr,
            width,
            via_size,
            via_drill,
            head: pos,
            start: pos,
            start_pad: pad,
            tracks: Vec::new(),
            vias: Vec::new(),
            steps: Vec::new(),
            opts: RouteOptions::default(),
            edges: ticad_drc::edge_prims(b),
            outline: board_outline(b),
        })
    }

    fn clearance_for(&self, b: &Board, res: &ticad_drc::Resolver, prim: &Prim, other: &ticad_geom::CopperItem, layer: LayerId) -> Nm {
        let me = ticad_drc::rules::Subject { item: ItemRef::Track(u32::MAX), net: self.net, prims: std::slice::from_ref(prim) };
        let them = ticad_drc::rules::Subject { item: other.item, net: other.net, prims: &other.prims };
        if other.hole_only {
            res.hole_clearance(b, me, them, Some(layer))
        } else {
            res.clearance(b, me, them, Some(layer))
        }
    }

    /// Check a primitive on given layers. Returns the worst blocker, if any.
    pub fn check(&self, b: &Board, idx: &CopperIndex, prim: &Prim, layers: &[LayerId]) -> Option<Blocker> {
        self.check_item(b, idx, prim, layers, false)
    }

    /// [`Route::check`] for a track (`is_via` false) or a via: a rule area forbids each
    /// separately ("no tracks" still lets a via through, as in KiCad).
    pub fn check_item(&self, b: &Board, idx: &CopperIndex, prim: &Prim, layers: &[LayerId], is_via: bool) -> Option<Blocker> {
        let max_clear = b.rules.netclasses.iter().map(|c| c.clearance).chain([b.rules.clearance]).max().unwrap_or(0) + 1_000_000;
        let bb = prim.bbox();
        let res = ticad_drc::Resolver::new(b);
        let mut worst: Option<(f64, Blocker)> = None;
        for &l in layers {
            for j in idx.query_items(l, &bb.inflate(max_clear)) {
                let it = &idx.items[j as usize];
                if it.has_net(self.net) && !it.hole_only {
                    continue;
                }
                if it.fill.is_some() && !self.opts.zones_are_obstacles {
                    continue;
                }
                let req = self.clearance_for(b, &res, prim, it, l);
                let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        worst = Some((
                            deficit,
                            Blocker {
                                item: Some(it.item),
                                what: format!("{} on {}", ticad_drc::describe(b, it.item), l),
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: it.bbox.center(),
                            },
                        ));
                    }
                }
            }
            // Keepouts.
            for z in &b.zones {
                let Some(k) = &z.keepout else { continue };
                if !z.layers.contains(l) || !(if is_via { k.vias } else { k.tracks }) {
                    continue;
                }
                for ring in &z.outline {
                    let poly = Prim::Poly { pts: ring.iter().map(|p| P::from(*p)).collect() };
                    if gap(prim, &poly) <= 0.0 {
                        let what = if is_via { "vias" } else { "tracks" };
                        return Some(Blocker { item: None, what: format!("rule area '{}' on {} (no {what} allowed)", z.name, l), required: 0, actual: 0, at: ring[0] });
                    }
                }
            }
        }
        if self.opts.check_edges {
            let req = b.rules.min_copper_edge_clearance;
            for e in self.edges.iter() {
                let g = gap(prim, e);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        let a = e.anchor();
                        let at = Point::new(a.x as i64, a.y as i64);
                        worst = Some((deficit, Blocker { item: None, what: "board edge (Edge.Cuts)".into(), required: req, actual: g.max(0.0) as Nm, at }));
                    }
                }
            }
            // Must stay inside the outline.
            if let Some(outline) = &self.outline {
                let (a, bpt) = prim.ends();
                if !pt_in_poly(a, outline) || !pt_in_poly(bpt, outline) {
                    return Some(Blocker { item: None, what: "outside the board outline".into(), required: 0, actual: 0, at: Point::new(bpt.x as i64, bpt.y as i64) });
                }
            }
        }
        worst.map(|w| w.1)
    }

    /// Every foreign item that blocks `prim` on the current layer (for shove decisions).
    /// Returns None if something unmovable (pad, via, zone, edge, keepout) blocks.
    pub fn movable_blockers(&self, b: &Board, idx: &CopperIndex, prim: &Prim) -> Option<Vec<u32>> {
        let res = ticad_drc::Resolver::new(b);
        let l = self.layer;
        let mut out = Vec::new();
        for j in idx.query_items(l, &prim.bbox().inflate(5_000_000)) {
            let it = &idx.items[j as usize];
            if it.has_net(self.net) && !it.hole_only {
                continue;
            }
            if it.fill.is_some() && !self.opts.zones_are_obstacles {
                continue;
            }
            let req = self.clearance_for(b, &res, prim, it, l);
            let g = idx.gap_prims_item(std::slice::from_ref(prim), l, j, req as f64);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                match it.item {
                    ItemRef::Track(t) if !b.tracks[t as usize].locked => out.push(t),
                    _ => return None,
                }
            }
        }
        Some(out)
    }

    /// Try to extend the route with a straight segment to `to`.
    pub fn to(&mut self, b: &Board, idx: &CopperIndex, to: Point) -> Outcome {
        if to == self.head {
            return Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, to) };
        }
        let seg = |t: f64| {
            let p = Point::new(self.head.x + ((to.x - self.head.x) as f64 * t) as i64, self.head.y + ((to.y - self.head.y) as f64 * t) as i64);
            (p, Prim::cap(self.head, p, self.width / 2))
        };
        let (_, full) = seg(1.0);
        if let Some(full_blocker) = self.check(b, idx, &full, &[self.layer]) {
            // Bisect for the furthest legal point.
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..24 {
                let mid = (lo + hi) / 2.0;
                if self.check(b, idx, &seg(mid).1, &[self.layer]).is_none() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let furthest = seg(lo).0;
            // Report the *first* obstacle along the path (just past the furthest legal point).
            let blocker = self.check(b, idx, &seg(hi).1, &[self.layer]).unwrap_or(full_blocker);
            // Snap to 1 µm grid.
            let furthest = Point::new((furthest.x / 1000) * 1000, (furthest.y / 1000) * 1000);
            return Outcome::Rejected { blocker, furthest };
        }
        self.tracks.push(Track { geom: TrackGeom::Segment { a: self.head, b: to }, width: self.width, layer: self.layer, net: self.net, locked: false, uuid: new_uuid() });
        self.steps.push((false, self.head, self.layer));
        self.head = to;
        Outcome::Accepted { head: to, reached_pad: self.pad_at(b, to) }
    }

    /// Place a via at the head and switch to `layer`.
    pub fn via(&mut self, b: &Board, idx: &CopperIndex, layer: LayerId) -> Outcome {
        let stack = b.copper_stack();
        if !stack.contains(&layer) {
            return Outcome::Rejected {
                blocker: Blocker { item: None, what: format!("{layer} is not a copper layer"), required: 0, actual: 0, at: self.head },
                furthest: self.head,
            };
        }
        let prim = Prim::cap(self.head, self.head, self.via_size / 2);
        if let Some(blocker) = self.check_item(b, idx, &prim, &stack, true) {
            return Outcome::Rejected { blocker, furthest: self.head };
        }
        // Hole-to-hole.
        let min_h2h = b.rules.min_hole_to_hole as f64;
        let hp = P::from(self.head);
        for (it, a, c, r) in ticad_drc::holes(b) {
            let d = ticad_geom::prim::pt_seg(hp, a, c) - r - self.via_drill as f64 / 2.0;
            if d < min_h2h - ticad_drc::DRC_EPSILON && d > -(r + self.via_drill as f64) {
                let same = match it {
                    ItemRef::Via(i) => b.vias[i as usize].net == self.net,
                    _ => false,
                };
                if !same || d < 0.0 {
                    return Outcome::Rejected {
                        blocker: Blocker { item: Some(it), what: format!("hole of {}", ticad_drc::describe(b, it)), required: min_h2h as Nm, actual: d.max(0.0) as Nm, at: self.head },
                        furthest: self.head,
                    };
                }
            }
        }
        self.vias.push(Via { pos: self.head, size: self.via_size, drill: self.via_drill, layers: (LayerId::F_CU, LayerId::B_CU), net: self.net, locked: false, unused: Default::default(), uuid: new_uuid() });
        self.steps.push((true, self.head, self.layer));
        self.layer = layer;
        Outcome::Accepted { head: self.head, reached_pad: self.pad_at(b, self.head) }
    }

    pub fn undo(&mut self, n: usize) -> usize {
        let mut k = 0;
        while k < n {
            let Some((is_via, head, layer)) = self.steps.pop() else { break };
            if is_via {
                self.vias.pop();
            } else {
                self.tracks.pop();
            }
            self.head = head;
            self.layer = layer;
            k += 1;
        }
        k
    }

    /// Same-net pad whose copper contains `p` on the current layer.
    pub fn pad_at(&self, b: &Board, p: Point) -> Option<String> {
        for f in &b.footprints {
            for pad in &f.pads {
                if pad.net != self.net || !pad.layers.contains(self.layer) {
                    continue;
                }
                let pr = ticad_geom::index::pad_prims(pad);
                let pp = P::from(p);
                if pr.iter().any(|x| gap(x, &Prim::Cap { a: pp, b: pp, r: 0.0 }) <= 0.0) {
                    return Some(format!("{}.{}", f.reference, pad.number));
                }
            }
        }
        None
    }

    /// Ops that commit the pending route.
    pub fn commit_ops(&self) -> Vec<Op> {
        self.tracks.iter().cloned().map(Op::AddTrack).chain(self.vias.iter().cloned().map(Op::AddVia)).collect()
    }

    pub fn pending_len(&self) -> usize {
        self.steps.len()
    }
}

/// Closed board outline polygon, if the Edge.Cuts form a single loop we can chain.
pub fn board_outline(b: &Board) -> Option<Vec<P>> {
    let edges = ticad_drc::edge_prims(b);
    let segs: Vec<(P, P)> = edges
        .iter()
        .flat_map(|e| match e {
            Prim::Cap { a, b, .. } => vec![(*a, *b)],
            Prim::Arc { .. } => {
                // Chain arcs by their end points (outline polygon approximates the arc chord).
                let c = e.arc_c().unwrap();
                (0..16).map(|i| (c.point(i as f64 / 16.0), c.point((i + 1) as f64 / 16.0))).collect()
            }
            _ => vec![],
        })
        .collect();
    if segs.len() < 3 {
        return None;
    }
    // Chain greedily from the first segment, matching endpoints within 10 µm.
    let close = |p: P, q: P| (p.x - q.x).abs() < 10_000.0 && (p.y - q.y).abs() < 10_000.0;
    // Try each starting segment; return the largest closed loop (the outer outline).
    let mut best: Option<Vec<P>> = None;
    for start in 0..segs.len() {
        if let Some(l) = chain(&segs, start, &close) {
            let area = poly_area(&l).abs();
            if best.as_ref().is_none_or(|b| poly_area(b).abs() < area) {
                best = Some(l);
            }
        }
        if start > 64 {
            break;
        }
    }
    best
}

fn poly_area(p: &[P]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].cross(p[(i + 1) % n])).sum::<f64>() / 2.0
}

fn chain(segs: &[(P, P)], start: usize, close: &impl Fn(P, P) -> bool) -> Option<Vec<P>> {
    let mut used = vec![false; segs.len()];
    let mut pts = vec![segs[start].0, segs[start].1];
    used[start] = true;
    loop {
        let last = *pts.last().unwrap();
        if close(last, pts[0]) && pts.len() > 3 {
            pts.pop();
            return Some(pts);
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
            return None;
        };
        used[i] = true;
        pts.push(if rev { segs[i].0 } else { segs[i].1 });
    }
}
