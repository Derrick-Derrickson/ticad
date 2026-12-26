//! Multi-trace bus routing (`BusRoute`) over [`MultiRoute`] (T3.066, REQ_RTE_052,
//! ARCH_ROUTE_004).
//!
//! Two or more connections (a start pad and a target pad each) are routed together:
//!
//! 1. the members are ordered across the bus by the lateral position of their start pads, so the
//!    order is fixed before any copper is laid and never changes along the bus;
//! 2. each member is gathered from its start pad to its place in the bus, at the user's
//!    track-to-track spacing (edge to edge, default the clearance; a smaller value is refused);
//! 3. the bus is routed along its centre line with the shared verbs of [`MultiRoute`] (`to`,
//!    `via`, `undo`, `commit_ops`); the spacing can be changed while routing, which tapers the
//!    members from the old to the new spacing;
//! 4. each member is completed to its own target pad by itself (fan-out). A member that cannot
//!    finish, or whose completion would cross another member, is left open and named.

use std::sync::Arc;

use ticad_core::snapshot::Part;
use ticad_core::{Op, Snapshot};
use ticad_geom::index::track_prims;
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::units::to_mm;
use ticad_model::*;

use crate::line::{pt, F};
use crate::multi::MultiRoute;
use crate::session::{Outcome, Route, Start};
use crate::settings::{OptimiserEffort, Posture, RouteSettings};

/// One connection of the bus: the pad it starts at and the pad it ends on (`REF.NUMBER`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusConnection {
    pub from: String,
    pub to: String,
}

/// A point of the bus centre line. When `spacing` is set the bus changes to that spacing after
/// reaching the point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusWaypoint {
    pub at: Point,
    pub spacing: Option<Nm>,
}

/// What to route as a bus.
#[derive(Clone)]
pub struct BusParams {
    pub connections: Vec<BusConnection>,
    /// Track-to-track (edge to edge) spacing; `None` is the clearance.
    pub spacing: Option<Nm>,
    /// Copper layer of the bus; `None` is the first layer all the pads share.
    pub layer: Option<LayerId>,
    /// Track width of every member; `None` is the rule width of each net.
    pub width: Option<Nm>,
    /// Centre-line points after the gather point. Empty: straight to the fan-out point.
    pub path: Vec<BusWaypoint>,
    pub settings: RouteSettings,
}

impl BusParams {
    pub fn new(connections: Vec<BusConnection>) -> Self {
        BusParams { connections, spacing: None, layer: None, width: None, path: Vec::new(), settings: RouteSettings::default() }
    }
}

/// A member that was left open, with the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenMember {
    pub from: String,
    pub to: String,
    pub reason: String,
}

/// The outcome of [`route_bus`].
pub struct BusResult {
    /// The operations of one commit.
    pub ops: Vec<Op>,
    /// The spacing the bus ended with.
    pub spacing: Nm,
    /// Members that reached their target pad, in bus order.
    pub routed: Vec<BusConnection>,
    /// Members left open, in bus order.
    pub open: Vec<OpenMember>,
}

struct Ends {
    start: Point,
    target: Point,
    target_layers: LayerSet,
}

/// A bus route in progress: members in bus order over a [`MultiRoute`].
pub struct BusRoute {
    snap: Arc<Snapshot>,
    multi: MultiRoute,
    /// Members in bus order; `multi.routes()[k]` is `members[k]`.
    members: Vec<BusConnection>,
    ends: Vec<Ends>,
    widths: Vec<Nm>,
    required: Nm,
    dir: F,
    end_point: Point,
}

const DIAG: f64 = std::f64::consts::FRAC_1_SQRT_2;
const DIRS8: [F; 8] = [(1.0, 0.0), (DIAG, DIAG), (0.0, 1.0), (-DIAG, DIAG), (-1.0, 0.0), (-DIAG, -DIAG), (0.0, -1.0), (DIAG, -DIAG)];

fn unit(a: Point, b: Point) -> Option<F> {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = (dx * dx + dy * dy).sqrt();
    (len >= 1.0).then_some((dx / len, dy / len))
}

fn snap8(v: F) -> F {
    let k = ((v.1.atan2(v.0) / std::f64::consts::FRAC_PI_4).round() as i64).rem_euclid(8) as usize;
    DIRS8[k]
}

fn dot(a: F, b: F) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn fp(p: Point) -> F {
    (p.x as f64, p.y as f64)
}

fn mm(nm: Nm) -> String {
    format!("{:.3}", to_mm(nm))
}

/// Signed offsets from the bus centre line, one per member in bus order, giving `spacing`
/// between the edges of neighbouring tracks.
fn offsets_for(widths: &[Nm], spacing: Nm) -> Vec<Nm> {
    let mut pos = vec![0i64; widths.len()];
    for k in 1..widths.len() {
        pos[k] = pos[k - 1] + (widths[k - 1] + widths[k] + 1) / 2 + spacing;
    }
    let mid = pos.last().copied().unwrap_or(0) / 2;
    pos.into_iter().map(|p| p - mid).collect()
}

/// The first clearance violation between two tracks of different nets: (required, actual).
fn track_conflict(b: &Board, res: &ticad_rules::Resolver, layer: LayerId, a: &Track, c: &Track) -> Option<(Nm, Nm)> {
    if a.net == c.net || a.layer != c.layer {
        return None;
    }
    let (pa, pc) = (track_prims(a), track_prims(c));
    let sa = ticad_rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: a.net, prims: &pa };
    let sc = ticad_rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: c.net, prims: &pc };
    let req = res.clearance(b, sa, sc, Some(layer));
    let g = pa.iter().flat_map(|x| pc.iter().map(move |y| gap(x, y))).fold(f64::INFINITY, f64::min);
    (g < req as f64 - ticad_drc::DRC_EPSILON).then(|| (req, g.max(0.0) as Nm))
}

/// Extend `r` to `to` by the corner style's planned segments (45-degree runs), stopping at the
/// first reject.
fn to_planned(r: &mut Route, b: &Board, idx: &CopperIndex, to: Point) -> Outcome {
    let mut out = Outcome::Accepted { head: r.head, reached_pad: None };
    for wp in r.plan_to(to) {
        out = r.to(b, idx, wp);
        if matches!(out, Outcome::Rejected { .. }) {
            break;
        }
    }
    out
}

impl BusRoute {
    /// Order the members, check the spacing and gather every member to its place in the bus.
    /// The bus starts at the gather point ([`BusRoute::head`]); nothing is committed.
    pub fn begin(snap: &Arc<Snapshot>, p: &BusParams) -> Result<BusRoute, String> {
        let snap = if snap.index().is_some() {
            snap.clone()
        } else {
            let idx = Arc::new(CopperIndex::build(&snap.board));
            Arc::new(snap.with_part(snap.rev, Part::Index(idx)))
        };
        let b = &snap.board;
        let idx = snap.index().expect("index attached above");
        if p.connections.len() < 2 {
            return Err(format!("a bus needs two or more connections, got {}", p.connections.len()));
        }

        // Resolve the pads.
        let mut ends: Vec<Ends> = Vec::new();
        let mut start_layers: Option<LayerSet> = None;
        for (i, c) in p.connections.iter().enumerate() {
            let (fi, pi) = b.find_pad(&c.from).ok_or_else(|| format!("no pad '{}' (use REF.NUMBER, e.g. U3.7)", c.from))?;
            let (ti, tpi) = b.find_pad(&c.to).ok_or_else(|| format!("no pad '{}' (use REF.NUMBER, e.g. U3.7)", c.to))?;
            let (sp, tp) = (&b.footprints[fi].pads[pi], &b.footprints[ti].pads[tpi]);
            if sp.net == NetId::NONE {
                return Err(format!("pad {} has no net", c.from));
            }
            if sp.net != tp.net {
                return Err(format!("pads {} [{}] and {} [{}] are on different nets", c.from, b.net_name(sp.net), c.to, b.net_name(tp.net)));
            }
            if p.connections[..i].iter().any(|o| o.from == c.from) {
                return Err(format!("pad {} starts more than one connection", c.from));
            }
            let cu = sp.layers.copper();
            start_layers = Some(start_layers.map_or(cu, |l| l.intersect(cu)));
            ends.push(Ends { start: sp.pos, target: tp.pos, target_layers: tp.layers.copper() });
        }
        let layer = match p.layer {
            Some(l) => l,
            None => {
                let common = start_layers.expect("two or more connections");
                if common.contains(LayerId::F_CU) {
                    LayerId::F_CU
                } else {
                    common.iter().next().ok_or("the start pads share no copper layer")?
                }
            }
        };

        // Bus direction and member order across it.
        let n_conn = ends.len() as f64;
        let centroid = |f: &dyn Fn(&Ends) -> Point| {
            let (sx, sy) = ends.iter().map(|e| fp(f(e))).fold((0.0, 0.0), |a, q| (a.0 + q.0, a.1 + q.1));
            (sx / n_conn, sy / n_conn)
        };
        let from_c = centroid(&|e| e.start);
        let toward = match p.path.first() {
            Some(w) => fp(w.at),
            None => centroid(&|e| e.target),
        };
        let v = (toward.0 - from_c.0, toward.1 - from_c.1);
        if v.0.abs() < 1.0 && v.1.abs() < 1.0 {
            return Err("the bus has no direction: the start pads and the target are at the same place".into());
        }
        let u = snap8(v);
        let n = (-u.1, u.0);
        let mut order: Vec<usize> = (0..ends.len()).collect();
        order.sort_by(|&a, &c| dot(fp(ends[a].start), n).total_cmp(&dot(fp(ends[c].start), n)).then(a.cmp(&c)));
        let members: Vec<BusConnection> = order.iter().map(|&i| p.connections[i].clone()).collect();
        let ends: Vec<Ends> = {
            let mut slots: Vec<Option<Ends>> = ends.into_iter().map(Some).collect();
            order.iter().map(|&i| slots[i].take().expect("each member once")).collect()
        };

        // Member sessions give the widths; the spacing is checked against the rules.
        // The live optimiser reshapes one track at a time and would break the spacing, so it is off.
        let mut settings = p.settings.clone();
        settings.optimiser_effort = OptimiserEffort::Off;
        let mut routes: Vec<Route> = Vec::with_capacity(members.len());
        for m in &members {
            routes.push(Route::begin_on(snap.clone(), Start::Pad(&m.from), Some(layer), p.width, settings.clone()).map_err(|e| format!("{}: {}", m.from, e.0))?);
        }
        let widths: Vec<Nm> = routes.iter().map(|r| r.width).collect();
        let required = {
            let res = ticad_rules::Resolver::new(b);
            let mut req: Option<Nm> = None;
            for i in 0..routes.len() {
                for j in (i + 1)..routes.len() {
                    if routes[i].net == routes[j].net {
                        continue;
                    }
                    let (pi, pj) = (Prim::cap(ends[i].start, ends[i].start, (widths[i] / 2).max(1)), Prim::cap(ends[j].start, ends[j].start, (widths[j] / 2).max(1)));
                    let si = ticad_rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: routes[i].net, prims: std::slice::from_ref(&pi) };
                    let sj = ticad_rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: routes[j].net, prims: std::slice::from_ref(&pj) };
                    req = Some(req.unwrap_or(0).max(res.clearance(b, si, sj, Some(layer))));
                }
            }
            req.unwrap_or_else(|| routes.iter().map(|r| r.clearance).max().unwrap_or(0))
        };
        let spacing = p.spacing.unwrap_or(required);
        if spacing < required {
            return Err(format!("bus spacing {} mm is below the clearance {} mm: refused", mm(spacing), mm(required)));
        }
        let offsets = offsets_for(&widths, spacing);

        // The straight bus: its centre line is placed laterally to split the gather and fan-out
        // shifts, and the gather and fan-out lengths leave room for 45-degree runs.
        let lat = |q: Point| dot(fp(q), n);
        let fwd = |q: Point| dot(fp(q), u);
        let lat_c = ends.iter().zip(&offsets).map(|(e, &o)| (lat(e.start) + lat(e.target)) / 2.0 - o as f64).sum::<f64>() / n_conn;
        let margin = (spacing + widths.iter().copied().max().unwrap_or(0)) as f64;
        let shift_in = ends.iter().zip(&offsets).map(|(e, &o)| (lat(e.start) - lat_c - o as f64).abs()).fold(0.0, f64::max);
        let shift_out = ends.iter().zip(&offsets).map(|(e, &o)| (lat(e.target) - lat_c - o as f64).abs()).fold(0.0, f64::max);
        let fwd0 = ends.iter().map(|e| fwd(e.start)).fold(f64::MIN, f64::max) + shift_in + margin;
        let fwd_end = ends.iter().map(|e| fwd(e.target)).fold(f64::MAX, f64::min) - shift_out - margin;
        let at = |f: f64| pt((u.0 * f + n.0 * lat_c, u.1 * f + n.1 * lat_c));
        let (c0, end_point) = (at(fwd0), at(fwd_end));
        if p.path.is_empty() && fwd_end <= fwd0 {
            return Err(format!(
                "the pads are too close for a bus: it needs {} mm between the last start pad and the first target pad",
                mm((fwd0 - fwd_end) as Nm + 1)
            ));
        }
        let first = p.path.first().map_or(end_point, |w| w.at);
        let d1 = unit(c0, first).ok_or("the first bus point is at the gather point")?;
        if dot(d1, u) <= 0.0 {
            return Err("the first bus point is behind the gather point".into());
        }

        // Gather every member to its place in the bus.
        let n1 = (-d1.1, d1.0);
        for (k, r) in routes.iter_mut().enumerate() {
            let g = pt((c0.x as f64 + n1.0 * offsets[k] as f64, c0.y as f64 + n1.1 * offsets[k] as f64));
            if let Outcome::Rejected { blocker, .. } = to_planned(r, b, idx, g) {
                return Err(format!("member {} -> {} cannot gather into the bus: {}", members[k].from, members[k].to, blocker.what));
            }
        }
        let res = ticad_rules::Resolver::new(b);
        for i in 0..routes.len() {
            for j in (i + 1)..routes.len() {
                for (a, c) in routes[i].tracks.iter().flat_map(|a| routes[j].tracks.iter().map(move |c| (a, c))) {
                    if let Some((req, act)) = track_conflict(b, &res, layer, a, c) {
                        return Err(format!(
                            "members {} and {} cross while gathering (clearance {} mm, actual {} mm): their start pads are not in a straight order across the bus",
                            members[i].from,
                            members[j].from,
                            mm(req),
                            mm(act)
                        ));
                    }
                }
            }
        }

        let multi = MultiRoute::new(routes, offsets, c0).map_err(|e| e.0)?;
        Ok(BusRoute { snap, multi, members, ends, widths, required, dir: d1, end_point })
    }

    /// Members in bus order.
    pub fn members(&self) -> &[BusConnection] {
        &self.members
    }

    /// The member sessions, in bus order.
    pub fn routes(&self) -> &[Route] {
        self.multi.routes()
    }

    /// The current track-to-track spacing.
    pub fn spacing(&self) -> Nm {
        let o = self.multi.offsets();
        o[1] - o[0] - (self.widths[0] + self.widths[1] + 1) / 2
    }

    /// The smallest spacing allowed: the clearance between the members.
    pub fn required_spacing(&self) -> Nm {
        self.required
    }

    /// Head of the bus centre line.
    pub fn head(&self) -> Point {
        self.multi.head()
    }

    /// Where a straight bus ends and the members fan out to their pads.
    pub fn default_end(&self) -> Point {
        self.end_point
    }

    /// Extend the bus along the centre line to `to` (the shared verb: all members, one step).
    pub fn to(&mut self, to: Point) -> Outcome {
        let before = self.multi.head();
        let snap = self.snap.clone();
        let out = self.multi.to(&snap.board, snap.index().expect("index attached at begin"), to);
        if matches!(out, Outcome::Accepted { .. })
            && let Some(d) = unit(before, to)
        {
            self.dir = d;
        }
        out
    }

    /// Change layer with a via for every member (the shared verb).
    pub fn via(&mut self, layer: LayerId) -> Outcome {
        let snap = self.snap.clone();
        self.multi.via(&snap.board, snap.index().expect("index attached at begin"), layer)
    }

    /// Undo the last `n` bus steps.
    pub fn undo(&mut self, n: usize) -> usize {
        self.multi.undo(n)
    }

    /// Number of bus steps that can be undone.
    pub fn pending_len(&self) -> usize {
        self.multi.pending_len()
    }

    /// Change the spacing while routing: the members taper from the old to the new spacing over
    /// a 45-degree run of the size of the largest shift, and every later step keeps the new one.
    /// A spacing below the clearance is refused.
    pub fn set_spacing(&mut self, spacing: Nm) -> Result<Outcome, String> {
        if spacing < self.required {
            return Err(format!("bus spacing {} mm is below the clearance {} mm: refused", mm(spacing), mm(self.required)));
        }
        let new = offsets_for(&self.widths, spacing);
        let old = self.multi.offsets().to_vec();
        if new == old {
            return Ok(Outcome::Accepted { head: self.head(), reached_pad: None });
        }
        let run = new.iter().zip(&old).map(|(a, b)| (a - b).abs()).max().unwrap_or(0).max(1) as f64;
        let h = self.head();
        let to = pt((h.x as f64 + self.dir.0 * run, h.y as f64 + self.dir.1 * run));
        let snap = self.snap.clone();
        Ok(self.multi.change_offsets(&snap.board, snap.index().expect("index attached at begin"), new, to))
    }

    /// Complete every member to its own target pad, one at a time in bus order, trying the corner
    /// postures in turn. A member that cannot reach its pad, or whose completion would come
    /// within the clearance of another member, is left as it was and is returned with the reason.
    pub fn finish(&mut self) -> Vec<OpenMember> {
        let snap = self.snap.clone();
        let (b, idx) = (&snap.board, snap.index().expect("index attached at begin"));
        let res = ticad_rules::Resolver::new(b);
        let mut open = Vec::new();
        for k in 0..self.members.len() {
            let (target, layers) = (self.ends[k].target, self.ends[k].target_layers);
            let m = self.members[k].clone();
            let backup = self.multi.routes()[k].clone();
            let mut why = String::new();
            if !layers.contains(backup.layer) {
                why = format!("pad {} is not on {}", m.to, backup.layer);
            } else if backup.head != target {
                for posture in [Posture::Auto, Posture::DiagonalFirst, Posture::StraightFirst] {
                    let mut cand = backup.clone();
                    cand.set_posture(posture);
                    match to_planned(&mut cand, b, idx, target) {
                        Outcome::Accepted { head, .. } if head == target => {
                            let added = &cand.tracks[backup.tracks.len()..];
                            let crossing = self.multi.routes().iter().enumerate().filter(|(j, _)| *j != k).find_map(|(j, o)| {
                                added.iter().flat_map(|a| o.tracks.iter().map(move |c| (a, c))).find_map(|(a, c)| track_conflict(b, &res, cand.layer, a, c).map(|(req, act)| (j, req, act)))
                            });
                            match crossing {
                                None => {
                                    self.multi.routes_mut()[k] = cand;
                                    why.clear();
                                    break;
                                }
                                Some((j, req, act)) => {
                                    why = format!("its completion would cross member {} (clearance {} mm, actual {} mm)", self.members[j].from, mm(req), mm(act));
                                }
                            }
                        }
                        Outcome::Accepted { head, .. } => why = format!("stopped at {head} short of the pad"),
                        Outcome::Rejected { blocker, furthest } => why = format!("{} (furthest legal point {furthest})", blocker.what),
                    }
                }
            }
            if !why.is_empty() {
                open.push(OpenMember { from: m.from, to: m.to, reason: why });
            }
        }
        open
    }

    /// The operations of one commit: every member's pending tracks, vias and shoves.
    pub fn commit_ops(&self) -> Vec<Op> {
        self.multi.commit_ops()
    }
}

/// Route a whole bus in one go: gather, run the centre line through `p.path` (changing the
/// spacing at the waypoints that carry one), fan out to the target pads, and return the
/// operations of one commit. A reject on the bus is an error naming the member and the blocker;
/// a member that cannot finish is listed in [`BusResult::open`] and its bus tracks are kept.
pub fn route_bus(snap: &Arc<Snapshot>, p: &BusParams) -> Result<BusResult, String> {
    let mut bus = BusRoute::begin(snap, p)?;
    let steps: Vec<BusWaypoint> = if p.path.is_empty() { vec![BusWaypoint { at: bus.default_end(), spacing: None }] } else { p.path.clone() };
    for w in &steps {
        if let Outcome::Rejected { blocker, furthest } = bus.to(w.at) {
            return Err(format!(
                "bus rejected on the way to {}: {} (required {} mm, actual {} mm; furthest legal point {furthest})",
                w.at,
                blocker.what,
                mm(blocker.required),
                mm(blocker.actual)
            ));
        }
        if let Some(s) = w.spacing {
            match bus.set_spacing(s)? {
                Outcome::Accepted { .. } => {}
                Outcome::Rejected { blocker, furthest } => {
                    return Err(format!("bus cannot change to spacing {} mm at {}: {} (furthest legal point {furthest})", mm(s), w.at, blocker.what));
                }
            }
        }
    }
    let open = bus.finish();
    let routed = bus.members().iter().filter(|m| !open.iter().any(|o| o.from == m.from)).cloned().collect();
    Ok(BusResult { ops: bus.commit_ops(), spacing: bus.spacing(), routed, open })
}
