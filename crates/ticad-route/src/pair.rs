//! Coupled differential pair routing (`PairRoute`) over [`MultiRoute`] (T3.065, REQ_RTE_046,
//! REQ_RTE_047, REQ_RTE_016, ARCH_ROUTE_004).
//!
//! A pair route starts at either pad of a differential pair; the partner pad is found on the
//! other net. It has the verbs of single-track routing:
//!
//! - [`PairRoute::to`] extends the pair to a centre-line point. From two separate points (the
//!   start pads, or the vias just placed) it first builds the breakout onto the coupled centre
//!   line, then runs both legs at the rule width and gap.
//! - [`PairRoute::to_pads`] runs the pair into a pad of the pair and its partner.
//! - [`PairRoute::via`] spreads the legs to the via gap, places a coupled via pair and continues
//!   on the other layer with that layer's width and gap.
//! - [`PairRoute::via_structure`] does the same with a via-pair structure in place of the plain
//!   via pair: its vias, tracks and anti-pad voids are placed as one unit, turned to the pair's
//!   direction (see [`crate::via_structure`]).
//! - [`PairRoute::undo`] and [`PairRoute::commit_ops`].
//! - [`PairRoute::set_override`] sets the width, gap and via gap of the following steps
//!   (see [`crate::pair_override`]).
//!
//! Every step is built on a copy of the session and kept only when every segment of both legs
//! passed the checker, against the board and against the other leg. The board is the one of the
//! last [`PairRoute::rebase`]: whoever steps the pair gives it the current board first.

use std::sync::Arc;

use ticad_core::snapshot::Part;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_geom::index::track_prims;
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::units::to_mm;
use ticad_model::*;
use ticad_rules::{Resolver, RuleKind, Subject};

use crate::corner::plan_waypoints;
use crate::line::{pt, F};
use crate::multi::MultiRoute;
use crate::pair_override::{pair_limits, PairLimits, PairOverride};
use crate::session::{next_route_rev, Blocker, Outcome, Route, Start};
use crate::via_structure::PairUnit;
use crate::settings::{ConflictMode, CornerStyle, OptimiserEffort, Posture, RouteSettings, ViaChoice, WidthChoice};

const DIAG: f64 = std::f64::consts::FRAC_1_SQRT_2;
const DIRS8: [F; 8] = [(1.0, 0.0), (DIAG, DIAG), (0.0, 1.0), (-DIAG, DIAG), (-1.0, 0.0), (-DIAG, -DIAG), (0.0, -1.0), (DIAG, -DIAG)];

/// The pair values that apply on one layer, resolved for the pair as one object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairDims {
    /// Track width of both legs.
    pub width: Nm,
    /// Edge-to-edge gap between the legs.
    pub gap: Nm,
    /// Edge-to-edge gap between the two vias of a coupled via pair.
    pub via_gap: Nm,
    /// Longest uncoupled length of a leg, when a rule limits it.
    pub uncoupled: Option<Nm>,
}

fn mm(nm: Nm) -> String {
    format!("{:.3}", to_mm(nm))
}

/// The track width of the pair `nets` on `layer` at `at`: the pair width rule, else the net
/// class, never below the board minimum.
pub(crate) fn pair_width(b: &Board, res: &Resolver, nets: [NetId; 2], layer: LayerId, at: Point) -> Nm {
    let head = Prim::cap(at, at, 1);
    let prims = std::slice::from_ref(&head);
    let subject = |net: NetId| Subject { item: ItemRef::Track(u32::MAX), net, prims };
    let w = res.pair_value(b, &RuleKind::DiffPairWidth, subject(nets[0]), subject(nets[1]), Some(layer)).unwrap_or_default();
    w.preferred()
        .or(w.min)
        .filter(|v| *v > 0)
        .unwrap_or_else(|| nets.iter().map(|&n| crate::sizes::resolve_sizes(b, n, layer, at).track_width).max().unwrap_or(0))
        .max(b.rules.min_track_width)
}

/// Resolve the width, gap, via gap and uncoupled-length limit of the pair `nets` (positive net
/// first) on `layer` at `at`: the pair rules that apply there, else the positive net's class.
/// The via gap is the larger of the two nets' class values, else the gap of the layer (there is
/// no via gap rule). A gap below the clearance the two nets must keep is refused.
pub fn pair_dims(b: &Board, nets: [NetId; 2], layer: LayerId, at: Point) -> Result<PairDims, String> {
    let res = Resolver::new(b);
    let head = Prim::cap(at, at, 1);
    let prims = std::slice::from_ref(&head);
    let subject = |net: NetId| Subject { item: ItemRef::Track(u32::MAX), net, prims };
    let value = |kind: RuleKind| res.pair_value(b, &kind, subject(nets[0]), subject(nets[1]), Some(layer)).unwrap_or_default();
    let width = pair_width(b, &res, nets, layer, at);
    let clearance = res.clearance(b, subject(nets[0]), subject(nets[1]), Some(layer));
    let g = value(RuleKind::DiffPairGap);
    let gap = g.preferred().or(g.min).filter(|v| *v > 0).unwrap_or(clearance);
    if (gap as f64) < clearance as f64 - ticad_drc::DRC_EPSILON {
        return Err(format!(
            "differential pair gap {} mm on {layer} is below the {} mm clearance between {} and {}",
            mm(gap),
            mm(clearance),
            b.net_name(nets[0]),
            b.net_name(nets[1])
        ));
    }
    let via_gap = nets.iter().filter_map(|&n| b.net_params(n)).map(|c| c.diff_pair_via_gap).max().filter(|v| *v > 0).unwrap_or(gap);
    Ok(PairDims { width, gap, via_gap, uncoupled: value(RuleKind::DiffPairUncoupled).max })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The legs end at two separate points (the pads, or a via pair).
    Open,
    /// The legs run side by side at the gap.
    Coupled,
    /// The pair ended on its target pads.
    Finished,
}

/// Why an attempt at a step failed. The variants are ordered by how much they tell the user.
pub(crate) enum Fail {
    Geometry(String),
    Uncoupled(Nm, Nm),
    Breakout(Blocker),
    Coupled(Blocker),
}

impl Fail {
    fn rank(&self) -> u8 {
        match self {
            Fail::Geometry(_) => 0,
            Fail::Uncoupled(..) => 1,
            Fail::Breakout(_) => 2,
            Fail::Coupled(_) => 3,
        }
    }
}

/// Keep the most telling failure: the higher rank, then the shorter uncoupled length.
fn keep(best: &mut Option<Fail>, f: Fail) {
    let better = match (&*best, &f) {
        (None, _) => true,
        (Some(Fail::Uncoupled(a, _)), Fail::Uncoupled(b, _)) => b < a,
        (Some(o), n) => n.rank() > o.rank(),
    };
    if better {
        *best = Some(f);
    }
}

#[derive(Clone)]
struct Saved {
    multi: MultiRoute,
    dims: PairDims,
    phase: Phase,
    uncoupled: [f64; 2],
    dir: Option<F>,
    unit_tracks: usize,
}

/// A differential pair route in progress. Member 0 is the positive net.
#[derive(Clone)]
pub struct PairRoute {
    pub(crate) snap: Arc<Snapshot>,
    pub(crate) multi: MultiRoute,
    pads: [String; 2],
    pub(crate) nets: [NetId; 2],
    pub(crate) dims: PairDims,
    pub(crate) phase: Phase,
    /// Uncoupled length of each leg so far.
    uncoupled: [f64; 2],
    /// Direction of the last coupled run.
    pub(crate) dir: Option<F>,
    /// Values set for this route in place of the rule values; undo leaves them.
    pub(crate) dim_override: PairOverride,
    /// The ranges of the dimensions at the head.
    pub(crate) limits: PairLimits,
    /// Tracks of placed via structures: the legs hold them, but they are not part of their paths.
    unit_tracks: Vec<String>,
    /// Shared with the trial copies each preview and step makes, so their cost does not grow
    /// with the steps taken.
    history: Vec<Arc<Saved>>,
    settings: RouteSettings,
    pub(crate) rev: u64,
}

/// The breakout from two points onto the coupled centre line.
struct Breakout {
    paths: [Vec<Point>; 2],
    /// The centre-line point where the coupled run starts.
    gather: Point,
    lengths: [f64; 2],
}

fn fp(p: Point) -> F {
    (p.x as f64, p.y as f64)
}

fn dot(a: F, b: F) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn unit(a: Point, b: Point) -> Option<F> {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = (dx * dx + dy * dy).sqrt();
    (len >= 1.0).then_some((dx / len, dy / len))
}

fn snap8(v: F) -> F {
    let k = ((v.1.atan2(v.0) / std::f64::consts::FRAC_PI_4).round() as i64).rem_euclid(8) as usize;
    DIRS8[k]
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

/// Octilinear directions to try for a breakout from `heads` towards `toward`: `prefer`, then
/// square off the line joining the two points, then towards the target.
fn directions(heads: [Point; 2], toward: Point, prefer: Option<F>) -> Vec<F> {
    let m = midpoint(heads[0], heads[1]);
    let v = (toward.x as f64 - m.x as f64, toward.y as f64 - m.y as f64);
    let len = dot(v, v).sqrt();
    let axis = (heads[1].x as f64 - heads[0].x as f64, heads[1].y as f64 - heads[0].y as f64);
    let mut perp = snap8((-axis.1, axis.0));
    if dot(perp, v) < 0.0 {
        perp = (-perp.0, -perp.1);
    }
    if len < 1.0 {
        return prefer.into_iter().chain([perp, (-perp.0, -perp.1)]).collect();
    }
    let k = snap8(v);
    let turn = |d: F, s: f64| snap8((d.0 * DIAG - s * d.1 * DIAG, s * d.0 * DIAG + d.1 * DIAG));
    let ahead = (dot(perp, v) > 0.3 * len).then_some(perp);
    let mut out: Vec<F> = Vec::new();
    for d in prefer.into_iter().chain(ahead).chain([k, turn(k, 1.0), turn(k, -1.0), perp]) {
        if dot(d, v) > 1e-6 * len && !out.iter().any(|o| dot(*o, d) > 0.999) {
            out.push(d);
        }
    }
    out
}

/// Drop repeated points and points in the middle of a straight run.
fn simplify(path: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(path.len());
    for p in path {
        if out.last().is_some_and(|q| q.dist(p) < 2.0) {
            continue;
        }
        if out.len() >= 2
            && let (Some(d1), Some(d2)) = (unit(out[out.len() - 2], out[out.len() - 1]), unit(out[out.len() - 1], p))
            && dot(d1, d2) > 0.999_999_9
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

/// Breakout geometry: from `heads` in direction `dir` to the lanes at the signed offsets `offs`
/// (positive = left of `dir`). Each leg shifts sideways by one 45 degree segment, either first
/// or after a straight run; both are in their lanes after the same forward distance, and a
/// straight `tail` follows. `lead` adds forward distance before the lanes are reached.
fn breakout_geometry(heads: [Point; 2], dir: F, offs: [Nm; 2], tail: Nm, lead: Nm, diagonal_first: bool) -> Breakout {
    let n = (-dir.1, dir.0);
    let m = midpoint(heads[0], heads[1]);
    let rel = heads.map(|h| (h.x as f64 - m.x as f64, h.y as f64 - m.y as f64));
    let fwd = rel.map(|r| dot(r, dir));
    let shift: [f64; 2] = std::array::from_fn(|i| {
        let d = offs[i] as f64 - dot(rel[i], n);
        if d.abs() < 100.0 { 0.0 } else { d }
    });
    let reach = (0..2).map(|i| fwd[i] + shift[i].abs()).fold(f64::MIN, f64::max) + lead as f64;
    let gather = pt((m.x as f64 + dir.0 * (reach + tail as f64), m.y as f64 + dir.1 * (reach + tail as f64)));
    let lengths = std::array::from_fn(|i| shift[i].abs() * std::f64::consts::SQRT_2 + (reach - fwd[i] - shift[i].abs()).max(0.0));
    let paths = std::array::from_fn(|i| {
        let h = fp(heads[i]);
        let s = shift[i].abs();
        let diag = (dir.0 * s + n.0 * shift[i], dir.1 * s + n.1 * shift[i]);
        let run = (reach - fwd[i] - s).max(0.0);
        let end = pt((gather.x as f64 + n.0 * offs[i] as f64, gather.y as f64 + n.1 * offs[i] as f64));
        let bend = if diagonal_first {
            vec![pt((h.0 + diag.0, h.1 + diag.1))]
        } else {
            let p = (h.0 + dir.0 * run, h.1 + dir.1 * run);
            vec![pt(p), pt((p.0 + diag.0, p.1 + diag.1))]
        };
        simplify(std::iter::once(heads[i]).chain(bend).chain([end]).collect())
    });
    Breakout { paths, gather, lengths }
}

/// `snap` with the copper index the member sessions need.
fn indexed(snap: &Arc<Snapshot>) -> Arc<Snapshot> {
    if snap.index().is_some() {
        return snap.clone();
    }
    let idx = Arc::new(CopperIndex::build(&snap.board));
    Arc::new(snap.with_part(snap.rev, Part::Index(idx)))
}

fn segment(net: NetId, width: Nm, layer: LayerId, a: Point, b: Point) -> Track {
    Track { geom: TrackGeom::Segment { a, b }, width, layer, net, locked: false, uuid: new_uuid() }
}

fn blocker(what: impl Into<String>, at: Point) -> Blocker {
    Blocker { item: None, what: what.into(), required: 0, actual: 0, at }
}

/// A track or via of one leg where a pending via structure's void held by the other leg forbids
/// it. Each leg's own checks see only its own voids, and a pair structure's are all on one leg.
fn void_conflict(b: &Board, zones: [&[Zone]; 2], tracks: [&[Track]; 2], vias: [&[Via]; 2]) -> Option<Blocker> {
    let stack = b.copper_stack();
    (0..2).find_map(|i| {
        let held = zones[1 - i];
        let track = tracks[i]
            .iter()
            .find_map(|t| track_prims(t).iter().find_map(|p| crate::via_structure::void_forbids(held, p, &[t.layer], false)));
        track.or_else(|| {
            vias[i].iter().find_map(|v| {
                let layers = crate::via::span_layers_of(&stack, v.layers);
                crate::via_structure::void_forbids(held, &Prim::cap(v.pos, v.pos, v.size / 2), &layers, true)
            })
        })
    })
}

/// The first clash between the pending copper of the two legs: clearance, or one leg in a void of
/// the other's.
fn legs_conflict(b: &Board, a: &Route, c: &Route) -> Option<Blocker> {
    leg_conflict(b, &a.tracks, &a.vias, &c.tracks, &c.vias)
        .or_else(|| void_conflict(b, [&a.zones, &c.zones], [&a.tracks, &c.tracks], [&a.vias, &c.vias]))
}

/// The first clearance violation between the copper of one leg and the other.
fn leg_conflict(b: &Board, tracks_a: &[Track], vias_a: &[Via], tracks_c: &[Track], vias_c: &[Via]) -> Option<Blocker> {
    let res = Resolver::new(b);
    let stack = b.copper_stack();
    let tracks = |t: &[Track]| {
        t.iter()
            .map(|t| (ItemRef::Track(u32::MAX), t.net, LayerSet::single(t.layer), track_prims(t)))
            .collect::<Vec<_>>()
    };
    let vias = |v: &[Via]| {
        v.iter()
            .map(|v| {
                let mut on = crate::via::span_layers_of(&stack, v.layers).into_iter();
                let first = on.next().unwrap_or(v.layers.0);
                let set = on.fold(LayerSet::single(first), |s, l| s.union(LayerSet::single(l)));
                (ItemRef::Via(u32::MAX), v.net, set, vec![Prim::cap(v.pos, v.pos, v.size / 2)])
            })
            .collect::<Vec<_>>()
    };
    let a: Vec<_> = tracks(tracks_a).into_iter().chain(vias(vias_a)).collect();
    let c: Vec<_> = tracks(tracks_c).into_iter().chain(vias(vias_c)).collect();
    for (ia, na, la, pa) in &a {
        for (ic, nc, lc, pc) in &c {
            let Some(layer) = la.intersect(*lc).iter().next() else { continue };
            let sa = Subject { item: *ia, net: *na, prims: pa };
            let sc = Subject { item: *ic, net: *nc, prims: pc };
            let req = res.clearance(b, sa, sc, Some(layer));
            let g = pa.iter().flat_map(|x| pc.iter().map(move |y| gap(x, y))).fold(f64::INFINITY, f64::min);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                let at = pa.first().map(|p| pt((p.anchor().x, p.anchor().y))).unwrap_or(Point::new(0, 0));
                return Some(Blocker {
                    item: None,
                    what: format!("the legs {} and {} are too close on {layer}", b.net_name(*na), b.net_name(*nc)),
                    required: req,
                    actual: g.max(0.0) as Nm,
                    at,
                });
            }
        }
    }
    None
}

impl PairRoute {
    /// Start a pair route at `pad` (`REF.NUMBER`), a pad of either net of a differential pair.
    /// The partner is the nearest pad of the other net, in the same footprint when it has one.
    pub fn begin(snap: &Arc<Snapshot>, pad: &str, layer: Option<LayerId>, settings: RouteSettings) -> Result<PairRoute, String> {
        let snap = indexed(snap);
        let b = &snap.board;
        let (fi, pi) = b.find_pad(pad).ok_or_else(|| format!("no pad '{pad}' (use REF.NUMBER, e.g. U3.7)"))?;
        let start = &b.footprints[fi].pads[pi];
        if start.net == NetId::NONE {
            return Err(format!("pad {pad} has no net"));
        }
        let name = b.net_name(start.net);
        let pair = ticad_rules::diffpair::pair_of(b, name).ok_or_else(|| format!("net {name} of pad {pad} is not in a differential pair"))?;
        let other = pair.other(name).and_then(|n| b.net(n)).ok_or_else(|| format!("differential pair {} has no second net on the board", pair.name))?;
        let (nets, positive_first) = if pair.positive == name { ([start.net, other], true) } else { ([other, start.net], false) };
        let partner = partner_pad(b, (fi, pi), other).ok_or_else(|| format!("net {} has no pad to pair with {pad}", b.net_name(other)))?;
        let partner_spec = pad_spec(b, partner);
        let pads = if positive_first { [pad.to_owned(), partner_spec] } else { [partner_spec, pad.to_owned()] };

        let common = start.layers.copper().intersect(b.footprints[partner.0].pads[partner.1].layers.copper());
        let layer = match layer {
            Some(l) if common.contains(l) => l,
            Some(l) => return Err(format!("pads {} and {} are not both on {l}", pads[0], pads[1])),
            None if common.contains(LayerId::F_CU) => LayerId::F_CU,
            None => common.iter().next().ok_or_else(|| format!("pads {} and {} share no copper layer", pads[0], pads[1]))?,
        };
        let dims = pair_dims(b, nets, layer, start.pos)?;
        let mut member = member_settings(&settings, dims.width);
        member.width_choice = WidthChoice::Fixed(dims.width);
        let mut routes = Vec::with_capacity(2);
        for spec in &pads {
            let mut r = Route::begin_on(snap.clone(), Start::Pad(spec), Some(layer), None, member.clone()).map_err(|e| format!("{spec}: {}", e.0))?;
            r.width = dims.width;
            r.settings.width_choice = WidthChoice::Fixed(dims.width);
            routes.push(r);
        }
        let centre = midpoint(routes[0].head, routes[1].head);
        let multi = MultiRoute::new(routes, vec![0, 0], centre).map_err(|e| e.0)?;
        let limits = pair_limits(b, nets, layer, centre);
        Ok(PairRoute {
            snap,
            multi,
            pads,
            nets,
            dims,
            phase: Phase::Open,
            uncoupled: [0.0; 2],
            dir: None,
            dim_override: PairOverride::default(),
            limits,
            unit_tracks: Vec::new(),
            history: Vec::new(),
            settings,
            rev: next_route_rev(),
        })
    }

    /// Route against the board of `snap` from now on: it may have changed since the pair was
    /// started or last stepped. The pair laid so far is kept.
    pub fn rebase(&mut self, snap: &Snapshot) {
        if !Arc::ptr_eq(&self.snap.board, &snap.board) {
            self.snap = indexed(&Arc::new(snap.clone()));
            self.attach_snapshot();
            self.refresh_limits();
        }
    }

    /// Give the member sessions that hold another board the pair's one.
    fn attach_snapshot(&mut self) {
        let snap = self.snap.clone();
        for r in self.multi.routes_mut() {
            if !r.snapshot().is_some_and(|s| Arc::ptr_eq(&s.board, &snap.board)) {
                r.set_snapshot(snap.clone());
            }
        }
    }

    /// Revision of the session, as [`Route::rev`]: a new value after every accepted step, undo
    /// or change of settings.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The new track segments [`PairRoute::to`] would lay to reach `to`, both legs, leaving the
    /// session as it is; or the blocker and the furthest legal point.
    pub fn preview(&self, to: Point) -> Result<Vec<Track>, (Blocker, Point)> {
        self.preview_step(|p| p.to(to))
    }

    /// As [`PairRoute::preview`], for [`PairRoute::to_pads`].
    pub fn preview_to_pads(&self, pad: &str) -> Result<Vec<Track>, (Blocker, Point)> {
        self.preview_step(|p| p.to_pads(pad))
    }

    fn preview_step(&self, step: impl FnOnce(&mut PairRoute) -> Outcome) -> Result<Vec<Track>, (Blocker, Point)> {
        let mut trial = self.clone();
        trial.history.clear();
        if let Outcome::Rejected { blocker, furthest } = step(&mut trial) {
            return Err((blocker, furthest));
        }
        let mut new = Vec::new();
        for (leg, before) in trial.routes().iter().zip(self.routes()) {
            let laid = |t: &&Track| !before.tracks.iter().any(|o| o.geom == t.geom && o.layer == t.layer);
            new.extend(leg.tracks.iter().filter(laid).cloned());
        }
        Ok(new)
    }

    /// The start pads, positive net first.
    pub fn pads(&self) -> &[String; 2] {
        &self.pads
    }

    /// The nets, positive first.
    pub fn nets(&self) -> [NetId; 2] {
        self.nets
    }

    /// The member sessions, positive first.
    pub fn routes(&self) -> &[Route] {
        self.multi.routes()
    }

    /// What the legs' layer changes reported about return paths since the last call.
    pub fn take_step_notes(&mut self) -> Vec<String> {
        self.multi.routes_mut().iter_mut().flat_map(Route::take_step_notes).collect()
    }

    /// The pair values of the active layer.
    pub fn dims(&self) -> PairDims {
        self.dims
    }

    /// Head of the pair's centre line.
    pub fn head(&self) -> Point {
        self.multi.head()
    }

    /// The active copper layer.
    pub fn layer(&self) -> LayerId {
        self.multi.layer()
    }

    /// Uncoupled length of each leg so far, positive first.
    pub fn uncoupled(&self) -> [Nm; 2] {
        self.uncoupled.map(|v| v.round() as Nm)
    }

    /// Number of steps that can be undone.
    pub fn pending_len(&self) -> usize {
        self.history.len()
    }

    /// Whether the pair has reached its target pads.
    pub fn is_finished(&self) -> bool {
        self.phase == Phase::Finished
    }

    /// Take the user's current routing settings (conflict mode, corner style, posture, via size)
    /// for the following steps. The width comes from the pair rule, or from
    /// [`PairRoute::set_override`].
    pub fn set_settings(&mut self, settings: RouteSettings) {
        if self.settings != settings {
            self.rev = next_route_rev();
        }
        let member = member_settings(&settings, self.dims.width);
        for r in self.multi.routes_mut() {
            r.settings = member.clone();
        }
        self.settings = settings;
    }

    /// Give both legs `width`, with the settings of a member session.
    pub(crate) fn set_leg_width(&mut self, width: Nm) {
        let member = member_settings(&self.settings, width);
        for r in self.multi.routes_mut() {
            r.width = width;
            r.settings = member.clone();
        }
    }

    fn base(&self) -> (&Board, &CopperIndex) {
        (&self.snap.board, self.snap.index().expect("index attached by indexed"))
    }

    /// The board with the shoves of this route applied, when there are any.
    pub(crate) fn current(&self) -> Option<Arc<(Board, CopperIndex)>> {
        let (b, _) = self.base();
        self.multi.effective_board(b)
    }

    fn mode(&self) -> ConflictMode {
        self.settings.conflict_mode
    }

    fn save(&self) -> Saved {
        Saved { multi: self.multi.clone(), dims: self.dims, phase: self.phase, uncoupled: self.uncoupled, dir: self.dir, unit_tracks: self.unit_tracks.len() }
    }

    /// Keep the successful attempt `trial` as one step.
    fn accept(&mut self, mut trial: PairRoute) {
        trial.history.push(Arc::new(self.save()));
        trial.rev = next_route_rev();
        trial.refresh_limits();
        *self = trial;
    }

    /// Undo the last `n` steps.
    pub fn undo(&mut self, n: usize) -> usize {
        let mut done = 0;
        while done < n {
            let Some(s) = self.history.pop() else { break };
            let s = Arc::unwrap_or_clone(s);
            self.multi = s.multi;
            self.dims = s.dims;
            self.phase = s.phase;
            self.uncoupled = s.uncoupled;
            self.dir = s.dir;
            self.unit_tracks.truncate(s.unit_tracks);
            done += 1;
        }
        // The restored sessions carry the settings and the board of their time.
        self.set_settings(self.settings.clone());
        self.attach_snapshot();
        if done > 0 {
            self.refresh_limits();
            self.rev = next_route_rev();
        }
        done
    }

    /// The operations of one commit: both legs' tracks and vias and any shoves.
    pub fn commit_ops(&self) -> Vec<Op> {
        let mut ops = self.multi.commit_ops();
        ops.retain(|op| !matches!(op, Op::AddTrack(Track { geom: TrackGeom::Segment { a, b }, .. }) if a == b));
        ops
    }

    fn outcome(&self, reached_pad: Option<String>) -> Outcome {
        Outcome::Accepted { head: self.head(), reached_pad }
    }

    fn rejected(&self, blocker: Blocker) -> Outcome {
        Outcome::Rejected { blocker, furthest: self.head() }
    }

    fn refusal(&self, f: Option<Fail>) -> Outcome {
        let at = self.head();
        self.rejected(match f {
            Some(Fail::Coupled(b)) | Some(Fail::Breakout(b)) => b,
            Some(Fail::Uncoupled(actual, limit)) => blocker(
                format!("uncoupled length {} mm exceeds the differential pair rule's limit of {} mm", mm(actual), mm(limit)),
                at,
            ),
            Some(Fail::Geometry(why)) => blocker(why, at),
            None => blocker("the pair cannot be routed in that direction", at),
        })
    }

    /// Extend the pair so that its centre line reaches `to`.
    pub fn to(&mut self, to: Point) -> Outcome {
        match self.phase {
            Phase::Finished => self.rejected(blocker("the pair has reached its target pads: commit the route", self.head())),
            Phase::Coupled if to.dist(self.head()) < 2.0 => self.outcome(None),
            Phase::Coupled => {
                let mut trial = self.clone();
                match trial.retune_towards(to).and_then(|()| trial.run_centre(to, None)) {
                    Ok(()) => {
                        if trial.head() != self.head() {
                            self.accept(trial);
                        }
                        self.outcome(None)
                    }
                    Err(f) => self.refusal(Some(f)),
                }
            }
            Phase::Open => match self.retuned().and_then(|p| p.open_to(to, None, None)) {
                Ok(trial) => {
                    self.accept(trial);
                    self.outcome(None)
                }
                Err(f) => self.refusal(Some(f)),
            },
        }
    }

    /// A copy that has taken up the values set for the route, to try the next step on.
    fn retuned(&self) -> Result<PairRoute, Fail> {
        let mut trial = self.clone();
        trial.retune()?;
        Ok(trial)
    }

    /// Break out from the two separate leg ends and run the coupled pair to `to`, arriving in
    /// direction `arrive` and with the lane offsets `lanes` when given.
    fn open_to(&self, to: Point, arrive: Option<F>, lanes: Option<[Nm; 2]>) -> Result<PairRoute, Fail> {
        let heads = [self.routes()[0].head, self.routes()[1].head];
        let sep = self.dims.width + self.dims.gap;
        let half = (sep + 1) / 2;
        let m = midpoint(heads[0], heads[1]);
        let mut best = None;
        'search: for dir in directions(heads, to, self.dir) {
            // Each leg takes the lane on its own side; try both when neither is on a side.
            let n = (-dir.1, dir.0);
            let lat = dot(fp(heads[0]), n) - dot(fp(heads[1]), n);
            let sides: &[[Nm; 2]] = if lat > 1000.0 {
                &[[half, -half]]
            } else if lat < -1000.0 {
                &[[-half, half]]
            } else {
                &[[half, -half], [-half, half]]
            };
            for &offs in sides {
                if lanes.is_some_and(|l| l != offs) {
                    continue;
                }
                for lead in [0, sep, 2 * sep, 4 * sep] {
                    for diagonal_first in [true, false] {
                        let bo = breakout_geometry(heads, dir, offs, sep, lead, diagonal_first);
                        let ahead = dot((to.x as f64 - bo.gather.x as f64, to.y as f64 - bo.gather.y as f64), dir);
                        if ahead < -100.0 {
                            let need = dot((bo.gather.x as f64 - m.x as f64, bo.gather.y as f64 - m.y as f64), dir);
                            keep(&mut best, Fail::Geometry(format!("the point is too close: the breakout needs {} mm along the pair", mm(need as Nm))));
                            continue;
                        }
                        let mut trial = self.clone();
                        if let Err(f) = trial.add_uncoupled(bo.lengths) {
                            keep(&mut best, f);
                            continue;
                        }
                        if let Err(b) = trial.lay(&bo.paths, None) {
                            keep(&mut best, Fail::Breakout(b));
                            continue;
                        }
                        trial.multi.set_offsets(offs.to_vec()).expect("two members");
                        trial.multi.place(bo.gather, Some(dir));
                        trial.dir = Some(dir);
                        trial.phase = Phase::Coupled;
                        match trial.run_centre(to, arrive) {
                            Ok(()) => return Ok(trial),
                            // A breakout that fits settles the direction: a blocked run beyond
                            // it is reported, not avoided by leaving the pads another way.
                            Err(f @ Fail::Coupled(_)) => {
                                keep(&mut best, f);
                                break 'search;
                            }
                            Err(f) => keep(&mut best, f),
                        }
                    }
                }
            }
        }
        Err(best.unwrap_or_else(|| Fail::Geometry("the point is on the start of the pair".into())))
    }

    pub(crate) fn add_uncoupled(&mut self, lengths: [f64; 2]) -> Result<(), Fail> {
        for (total, l) in self.uncoupled.iter_mut().zip(lengths) {
            *total += l;
        }
        match self.dims.uncoupled {
            Some(limit) => {
                let worst = self.uncoupled[0].max(self.uncoupled[1]).round() as Nm;
                if worst > limit { Err(Fail::Uncoupled(worst, limit)) } else { Ok(()) }
            }
            None => Ok(()),
        }
    }

    /// Candidate centre-line paths from the head to `to`, without turns sharper than 90 degrees.
    fn centre_paths(&self, to: Point) -> Vec<Vec<Point>> {
        let from = self.head();
        let style = match self.settings.corner_style {
            CornerStyle::AnyAngle => CornerStyle::AnyAngle,
            CornerStyle::Ortho90 | CornerStyle::Arc90 => CornerStyle::Ortho90,
            CornerStyle::Deg45 | CornerStyle::Arc45 => CornerStyle::Deg45,
        };
        let postures = match self.settings.posture {
            Posture::Auto => [Posture::DiagonalFirst, Posture::StraightFirst],
            p => [p, p.flipped()],
        };
        let mut paths: Vec<Vec<Point>> = Vec::new();
        for posture in postures {
            let path = simplify(std::iter::once(from).chain(plan_waypoints(from, to, style, posture)).chain([to]).collect());
            let path = path[1..].to_vec();
            if !path.is_empty() && !paths.contains(&path) {
                paths.push(path);
            }
        }
        if let (Posture::Auto, Some(d)) = (self.settings.posture, self.dir) {
            paths.sort_by(|a, c| {
                let score = |p: &Vec<Point>| unit(from, p[0]).map_or(1.0, |u| dot(u, d));
                score(c).total_cmp(&score(a))
            });
        }
        paths
    }

    /// Whether `path` turns by 90 degrees at most, and ends in direction `arrive`.
    fn turns_ok(&self, path: &[Point], arrive: Option<F>) -> bool {
        let (mut from, mut dir) = (self.head(), self.dir);
        for &p in path {
            let Some(d) = unit(from, p) else { continue };
            if dir.is_some_and(|prev| dot(prev, d) < -1e-3) {
                return false;
            }
            (from, dir) = (p, Some(d));
        }
        match arrive {
            Some(a) => dir.is_some_and(|d| dot(d, a) > 0.999),
            None => true,
        }
    }

    /// Run the coupled pair to `to` (walking round or shoving as the conflict mode says).
    fn run_centre(&mut self, to: Point, arrive: Option<F>) -> Result<(), Fail> {
        if to.dist(self.head()) < 2.0 {
            return if self.turns_ok(&[], arrive) { Ok(()) } else { Err(Fail::Geometry("the pair cannot arrive in that direction".into())) };
        }
        match self.mode() {
            ConflictMode::Walkaround => self.walk(to, arrive),
            ConflictMode::HugAndPush => {
                let mut walked = self.clone();
                if walked.walk(to, arrive).is_ok() {
                    *self = walked;
                    return Ok(());
                }
                self.straight(to, arrive, ConflictMode::Shove)
            }
            m => self.straight(to, arrive, m),
        }
    }

    /// The planned 45 degree (or posture-chosen) path to `to`.
    fn straight(&mut self, to: Point, arrive: Option<F>, mode: ConflictMode) -> Result<(), Fail> {
        let mut best = None;
        for path in self.centre_paths(to) {
            if !self.turns_ok(&path, arrive) {
                keep(&mut best, Fail::Geometry("the pair cannot turn back on itself".into()));
                continue;
            }
            let mut trial = self.clone();
            match trial.run_path(&path, mode) {
                Ok(()) => {
                    *self = trial;
                    return Ok(());
                }
                Err(b) => keep(&mut best, Fail::Coupled(b)),
            }
        }
        Err(best.unwrap_or_else(|| Fail::Geometry("the pair cannot reach that point".into())))
    }

    /// Lay both legs along the centre-line points of `path`.
    fn run_path(&mut self, path: &[Point], mode: ConflictMode) -> Result<(), Blocker> {
        self.multi.set_conflict_mode(mode);
        // The mitre of the first step moves the end of the track before it: check from there.
        let before: [usize; 2] = std::array::from_fn(|i| self.multi.routes()[i].tracks.len().saturating_sub(1));
        let snap = self.snap.clone();
        let idx = snap.index().expect("index attached by indexed");
        for &p in path {
            let from = self.head();
            if let Outcome::Rejected { blocker, .. } = self.multi.to(&snap.board, idx, p) {
                return Err(blocker);
            }
            if let Some(d) = unit(from, p) {
                self.dir = Some(d);
            }
        }
        let cur = self.current();
        let b: &Board = cur.as_ref().map_or(&snap.board, |c| &c.0);
        let (a, c) = (&self.multi.routes()[0], &self.multi.routes()[1]);
        if let Some(blk) = legs_conflict(b, a, c) {
            return Err(blk);
        }
        let on_path = |t: &&Track| !self.unit_tracks.contains(&t.uuid);
        // A push only clears copper: rule areas and the board edge still stop the pair.
        if mode == ConflictMode::Shove {
            let idx: &CopperIndex = cur.as_ref().map_or(idx, |c| &c.1);
            for (r, &from) in [a, c].into_iter().zip(&before) {
                for t in r.tracks[from..].iter().filter(on_path) {
                    let (p, q) = t.endpoints();
                    if let Some(blk) = r.check(b, idx, &Prim::cap(p, q, t.width / 2), &[t.layer]) {
                        return Err(blk);
                    }
                }
            }
        }
        // A corner too tight for the lanes makes a leg double back on itself.
        for r in [a, c] {
            let path: Vec<&Track> = r.tracks.iter().filter(on_path).collect();
            for w in path.windows(2) {
                let (p, q) = (w[0].endpoints(), w[1].endpoints());
                if w[0].layer == w[1].layer
                    && p.1 == q.0
                    && let (Some(d1), Some(d2)) = (unit(p.0, p.1), unit(q.0, q.1))
                    && dot(d1, d2) < -0.5
                {
                    return Err(blocker("the pair turns too sharply here", p.1));
                }
            }
        }
        Ok(())
    }

    /// Walk the centre line round obstacles, as wide as the pair, moving nothing.
    fn walk(&mut self, to: Point, arrive: Option<F>) -> Result<(), Fail> {
        let sep = self.dims.width + self.dims.gap;
        // The planned path first: walking is only needed when it is blocked.
        let mut best = match self.straight(to, arrive, ConflictMode::Reject) {
            Ok(()) => return Ok(()),
            Err(f) => Some(f),
        };
        let cur = self.current();
        let (b, idx): (&Board, &CopperIndex) = match &cur {
            Some(c) => (&c.0, &c.1),
            None => self.base(),
        };
        let leg = self.routes().iter().max_by_key(|r| r.clearance).expect("two members");
        let mut settings = self.settings.clone();
        settings.corner_style = CornerStyle::Deg45;
        let mut walks = Vec::new();
        // A wider envelope leaves room for the outer leg of a mitred corner.
        for envelope in [sep + self.dims.width, 2 * sep + self.dims.width] {
            let pending = crate::walk::Pending { net: leg.net, layer: self.layer(), width: envelope, tracks: &[], vias: &[], opts: &leg.opts };
            let walked = crate::walk::around_board(b, idx, &pending, self.head(), to, &settings);
            if walked.reached {
                walks.push(walked.tracks.iter().map(|t| t.endpoints().1).collect::<Vec<_>>());
            } else if let Some(blk) = walked.blocker {
                keep(&mut best, Fail::Coupled(blk));
            }
        }
        for path in walks {
            let mut trial = self.clone();
            match trial.follow(&path) {
                Ok(()) if trial.turns_ok(&[], arrive) => {
                    *self = trial;
                    return Ok(());
                }
                Ok(()) => keep(&mut best, Fail::Geometry("the pair cannot arrive in that direction".into())),
                Err(blk) => keep(&mut best, Fail::Coupled(blk)),
            }
        }
        Err(best.unwrap_or_else(|| Fail::Geometry("no way round".into())))
    }

    /// Follow walked centre-line points, in 45 degree runs where those are legal.
    fn follow(&mut self, path: &[Point]) -> Result<(), Blocker> {
        for &p in path {
            let mut first = None;
            let mut done = false;
            let mut candidates = self.centre_paths(p);
            candidates.push(vec![p]);
            for c in candidates {
                if !self.turns_ok(&c, None) {
                    continue;
                }
                let mut trial = self.clone();
                match trial.run_path(&c, ConflictMode::Reject) {
                    Ok(()) => {
                        *self = trial;
                        done = true;
                        break;
                    }
                    Err(blk) => first = first.or(Some(blk)),
                }
            }
            if !done {
                return Err(first.unwrap_or_else(|| blocker("the pair cannot turn back on itself", self.head())));
            }
        }
        Ok(())
    }

    /// Add the uncoupled segments `paths` (each starting at its leg's head), and check the legs
    /// could take a via to `via` at their ends. In shove mode other copper is pushed aside.
    pub(crate) fn lay(&mut self, paths: &[Vec<Point>; 2], via: Option<LayerId>) -> Result<(), Blocker> {
        let snap = self.snap.clone();
        let base_idx = snap.index().expect("index attached by indexed");
        let layer = self.layer();
        let cur = self.current();
        let (b, idx): (&Board, &CopperIndex) = match &cur {
            Some(c) => (&c.0, &c.1),
            None => (&snap.board, base_idx),
        };
        let mode = self.mode();
        let mut movers: [Vec<Track>; 2] = Default::default();
        let mut mover_vias: [Vec<Via>; 2] = Default::default();
        let mut first = None;
        for (i, r) in self.multi.routes().iter().enumerate() {
            for w in paths[i].windows(2) {
                let prim = Prim::cap(w[0], w[1], r.width / 2);
                if first.is_none() {
                    first = r.check(b, idx, &prim, &[layer]);
                }
                movers[i].push(segment(r.net, r.width, layer, w[0], w[1]));
            }
            if let Some(to) = via {
                let at = *paths[i].last().expect("a path has its start");
                let mut pad = crate::via::via_for_board_with_kind(b, r.net, layer, to, at, self.settings.via_kind).map_err(|e| blocker(e.0, at))?;
                if let ViaChoice::Fixed { size, drill } = self.settings.via_choice {
                    (pad.size, pad.drill) = (size, drill);
                }
                for l in pad.span_layers(&b.copper_stack()) {
                    if first.is_none() {
                        first = r.check_item(b, idx, &Prim::cap(at, at, pad.size / 2), &[l], true);
                    }
                }
                mover_vias[i].push(pad.to_via(at, r.net, new_uuid()));
            }
        }
        let (a, c) = (&self.multi.routes()[0], &self.multi.routes()[1]);
        let legs = |i: usize, r: &Route| {
            let mut t = r.tracks.clone();
            t.extend(movers[i].iter().cloned());
            let mut v = r.vias.clone();
            v.extend(mover_vias[i].iter().cloned());
            (t, v)
        };
        let ((ta, va), (tc, vc)) = (legs(0, a), legs(1, c));
        if let Some(blk) = leg_conflict(b, &ta, &va, &tc, &vc).or_else(|| void_conflict(b, [&a.zones, &c.zones], [&ta, &tc], [&va, &vc])) {
            return Err(blk);
        }
        let shove = matches!(mode, ConflictMode::Shove | ConflictMode::HugAndPush);
        if let Some(blk) = first {
            if shove {
                let fixed_tracks: Vec<Track> = a.tracks.iter().chain(&c.tracks).cloned().collect();
                let fixed_vias: Vec<Via> = a.vias.iter().chain(&c.vias).cloned().collect();
                let pushed = crate::shove::push_set(
                    b,
                    &fixed_tracks,
                    &fixed_vias,
                    &movers.concat(),
                    &mover_vias.concat(),
                    crate::shove::ShoveOptions { max_lines: 12, shove_vias: self.settings.shove_vias },
                )
                .map_err(|why| Blocker { what: why, ..blk })?;
                self.multi.push_shove(pushed);
            } else if mode != ConflictMode::Ignore {
                return Err(blk);
            }
        }
        let cur = self.current();
        let (b, idx): (&Board, &CopperIndex) = match &cur {
            Some(c) => (&c.0, &c.1),
            None => (&snap.board, base_idx),
        };
        // A push only clears copper: rule areas and the board edge still stop the pair.
        if shove {
            for (i, r) in self.multi.routes().iter().enumerate() {
                let tracks = movers[i].iter().map(|t| (Prim::cap(t.endpoints().0, t.endpoints().1, t.width / 2), vec![t.layer], false));
                let stack = b.copper_stack();
                let vias = mover_vias[i].iter().map(|v| (Prim::cap(v.pos, v.pos, v.size / 2), crate::via::span_layers_of(&stack, v.layers), true));
                if let Some(blk) = tracks.chain(vias).find_map(|(prim, layers, via)| r.check_item(b, idx, &prim, &layers, via)) {
                    return Err(blk);
                }
            }
        }
        for (i, r) in self.multi.routes_mut().iter_mut().enumerate() {
            let saved = r.settings.conflict_mode;
            r.settings.conflict_mode = ConflictMode::Ignore;
            let rejected = paths[i].iter().skip(1).find_map(|&p| match r.to(b, idx, p) {
                Outcome::Rejected { blocker, .. } => Some(blocker),
                Outcome::Accepted { .. } => None,
            });
            r.settings.conflict_mode = saved;
            if let Some(blk) = rejected {
                return Err(blk);
            }
        }
        Ok(())
    }

    /// Place a coupled via pair at the pair rule's via gap and continue on `layer`.
    pub fn via(&mut self, layer: LayerId) -> Outcome {
        self.change_layer(layer, None)
    }

    /// Place the via-pair structure `name` as one unit, turned to the pair's direction, and
    /// continue on `layer`. The whole structure is refused when any part of it breaks a rule.
    pub fn via_structure(&mut self, layer: LayerId, name: &str) -> Outcome {
        self.change_layer(layer, Some(name))
    }

    fn change_layer(&mut self, layer: LayerId, structure: Option<&str>) -> Outcome {
        match self.phase {
            Phase::Finished => return self.rejected(blocker("the pair has reached its target pads: commit the route", self.head())),
            Phase::Open => return self.rejected(blocker("route the pair to a point before placing its vias", self.head())),
            Phase::Coupled => {}
        }
        let mut trial = self.clone();
        match trial.place_vias(layer, structure) {
            Ok(()) => {
                self.accept(trial);
                self.outcome(None)
            }
            Err(f) => self.refusal(Some(f)),
        }
    }

    fn place_vias(&mut self, to: LayerId, structure: Option<&str>) -> Result<(), Fail> {
        self.retune()?;
        let dir = self.dir.expect("a coupled pair has a direction");
        let n = (-dir.1, dir.0);
        let centre = self.head();
        let snap = self.snap.clone();
        let cur = self.current();
        let b: &Board = cur.as_ref().map_or(&snap.board, |c| &c.0);
        if !b.copper_layers().contains(to) || to == self.layer() {
            return Err(Fail::Geometry(format!("cannot place a via pair from {} to {to}", self.layer())));
        }
        let next = self.dims_on(b, to, centre).map_err(Fail::Geometry)?;
        let offs: [Nm; 2] = [self.multi.offsets()[0], self.multi.offsets()[1]];
        let unit = match structure {
            Some(name) => Some(PairUnit::new(b, name, self.layer(), to, dir, offs).map_err(Fail::Geometry)?),
            None => None,
        };
        // Where the legs' vias sit across the pair.
        let lanes: [Nm; 2] = match &unit {
            Some(u) => u.lanes(),
            None => {
                // The via of each leg as the rules that apply at the head make it.
                let mut sizes = [0; 2];
                for (size, r) in sizes.iter_mut().zip(self.routes()) {
                    let pad = crate::via::via_for_board_with_kind(b, r.net, r.layer, to, centre, self.settings.via_kind).map_err(|e| Fail::Geometry(e.0))?;
                    *size = match self.settings.via_choice {
                        ViaChoice::Fixed { size, .. } => size,
                        ViaChoice::Rule => pad.size,
                    };
                }
                let size = (sizes[0] + sizes[1] + 1) / 2;
                let half_apart = (size + next.via_gap + 1) / 2;
                offs.map(|o| o.signum() * half_apart)
            }
        };
        let shift: [f64; 2] = std::array::from_fn(|i| (lanes[i] - offs[i]) as f64);
        let run = shift[0].abs().max(shift[1].abs());
        let via_centre = pt((centre.x as f64 + dir.0 * run, centre.y as f64 + dir.1 * run));
        let ends: [Point; 2] = match &unit {
            Some(u) => u.signal_positions(via_centre),
            None => std::array::from_fn(|i| pt((via_centre.x as f64 + n.0 * lanes[i] as f64, via_centre.y as f64 + n.1 * lanes[i] as f64))),
        };
        let paths: [Vec<Point>; 2] = std::array::from_fn(|i| {
            let h = self.routes()[i].head;
            let s = shift[i].abs();
            simplify(vec![h, pt((h.x as f64 + dir.0 * s + n.0 * shift[i], h.y as f64 + dir.1 * s + n.1 * shift[i])), ends[i]])
        });
        self.add_uncoupled(std::array::from_fn(|i| shift[i].abs() * std::f64::consts::SQRT_2 + run - shift[i].abs()))?;
        // A structure brings its own vias, checked as a whole below.
        self.lay(&paths, unit.is_none().then_some(to)).map_err(Fail::Breakout)?;
        let idx = snap.index().expect("index attached by indexed");
        match &unit {
            None => {
                if let Outcome::Rejected { blocker, .. } = self.multi.via(&snap.board, idx, to) {
                    return Err(Fail::Breakout(blocker));
                }
            }
            Some(u) => {
                let cur = self.current();
                let (b, idx): (&Board, &CopperIndex) = cur.as_ref().map_or((&snap.board, idx), |c| (&c.0, &c.1));
                let tracks = u.place(b, idx, self.multi.routes_mut(), via_centre, to).map_err(Fail::Breakout)?;
                self.unit_tracks.extend(tracks);
                self.multi.push_layer_step(to);
            }
        }
        let cur = self.current();
        let b: &Board = cur.as_ref().map_or(&snap.board, |c| &c.0);
        let (a, c) = (&self.multi.routes()[0], &self.multi.routes()[1]);
        if let Some(blk) = legs_conflict(b, a, c) {
            return Err(Fail::Breakout(blk));
        }
        self.dims = next;
        self.set_leg_width(next.width);
        self.multi.place(via_centre, None);
        self.phase = Phase::Open;
        Ok(())
    }

    /// Run the pair into `pad`, a pad of either net of the pair, and its partner.
    pub fn to_pads(&mut self, pad: &str) -> Outcome {
        match self.phase {
            Phase::Finished => return self.rejected(blocker("the pair has reached its target pads: commit the route", self.head())),
            Phase::Open | Phase::Coupled => {}
        }
        match self.retuned().and_then(|p| p.finish_at(pad)) {
            Ok((trial, reached)) => {
                self.accept(trial);
                self.outcome(Some(reached))
            }
            Err(f) => self.refusal(Some(f)),
        }
    }

    fn finish_at(&self, pad: &str) -> Result<(PairRoute, String), Fail> {
        let b = &self.snap.board;
        let head = self.head();
        let target = b
            .find_pads(pad)
            .into_iter()
            .min_by_key(|&(f, p)| b.footprints[f].pads[p].pos.dist(head) as i64)
            .or_else(|| b.find_pad(pad))
            .ok_or_else(|| Fail::Geometry(format!("no pad '{pad}'")))?;
        let net = b.footprints[target.0].pads[target.1].net;
        let Some(leg) = self.nets.iter().position(|&n| n == net) else {
            return Err(Fail::Geometry(format!("pad {pad} is not on the pair {} / {}", b.net_name(self.nets[0]), b.net_name(self.nets[1]))));
        };
        let start = b.find_pad(&self.pads[leg]).ok_or_else(|| Fail::Geometry(format!("start pad {} is no longer on the board", self.pads[leg])))?;
        let other = self.nets[1 - leg];
        let partner = partner_pad(b, target, other)
            .filter(|&p| Some(p) != b.find_pad(&self.pads[1 - leg]))
            .ok_or_else(|| Fail::Geometry(format!("net {} has no pad to pair with {pad}", b.net_name(other))))?;
        if target == start {
            return Err(Fail::Geometry(format!("pad {pad} is where the pair starts")));
        }
        let both = if leg == 0 { [target, partner] } else { [partner, target] };
        for p in both {
            let layers = b.footprints[p.0].pads[p.1].layers;
            if !layers.contains(self.layer()) {
                return Err(Fail::Geometry(format!("pad {} is not on {}: place a via pair first", pad_spec(b, p), self.layer())));
            }
        }
        let heads = both.map(|(f, p)| b.footprints[f].pads[p].pos);
        let reached = format!("{} and {}", pad_spec(b, both[0]), pad_spec(b, both[1]));
        let sep = self.dims.width + self.dims.gap;
        let half = (sep + 1) / 2;
        let from = match self.phase {
            Phase::Open => midpoint(self.routes()[0].head, self.routes()[1].head),
            _ => head,
        };
        let mut best = None;
        for away in directions(heads, from, self.dir.map(|d| (-d.0, -d.1))) {
            let arrive = (-away.0, -away.1);
            // The lanes seen from the target pads: a leg's own side of the pair axis.
            let n = (-away.1, away.0);
            let lat = dot(fp(heads[0]), n) - dot(fp(heads[1]), n);
            let lanes: [Nm; 2] = if self.phase == Phase::Coupled {
                [-self.multi.offsets()[0], -self.multi.offsets()[1]]
            } else if lat >= 0.0 {
                [half, -half]
            } else {
                [-half, half]
            };
            for lead in [0, sep, 2 * sep, 4 * sep] {
                for diagonal_first in [true, false] {
                    let bo = breakout_geometry(heads, away, lanes, sep, lead, diagonal_first);
                    let trial = match self.phase {
                        Phase::Open => self.open_to(bo.gather, Some(arrive), Some(lanes.map(|v| -v))),
                        _ => {
                            // Arrive along the fan-in: straight there, else over a lead-in point.
                            let mut t = self.clone();
                            match t.run_centre(bo.gather, Some(arrive)) {
                                Ok(()) => Ok(t),
                                Err(first) => {
                                    let lead_in = pt((bo.gather.x as f64 + away.0 * sep as f64, bo.gather.y as f64 + away.1 * sep as f64));
                                    let mut t = self.clone();
                                    t.run_centre(lead_in, None).and_then(|()| t.run_centre(bo.gather, Some(arrive))).map(|()| t).map_err(|second| {
                                        if second.rank() > first.rank() { second } else { first }
                                    })
                                }
                            }
                        }
                    };
                    let mut trial = match trial {
                        Ok(t) => t,
                        Err(f) => {
                            keep(&mut best, f);
                            continue;
                        }
                    };
                    let into: [Vec<Point>; 2] = std::array::from_fn(|i| {
                        let mut p: Vec<Point> = bo.paths[i].iter().rev().copied().collect();
                        p[0] = trial.routes()[i].head;
                        p
                    });
                    if let Err(f) = trial.add_uncoupled(bo.lengths) {
                        keep(&mut best, f);
                        continue;
                    }
                    if (0..2).any(|i| trial.routes()[i].head.dist(bo.paths[i][bo.paths[i].len() - 1]) > 1000.0) {
                        keep(&mut best, Fail::Geometry(format!("pads {reached} are in the opposite order across the pair")));
                        continue;
                    }
                    match trial.lay(&into, None) {
                        Ok(()) => {
                            trial.phase = Phase::Finished;
                            trial.multi.place(midpoint(heads[0], heads[1]), Some(arrive));
                            return Ok((trial, reached));
                        }
                        Err(blk) => keep(&mut best, Fail::Breakout(blk)),
                    }
                }
            }
        }
        Err(best.unwrap_or_else(|| Fail::Geometry(format!("the pair cannot reach pads {reached}"))))
    }
}

/// Settings of the two member sessions: they lay exactly the segments the pair gives them.
fn member_settings(user: &RouteSettings, width: Nm) -> RouteSettings {
    let mut s = user.clone();
    // The optimiser and neck-down reshape one track at a time and would break the coupling.
    s.optimiser_effort = OptimiserEffort::Off;
    s.neck_down = false;
    s.corner_style = CornerStyle::AnyAngle;
    s.width_choice = WidthChoice::Fixed(width);
    if matches!(s.conflict_mode, ConflictMode::Walkaround | ConflictMode::HugAndPush | ConflictMode::Stop) {
        s.conflict_mode = ConflictMode::Reject;
    }
    s
}

/// The pad of `net` to route with `pad`: the nearest, in the same footprint when it has one.
fn partner_pad(b: &Board, pad: (usize, usize), net: NetId) -> Option<(usize, usize)> {
    let at = b.footprints[pad.0].pads[pad.1].pos;
    b.footprints
        .iter()
        .enumerate()
        .flat_map(|(fi, f)| f.pads.iter().enumerate().filter(|(_, p)| p.net == net).map(move |(pi, p)| (fi != pad.0, p.pos.dist(at) as i64, fi, pi)))
        .min()
        .map(|(_, _, fi, pi)| (fi, pi))
}

/// The `REF.NUMBER` (or `REF.NUMBER/K`) name of pad `(footprint, pad)`.
pub fn pad_spec(b: &Board, (fi, pi): (usize, usize)) -> String {
    let f = &b.footprints[fi];
    let spec = format!("{}.{}", f.reference, f.pads[pi].number);
    match b.find_pads(&spec).iter().position(|&x| x == (fi, pi)) {
        Some(k) if k > 0 => format!("{spec}/{}", k + 1),
        _ => spec,
    }
}
