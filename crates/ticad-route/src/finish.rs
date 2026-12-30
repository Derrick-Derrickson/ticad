//! Finishing: route the connections that are still missing.
//!
//! Each unrouted connection (shortest first) is tried with the walkaround router. If there is no
//! free path, a rip-up search lets the path cross other nets' unlocked tracks and vias at a
//! cost; whatever it crosses is ripped up (with the stubs that are left dangling), the
//! connection is routed through the exact checker, and the ripped connections are re-routed.
//! The attempt is kept only if the board ends up with fewer unrouted connections, counted with
//! the zones refilled (a new track can cut a pour in two).

use crate::locked::is_protected;
use crate::auto::{self, AutoOptions, RipUp, Step};
use crate::scope::{self, Clusters, RouteScope, Targets};
use crate::{Route, Start};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_conn::RatsnestEdge;
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, CopperItem, ItemRef, Prim};
use ticad_model::*;
use ticad_rules::stored::{self, CornerStyle, StoredRule};

/// A request to stop a run, polled between connection searches and within them (REQ_RTE_157).
/// The default is never requested.
#[derive(Clone, Default)]
pub struct Cancel(Option<Arc<dyn Fn() -> bool + Send + Sync>>);

impl Cancel {
    /// `stop` answers whether the run is to stop.
    pub fn new(stop: impl Fn() -> bool + Send + Sync + 'static) -> Cancel {
        Cancel(Some(Arc::new(stop)))
    }

    pub fn requested(&self) -> bool {
        self.0.as_ref().is_some_and(|f| f())
    }
}

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "Cancel(..)" } else { "Cancel(never)" })
    }
}

/// What a stopped run says in its log, and a stopped search as its reason.
pub(crate) const STOPPED: &str = "stopped on request";

/// Where a run stands (REQ_RTE_156): reported before each connection is attempted and once at the
/// end.
pub struct Progress<'a> {
    /// Connections of the scope dealt with (routed or given up), of `total`. Never goes back.
    pub done: usize,
    /// Connections of the scope that were missing when the run started.
    pub total: usize,
    /// Unrouted connections of the whole board now.
    pub unrouted: usize,
    /// The board with everything routed so far: whole connections only.
    pub board: &'a Board,
    /// `board` differs from the one reported before.
    pub changed: bool,
}

#[derive(Clone, Debug)]
pub struct FinishOptions {
    /// Stop after this long.
    pub budget: Duration,
    /// Allow ripping up other nets.
    pub rip: bool,
    /// Path-length penalty (nm) per grid step through a rippable item's clearance area.
    pub rip_cost: f64,
    /// At most this many items ripped for one connection.
    pub max_ripped: usize,
    /// Copper layers tracks may use (None: the board's routing layers, i.e. not `power` planes).
    pub layers: Option<Vec<LayerId>>,
    /// Only these connections are attempted.
    pub scope: RouteScope,
    /// Let rip-up cross the copper of nets outside `scope` too.
    pub rip_outside: bool,
    /// Stop early, keeping the connections routed so far.
    pub cancel: Cancel,
}

impl Default for FinishOptions {
    fn default() -> Self {
        FinishOptions { budget: Duration::from_secs(120), rip: true, rip_cost: 400_000.0, max_ripped: 12, layers: None, scope: RouteScope::All, rip_outside: false, cancel: Cancel::default() }
    }
}

/// A zone's filled polygons, per layer.
pub type ZoneFill = Vec<(LayerId, Vec<Point>)>;

/// The edit finishing makes, and what happened.
#[derive(Debug, Default)]
pub struct Finished {
    pub removed_tracks: Vec<String>,
    pub removed_vias: Vec<String>,
    pub added_tracks: Vec<Track>,
    pub added_vias: Vec<Via>,
    /// Zones whose fill changed (uuid, new fills): finishing leaves the zones refilled.
    pub zone_fills: Vec<(String, ZoneFill)>,
    pub before: usize,
    pub after: usize,
    /// Connections routed directly / by ripping something up.
    pub routed: usize,
    pub routed_by_rip: usize,
    /// Connections in scope still missing at the end.
    pub failed: usize,
    /// One line per connection attempted.
    pub log: Vec<String>,
    /// About ten points of the run's progress, the last one its end, as (done, total, unrouted).
    /// They depend only on the run, not on who watched it.
    pub progress: Vec<(usize, usize, usize)>,
    /// The run was stopped by [`FinishOptions::cancel`] before it was through.
    pub cancelled: bool,
}

pub fn finish(b: &Board, o: &FinishOptions) -> Finished {
    finish_with(b, o, &mut |_| {})
}

/// [`finish`], reporting where it stands to `report`. The result does not depend on `report`.
pub fn finish_with(b: &Board, o: &FinishOptions, report: &mut dyn FnMut(&Progress<'_>)) -> Finished {
    let t0 = Instant::now();
    let mut work = b.clone();
    refill(&mut work);
    let before = unrouted(&work);
    let mut starved = ticad_drc::starved_thermals(&work).len();
    let mut done = Finished { before, ..Default::default() };
    // Connections already given up on (net + end points), so each is tried once per state.
    let mut tried: HashSet<(NetId, Point, Point)> = HashSet::new();
    let rules = stored::stored_rules(b);
    let targets = scope::resolve(&work, &o.scope, &rules).unwrap_or_else(|why| {
        done.log.push(why);
        Targets::Lines(Vec::new())
    });
    let total = targets.missing(&work, &rules).len();
    let mut settled = 0;
    let mut changed = false;
    loop {
        if o.cancel.requested() {
            done.cancelled = true;
            done.log.push(STOPPED.into());
            break;
        }
        if t0.elapsed() > o.budget {
            done.log.push("time budget used up".into());
            break;
        }
        let edges = targets.missing(&work, &rules);
        // A rip-up can open earlier failures again, so the count only ever goes up.
        let pending = edges.iter().filter(|e| !tried.contains(&key(e))).count();
        settled = settled.max(total.saturating_sub(pending));
        let open = unrouted(&work);
        sample(&mut done.progress, (settled, total, open), false);
        report(&Progress { done: settled, total, unrouted: open, board: &work, changed: std::mem::take(&mut changed) });
        let Some(e) = edges.into_iter().find(|e| !tried.contains(&key(e))) else { break };
        tried.insert(key(&e));
        let name = work.net_name(e.net).to_owned();
        if let Some(c) = stored::corner_style(&rules, &work, e.net).filter(|c| !octilinear(*c) && *c != CornerStyle::Rounded) {
            done.log.push(format!("[{name}] {} -> {}: corner style {} is not produced by the finishing router; routed octilinear", e.a, e.b, c.as_str()));
        }
        let idx = CopperIndex::build(&work);
        match route_edge(&work, &idx, &e, o, &rules) {
            Ok(mut r) => {
                let kept = apply_corner_style(&work, &idx, &mut r, &rules);
                if kept > 0 {
                    done.log.push(format!("[{name}] {} -> {}: {kept} rounded corner(s) kept sharp to keep clearance", e.a, e.b));
                }
                let was = unrouted(&work);
                let mut nb = work.clone();
                add_route(&mut nb, &r);
                refill(&mut nb);
                let now = unrouted(&nb);
                if now < was {
                    let starved_now = ticad_drc::starved_thermals(&nb).len();
                    if starved_now <= starved {
                        work = nb;
                        starved = starved_now;
                        changed = true;
                        done.routed += 1;
                        done.log.push(format!("[{name}] {} -> {}: routed", e.a, e.b));
                    } else {
                        done.log.push(format!("[{name}] {} -> {}: routed, but it starved a thermal ({starved} -> {starved_now}); undone", e.a, e.b));
                    }
                } else {
                    done.log.push(format!("[{name}] {} -> {}: routed, but it cut a zone ({was} -> {now} unrouted); undone", e.a, e.b));
                }
                continue;
            }
            // The search was cut short: it says nothing about the connection.
            Err(_) if o.cancel.requested() => continue,
            Err(why) if !o.rip => {
                done.log.push(format!("[{name}] {} -> {}: {why}", e.a, e.b));
                continue;
            }
            Err(_) => {}
        }
        let deadline = t0 + o.budget;
        match rip_and_route(&work, &idx, &e, o, &targets, &rules, 2, &HashSet::new(), deadline) {
            Ok((nb, note)) => {
                let starved_now = ticad_drc::starved_thermals(&nb).len();
                if starved_now <= starved {
                    work = nb;
                    starved = starved_now;
                    changed = true;
                    done.routed_by_rip += 1;
                    done.log.push(format!("[{name}] {} -> {}: {note}", e.a, e.b));
                    // The board changed shape: earlier failures may succeed now.
                    tried.clear();
                    tried.insert(key(&e));
                } else {
                    done.log.push(format!("[{name}] {} -> {}: {note}, but it starved a thermal ({starved} -> {starved_now}); undone", e.a, e.b));
                }
            }
            Err(_) if o.cancel.requested() => {}
            Err(why) => done.log.push(format!("[{name}] {} -> {}: {why}", e.a, e.b)),
        }
    }
    cleanup_vias(b, &mut work, |net| o.rip_outside || targets.holds_net(net));
    done.after = unrouted(&work);
    done.failed = targets.missing(&work, &rules).len();
    sample(&mut done.progress, (settled, total, done.after), true);
    report(&Progress { done: settled, total, unrouted: done.after, board: &work, changed: true });
    let (ot, ov): (HashSet<&str>, HashSet<&str>) = (b.tracks.iter().map(|t| t.uuid.as_str()).collect(), b.vias.iter().map(|v| v.uuid.as_str()).collect());
    let (nt, nv): (HashSet<&str>, HashSet<&str>) = (work.tracks.iter().map(|t| t.uuid.as_str()).collect(), work.vias.iter().map(|v| v.uuid.as_str()).collect());
    done.removed_tracks = b.tracks.iter().filter(|t| !nt.contains(t.uuid.as_str())).map(|t| t.uuid.clone()).collect();
    done.removed_vias = b.vias.iter().filter(|v| !nv.contains(v.uuid.as_str())).map(|v| v.uuid.clone()).collect();
    done.added_tracks = work.tracks.iter().filter(|t| !ot.contains(t.uuid.as_str())).cloned().collect();
    done.added_vias = work.vias.iter().filter(|v| !ov.contains(v.uuid.as_str())).cloned().collect();
    if done.routed + done.routed_by_rip > 0 {
        done.zone_fills = b.zones.iter().zip(&work.zones).filter(|(o, n)| n.keepout.is_none() && o.fills != n.fills).map(|(_, n)| (n.uuid.clone(), n.fills.to_vec())).collect();
    }
    done
}

/// Add `now` to the progress `points` if it is a tenth of the run past the last one, or if it is
/// the `last` and differs.
fn sample(points: &mut Vec<(usize, usize, usize)>, now: (usize, usize, usize), last: bool) {
    let step = now.1.div_ceil(10).max(1);
    let due = match points.last() {
        None => true,
        Some(p) => now.0 >= p.0 + step || (last && *p != now),
    };
    if due {
        points.push(now);
    }
}

/// Refill the zones (if there are any) so connectivity through pours is current.
fn refill(b: &mut Board) {
    if b.zones.iter().all(|z| z.keepout.is_some()) {
        return;
    }
    let (fills, _) = ticad_zone::fill_all(b);
    for (z, f) in b.zones.iter_mut().zip(fills) {
        if z.keepout.is_none() {
            z.fills = std::sync::Arc::new(f);
        }
    }
}

fn unrouted(b: &Board) -> usize {
    ticad_conn::ratsnest(b).len()
}

fn auto_opts(o: &FinishOptions) -> AutoOptions {
    AutoOptions { layers: o.layers.clone(), cancel: o.cancel.clone(), ..Default::default() }
}

/// The auto-router options for a connection of `net`: a net whose corner style is 90 degrees is
/// routed on the orthogonal directions only (REQ_RUL_143).
pub(crate) fn auto_opts_for(o: &FinishOptions, b: &Board, rules: &[StoredRule], net: NetId) -> AutoOptions {
    AutoOptions { orthogonal: stored::corner_style(rules, b, net) == Some(CornerStyle::Deg90), ..auto_opts(o) }
}

fn key(e: &RatsnestEdge) -> (NetId, Point, Point) {
    (e.net, e.a, e.b)
}

/// Connections in routing order: by routing priority (a lower number first; see
/// `ticad_rules::stored`, which states the convention), then shortest first. With no priority
/// rules this is shortest first.
pub(crate) fn order(edges: &mut Vec<RatsnestEdge>, b: &Board, rules: &[StoredRule]) {
    let mut keyed: Vec<(i64, RatsnestEdge)> = edges.drain(..).map(|e| (stored::routing_priority(rules, b, e.net).unwrap_or(i64::MAX), e)).collect();
    keyed.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.length.total_cmp(&y.1.length)));
    edges.extend(keyed.into_iter().map(|(_, e)| e));
}

/// The corner styles the finishing router produces: 45 degrees (the octilinear search), 90
/// degrees (the orthogonal search) and rounded (a fillet after the search, see `round_corners`).
/// Any-angle corners are stored for the engines that draw them.
fn octilinear(c: CornerStyle) -> bool {
    matches!(c, CornerStyle::Deg45 | CornerStyle::Deg90)
}

/// Fillet radius of a rounded corner (REQ_RUL_143), in nanometres.
const ROUND_RADIUS: f64 = 1_000_000.0;

/// Give a finished route `r` (planned against `idx`, the copper before `r`) the corner style of
/// its net. A rounded style replaces each corner by a fillet, unless the fillet's arc would come
/// within clearance of other copper; that corner stays sharp. Returns the number kept sharp.
/// Every route commit goes through here, so the plain and the rip-up paths agree.
fn apply_corner_style(b: &Board, idx: &CopperIndex, r: &mut Route, rules: &[StoredRule]) -> usize {
    if stored::corner_style(rules, b, r.net) != Some(CornerStyle::Rounded) {
        return 0;
    }
    let net = r.net;
    let (tracks, kept) = round_corners(std::mem::take(&mut r.tracks), ROUND_RADIUS, |arc| collisions(b, idx, net, std::slice::from_ref(arc), &[]).is_empty());
    r.tracks = tracks;
    kept
}

/// Replace each corner between two straight tracks of a route by a tangent arc of `radius`
/// (cut back to half of each segment, so neighbouring corners do not overlap). The arc is the
/// only new copper: it lies inside the bend, closer to the obstacles on that side than the sharp
/// corner was, so each arc is passed to `clear` and the corner is left sharp if it fails.
/// Returns the tracks and the number of corners left sharp.
fn round_corners(tracks: Vec<Track>, radius: f64, clear: impl Fn(&Track) -> bool) -> (Vec<Track>, usize) {
    let mut out: Vec<Track> = Vec::with_capacity(tracks.len());
    let mut kept = 0;
    for t in tracks {
        match out.last().and_then(|prev| fillet(prev, &t, radius)) {
            Some((prev, arc, next)) if clear(&arc) => {
                *out.last_mut().expect("a corner has a previous track") = prev;
                out.push(arc);
                out.push(next);
            }
            Some(_) => {
                kept += 1;
                out.push(t);
            }
            None => out.push(t),
        }
    }
    (out, kept)
}

/// The three tracks that replace the corner between `a` and `b` (a, arc, b), or None if the two
/// are not straight segments that meet end to end on a bend.
fn fillet(a: &Track, b: &Track, radius: f64) -> Option<(Track, Track, Track)> {
    let (TrackGeom::Segment { a: s0, b: p }, TrackGeom::Segment { a: q, b: e }) = (a.geom.clone(), b.geom.clone()) else {
        return None;
    };
    if p != q || a.layer != b.layer || a.width != b.width || a.net != b.net {
        return None;
    }
    let (fx, fy) = ((p.x - s0.x) as f64, (p.y - s0.y) as f64);
    let (gx, gy) = ((e.x - p.x) as f64, (e.y - p.y) as f64);
    let (len_in, len_out) = (fx.hypot(fy), gx.hypot(gy));
    if len_in < 1.0 || len_out < 1.0 {
        return None;
    }
    let (ux, uy, vx, vy) = (fx / len_in, fy / len_in, gx / len_out, gy / len_out);
    let cross = ux * vy - uy * vx;
    let dot = ux * vx + uy * vy;
    if cross.abs() < 1e-9 && dot > 0.0 {
        return None;
    }
    // The turn angle: 0 for a straight line, pi for a reversal.
    let theta = cross.atan2(dot).abs();
    let tan_half = (theta / 2.0).tan();
    if !tan_half.is_finite() || tan_half < 1e-9 {
        return None;
    }
    // Tangent points lie d from the corner on each segment; the radius follows from d.
    let d = (radius * tan_half).min(len_in / 2.0).min(len_out / 2.0);
    let r = d / tan_half;
    let p1 = (p.x as f64 - ux * d, p.y as f64 - uy * d);
    let p2 = (p.x as f64 + vx * d, p.y as f64 + vy * d);
    // The centre lies on the inner side of the bend, at distance r from the tangent point p1.
    let (nx, ny) = if cross > 0.0 { (-uy, ux) } else { (uy, -ux) };
    let c = (p1.0 + nx * r, p1.1 + ny * r);
    // The arc's midpoint is the point of the circle nearest the corner.
    let (dx, dy) = (p.x as f64 - c.0, p.y as f64 - c.1);
    let dc = dx.hypot(dy);
    let m = (c.0 + dx / dc * r, c.1 + dy / dc * r);
    let pt = |xy: (f64, f64)| Point { x: xy.0.round() as i64, y: xy.1.round() as i64 };
    let (p1, p2, m) = (pt(p1), pt(p2), pt(m));
    let arc = Track { geom: TrackGeom::Arc { start: p1, mid: m, end: p2 }, uuid: format!("{}-fillet", a.uuid), ..a.clone() };
    let first = Track { geom: TrackGeom::Segment { a: s0, b: p1 }, ..a.clone() };
    let second = Track { geom: TrackGeom::Segment { a: p2, b: e }, ..b.clone() };
    Some((first, arc, second))
}

fn add_route(b: &mut Board, r: &Route) {
    for t in &r.tracks {
        b.tracks.push(t.clone());
    }
    for v in &r.vias {
        b.vias.push(v.clone());
    }
    for g in &r.groups {
        b.groups.push(g.clone());
    }
}

/// Ways to start a route at one end of a connection: (start, layer).
fn starts(b: &Board, idx: &CopperIndex, it: ItemRef, at: Point) -> Vec<(Option<String>, Point, LayerId)> {
    let layers: Vec<LayerId> = idx.items.iter().filter(|x| x.item == it && !x.hole_only).flat_map(|x| x.layers.copper().iter().collect::<Vec<_>>()).collect();
    let pad = match it {
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            Some(format!("{}.{}", f.reference, f.pads[pad as usize].number))
        }
        _ => None,
    };
    let mut v: Vec<(Option<String>, Point, LayerId)> = Vec::new();
    for l in layers {
        if !v.iter().any(|x| x.2 == l) {
            v.push((pad.clone(), at, l));
        }
    }
    v
}

fn target_layers(idx: &CopperIndex, it: ItemRef) -> LayerSet {
    let mut s = LayerSet::EMPTY;
    for x in idx.items.iter().filter(|x| x.item == it && !x.hole_only) {
        s = s.union(x.layers.copper());
    }
    s
}

fn begin(b: &Board, idx: &CopperIndex, net: NetId, start: &(Option<String>, Point, LayerId)) -> Option<Route> {
    let name = b.net_name(net).to_owned();
    let r = match &start.0 {
        // A pad spec can be ambiguous (duplicate references); fall back to the point.
        Some(spec) => Route::begin(b, idx, Start::Pad(spec), Some(start.2), None).ok().filter(|r| r.net == net),
        None => None,
    };
    r.or_else(|| Route::begin(b, idx, Start::Point { at: start.1, layer: start.2, net: Some(&name) }, Some(start.2), None).ok())
}

/// Route connection `e` with the walkaround router (either direction, any start layer).
fn route_edge(b: &Board, idx: &CopperIndex, e: &RatsnestEdge, o: &FinishOptions, rules: &[StoredRule]) -> Result<Route, String> {
    route_edge_with(b, idx, e, &auto_opts_for(o, b, rules, e.net))
}

/// [`route_edge`] with the auto-router options given.
pub(crate) fn route_edge_with(b: &Board, idx: &CopperIndex, e: &RatsnestEdge, ao: &AutoOptions) -> Result<Route, String> {
    let mut last = "no start layer".to_owned();
    // Both directions: the search window and the cleared end areas make it asymmetric.
    for (from, at, to, tat) in [(e.a_item, e.a, e.b_item, e.b), (e.b_item, e.b, e.a_item, e.a)] {
        let tl = target_layers(idx, to);
        let allowed = ao.track_layers(b);
        for s in starts(b, idx, from, at).into_iter().filter(|s| allowed.contains(&s.2)) {
            let Some(mut r) = begin(b, idx, e.net, &s) else { continue };
            match auto::autoroute(b, idx, &mut r, tat, tl, ao) {
                Ok(_) => return Ok(r),
                Err(why) => last = why,
            }
        }
    }
    Err(last)
}

/// Where the corridor search for `e` from its `a` end stops, over the start layers: the point
/// furthest along the corridor ([`auto::reached`]).
pub(crate) fn reached_with(b: &Board, idx: &CopperIndex, e: &RatsnestEdge, ao: &AutoOptions) -> Option<Point> {
    let c = ao.corridor.as_ref()?;
    let from = c.along(e.a);
    let allowed = ao.track_layers(b);
    let tl = target_layers(idx, e.b_item);
    starts(b, idx, e.a_item, e.a)
        .into_iter()
        .filter(|s| allowed.contains(&s.2))
        .filter_map(|s| auto::reached(b, idx, &begin(b, idx, e.net, &s)?, e.b, tl, ao))
        .max_by(|p, q| (c.along(*p) - from).abs().total_cmp(&(c.along(*q) - from).abs()))
}

/// Geometry of a planned path from `r`'s head (tracks and vias of the route's net).
fn path_geometry(b: &Board, r: &Route, steps: &[Step]) -> Result<(Vec<Track>, Vec<Via>), String> {
    let (mut head, mut layer) = (r.head, r.layer);
    let (mut ts, mut vs) = (Vec::new(), Vec::new());
    for s in steps {
        match s {
            Step::To(p) => {
                if *p != head {
                    ts.push(Track { geom: TrackGeom::Segment { a: head, b: *p }, width: r.width, layer, net: r.net, locked: false, uuid: String::new() });
                }
                head = *p;
            }
            Step::Via(l) => {
                if let Some(style) = crate::microvia::needs_microvia_chain(b, layer, *l) {
                    let offset = match style {
                        crate::microvia::MicroviaStyle::Stacked => Point::ZERO,
                        crate::microvia::MicroviaStyle::Staggered => {
                            crate::microvia::default_stagger_offset(b, r.net, head)
                        }
                    };
                    let mut chain = crate::microvia::microvia_chain_board(b, r.net, layer, *l, head, style, offset)
                        .map_err(|e| e.0)?;
                    if let crate::settings::ViaChoice::Fixed { size, drill } = r.settings.via_choice {
                        for v in &mut chain.vias {
                            v.size = size;
                            v.drill = drill;
                        }
                    }
                    ts.extend(chain.tracks);
                    vs.extend(chain.vias);
                    head = chain.end_pos;
                    layer = *l;
                } else {
                    let mut pad = crate::via::via_for_board(b, r.net, layer, *l, head).map_err(|e| e.0)?;
                    if let crate::settings::ViaChoice::Fixed { size, drill } = r.settings.via_choice {
                        pad.size = size;
                        pad.drill = drill;
                    }
                    vs.push(pad.to_via(head, r.net, String::new()));
                    layer = *l;
                }
            }
        }
    }
    Ok((ts, vs))
}

/// Items (index ids) the planned path would collide with.
fn collisions(b: &Board, idx: &CopperIndex, net: NetId, ts: &[Track], vs: &[Via]) -> Vec<u32> {
    let mut res = ticad_rules::Resolver::new(b);
    let stack = b.copper_stack();
    let mut prims: Vec<(Prim, Vec<LayerId>)> = ts.iter().flat_map(|t| ticad_geom::index::track_prims(t).into_iter().map(move |p| (p, vec![t.layer]))).collect();
    for v in vs {
        prims.push((Prim::cap(v.pos, v.pos, v.size / 2), crate::via::span_layers_of(&stack, v.layers)));
    }
    let cands: Vec<u32> = prims.iter().flat_map(|(p, layers)| layers.iter().flat_map(move |&l| idx.query_items(l, &p.bbox().inflate(2_000_000)))).collect();
    res.prime_items(b, idx, &cands);
    let mut hit: Vec<u32> = Vec::new();
    for (p, layers) in &prims {
        for &l in layers {
            for j in idx.query_items(l, &p.bbox().inflate(2_000_000)) {
                let it = &idx.items[j as usize];
                if it.fill.is_some() || crate::net_tie::copper_item_connectable_from(b, it, net) {
                    continue;
                }
                let me = ticad_rules::Subject { item: ItemRef::Track(u32::MAX), net, prims: &[] };
                let them = ticad_rules::Subject { item: it.item, net: it.net, prims: &it.prims };
                let req = if it.hole_only { res.hole_clearance(b, me, false, them, true, Some(l)) } else { res.clearance(b, me, them, Some(l)) };
                let d = it.prims.iter().map(|q| gap(p, q)).fold(f64::INFINITY, f64::min);
                if d < req as f64 + 30_000.0 && !hit.contains(&j) {
                    hit.push(j);
                }
            }
        }
    }
    hit
}

fn rippable(it: &CopperItem, b: &Board, net: NetId, protected: &HashSet<String>) -> bool {
    match it.item {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            !is_protected(b, t) && t.net != net && !t.net.is_none() && !protected.contains(&t.uuid)
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            !is_protected(b, v) && v.net != net && !v.net.is_none() && !protected.contains(&v.uuid)
        }
        _ => false,
    }
}

/// Remove tracks and vias by uuid, then the stubs of their nets left hanging where they were.
fn rip(b: &mut Board, tracks: &HashSet<String>, vias: &HashSet<String>) {
    let frontier = stub_points(b, tracks, vias);
    b.tracks.retain(|t| !tracks.contains(&t.uuid));
    b.vias.retain(|v| !vias.contains(&v.uuid));
    prune_stubs(b, frontier);
}

/// The points of `b` where removing these tracks and vias could leave a stub hanging.
pub fn stub_points(b: &Board, tracks: &HashSet<String>, vias: &HashSet<String>) -> Vec<(NetId, Point)> {
    let mut frontier: Vec<(NetId, Point)> = Vec::new();
    for t in b.tracks.iter().filter(|t| tracks.contains(&t.uuid)) {
        let (a, e) = t.endpoints();
        frontier.push((t.net, a));
        frontier.push((t.net, e));
        // Tracks that joined this one part-way along (T-junctions) lose their connection too.
        for o in b.tracks.iter().filter(|o| o.net == t.net && o.layer == t.layer && !tracks.contains(&o.uuid)) {
            let (oa, oe) = o.endpoints();
            for q in [oa, oe] {
                if touches_inside(t, q) {
                    frontier.push((t.net, q));
                }
            }
        }
    }
    for v in b.vias.iter().filter(|v| vias.contains(&v.uuid)) {
        frontier.push((v.net, v.pos));
    }
    frontier
}

/// Remove the tracks left hanging at `frontier` points (see [`stub_points`]), following each stub
/// back to the pad, via, zone or junction that holds it, then the vias left with nothing on them.
/// Protected tracks and vias are kept, and a protected via holds the tracks that reach it.
pub fn prune_stubs(b: &mut Board, mut frontier: Vec<(NetId, Point)>) {
    let zone_fills: Vec<(NetId, LayerId, Vec<ticad_geom::P>)> = b
        .zones
        .iter()
        .filter(|z| z.keepout.is_none())
        .flat_map(|z| z.fills.iter().map(|(l, pts)| (z.net, *l, pts.iter().map(|p| ticad_geom::P::from(*p)).collect())))
        .collect();
    let mut touched = frontier.clone();
    // A remaining track of the net ending at a frontier point with nothing else there is a stub.
    while let Some((net, p)) = frontier.pop() {
        let at: Vec<ticad_model::store::ItemId> = b
            .tracks
            .iter_ids()
            .filter(|(_, t)| t.net == net)
            .filter(|(_, t)| {
                let (a, e) = t.endpoints();
                a == p || e == p
            })
            .map(|(i, _)| i)
            .collect();
        if at.len() != 1 {
            continue;
        }
        let t = &b.tracks[at[0]];
        if is_protected(b, t) {
            continue;
        }
        // Something other than `t` itself keeps its end at `p`.
        let holds = |t: &Track, p: Point| {
            // A via holds the track only if it is protected or something else still connects to it.
            b.vias.iter().any(|v| v.net == net && v.pos.dist(p) <= (v.size / 2) as f64 && (is_protected(b, v) || via_connected(b, v, Some(&t.uuid))))
                || b.footprints.iter().flat_map(|f| f.pads.iter()).any(|pd| pd.net == net && pd.layers.contains(t.layer) && ticad_model::geom::pad_bbox(pd).contains(p))
                || b.tracks.iter().any(|o| o.net == net && o.layer == t.layer && o.uuid != t.uuid && touches_inside(o, p))
                || zone_fills.iter().any(|(n, l, poly)| *n == net && *l == t.layer && ticad_geom::prim::pt_in_poly(ticad_geom::P::from(p), poly))
        };
        let (a, e) = t.endpoints();
        let other = if a == p { e } else { a };
        // A true T-junction (one track alone, clear of the far end) whose track leads on still needs `t`.
        let ends_at = |x: &Track, q: Point| x.net == net && (x.endpoints().0 == q || x.endpoints().1 == q);
        let needed = b.tracks.iter().filter(|o| o.net == net && o.layer == t.layer && o.uuid != t.uuid).any(|o| {
            let (oa, oe) = o.endpoints();
            [(oa, oe), (oe, oa)].into_iter().any(|(q, far)| {
                touches_inside(t, q)
                    && q.dist(other) > (t.width / 2) as f64
                    && !b.tracks.iter().any(|x| x.uuid != o.uuid && ends_at(x, q))
                    && (holds(o, far) || b.tracks.iter().any(|x| x.uuid != o.uuid && ends_at(x, far)))
            })
        });
        if needed || holds(t, p) {
            continue;
        }
        // Tracks that joined the stub part-way along are now stubs too.
        for o in b.tracks.iter().filter(|o| o.net == net && o.layer == t.layer && o.uuid != t.uuid) {
            let (oa, oe) = o.endpoints();
            for q in [oa, oe] {
                if touches_inside(t, q) {
                    frontier.push((net, q));
                    touched.push((net, q));
                }
            }
        }
        b.tracks.remove(at[0]);
        frontier.push((net, other));
        touched.push((net, other));
    }
    // Vias at a frontier point left with nothing on them.
    let stranded: HashSet<String> = b
        .vias
        .iter()
        .filter(|v| touched.iter().any(|(n, p)| *n == v.net && v.pos.dist(*p) <= (v.size / 2) as f64))
        .filter(|v| !is_protected(b, *v) && !via_connected(b, v, None))
        .map(|v| v.uuid.clone())
        .collect();
    b.vias.retain(|v| !stranded.contains(&v.uuid));
}

/// Remove vias left joining tracks on a single layer (their other side was ripped and the
/// re-route came back on the same layer), with any stub that leaves, near what changed.
fn cleanup_vias(orig: &Board, work: &mut Board, may_touch: impl Fn(NetId) -> bool) {
    let old: HashSet<&str> = orig.tracks.iter().map(|t| t.uuid.as_str()).collect();
    let new: HashSet<&str> = work.tracks.iter().map(|t| t.uuid.as_str()).collect();
    let mut changed: Vec<Point> = Vec::new();
    for t in orig.tracks.iter().filter(|t| !new.contains(t.uuid.as_str())).chain(work.tracks.iter().filter(|t| !old.contains(t.uuid.as_str()))) {
        let (a, e) = t.endpoints();
        changed.push(a);
        changed.push(e);
    }
    let useless: HashSet<String> = work
        .vias
        .iter()
        .filter(|v| may_touch(v.net) && !is_protected(work, *v))
        .filter(|v| changed.iter().any(|p| p.dist(v.pos) <= (v.size / 2) as f64))
        .filter(|v| {
            let r = (v.size / 2) as f64;
            let mut layers: Vec<LayerId> = work
                .tracks
                .iter()
                .filter(|t| t.net == v.net)
                .filter(|t| {
                    let (a, e) = t.endpoints();
                    a.dist(v.pos) <= r || e.dist(v.pos) <= r
                })
                .map(|t| t.layer)
                .collect();
            layers.sort();
            layers.dedup();
            let on_pad = work.footprints.iter().flat_map(|f| f.pads.iter()).any(|p| p.net == v.net && ticad_model::geom::pad_bbox(p).inflate(v.size / 2).contains(v.pos));
            let in_zone = work.zones.iter().any(|z| z.net == v.net && z.keepout.is_none() && !z.fills.is_empty());
            layers.len() < 2 && !on_pad && !in_zone
        })
        .map(|v| v.uuid.clone())
        .collect();
    if useless.is_empty() {
        return;
    }
    let before = unrouted(work);
    let mut nb = work.clone();
    rip(&mut nb, &HashSet::new(), &useless);
    if unrouted(&nb) <= before {
        *work = nb;
    }
}

/// Is via `v` connected to a track (other than `except`) or a zone of its net?
fn via_connected(b: &Board, v: &Via, except: Option<&str>) -> bool {
    let r = (v.size / 2) as f64;
    b.tracks.iter().any(|t| {
        let (a, e) = t.endpoints();
        t.net == v.net && Some(t.uuid.as_str()) != except && (a.dist(v.pos) <= r || e.dist(v.pos) <= r)
    }) || b.zones.iter().any(|z| z.net == v.net && z.keepout.is_none() && z.fills.iter().any(|(_, pts)| ticad_geom::prim::pt_in_poly(ticad_geom::P::from(v.pos), &pts.iter().map(|p| ticad_geom::P::from(*p)).collect::<Vec<_>>())))
}

/// Does point p lie on track o (not at its ends: a T-junction)?
fn touches_inside(o: &Track, p: Point) -> bool {
    let (a, e) = o.endpoints();
    if a == p || e == p {
        return false;
    }
    let pp = ticad_geom::P::from(p);
    let point = Prim::Cap { a: pp, b: pp, r: 0.0 };
    ticad_geom::index::track_prims(o).iter().any(|prim| gap(prim, &point) <= 0.0)
}

/// Rip up whatever a costed path for `e` crosses, route `e`, and re-route the ripped connections
/// (ripping up again, `depth` levels deep, without touching `protected` items or the new route).
/// Returns the new board if fewer connections are unrouted than before.
#[allow(clippy::too_many_arguments)]
fn rip_and_route(b: &Board, idx: &CopperIndex, e: &RatsnestEdge, o: &FinishOptions, targets: &Targets, rules: &[StoredRule], depth: usize, protected: &HashSet<String>, deadline: Instant) -> Result<(Board, String), String> {
    let mut why = String::from("no path even through other nets");
    // A cheap rip cost finds short paths that rip more; a dear one rips less.
    for cost in [o.rip_cost, o.rip_cost * 4.0] {
        if o.cancel.requested() {
            return Err(STOPPED.into());
        }
        if Instant::now() > deadline {
            return Err("time budget used up".into());
        }
        match rip_and_route_at(b, idx, e, o, targets, rules, cost, depth, protected, deadline) {
            Ok(x) => return Ok(x),
            Err(w) => why = w,
        }
    }
    Err(why)
}

#[allow(clippy::too_many_arguments)]
fn rip_and_route_at(b: &Board, idx: &CopperIndex, e: &RatsnestEdge, o: &FinishOptions, targets: &Targets, rules: &[StoredRule], cost: f64, depth: usize, protected: &HashSet<String>, deadline: Instant) -> Result<(Board, String), String> {
    let before = unrouted(b);
    let may_rip = |it: &CopperItem| rippable(it, b, e.net, protected) && (o.rip_outside || targets.holds_net(it.net));
    let ripup = RipUp { rippable: &may_rip, cost };
    let ao = auto_opts_for(o, b, rules, e.net);
    // Plan through rippable items.
    let mut planned = None;
    'outer: for (from, at, to, tat) in [(e.a_item, e.a, e.b_item, e.b), (e.b_item, e.b, e.a_item, e.a)] {
        let tl = target_layers(idx, to);
        let allowed = ao.track_layers(b);
        for s in starts(b, idx, from, at).into_iter().filter(|s| allowed.contains(&s.2)) {
            let Some(r) = begin(b, idx, e.net, &s) else { continue };
            if let Ok(steps) = auto::plan_with(b, idx, &r, tat, tl, &ao, Some(&ripup)) {
                planned = Some((r, steps));
                break 'outer;
            }
        }
    }
    let (r, steps) = planned.ok_or("no path even through other nets")?;
    let (ts, vs) = path_geometry(b, &r, &steps)?;
    let hit = collisions(b, idx, e.net, &ts, &vs);
    let (mut rt, mut rv): (HashSet<String>, HashSet<String>) = (HashSet::new(), HashSet::new());
    for &j in &hit {
        let it = &idx.items[j as usize];
        // Fixed items near the path (the planner frees the cells around the ends) are left to
        // the exact checker when the connection is routed for real.
        if !may_rip(it) {
            continue;
        }
        match it.item {
            ItemRef::Track(i) => rt.insert(b.tracks[i as usize].uuid.clone()),
            ItemRef::Via(i) => rv.insert(b.vias[i as usize].uuid.clone()),
            _ => false,
        };
    }
    if rt.is_empty() && rv.is_empty() {
        return Err("no free path, and the rip-up search found nothing to rip".into());
    }
    if rt.len() + rv.len() > o.max_ripped {
        return Err(format!("would rip up {} items", rt.len() + rv.len()));
    }
    let ripped_nets: Vec<NetId> = b.tracks.iter().filter(|t| rt.contains(&t.uuid)).map(|t| t.net).chain(b.vias.iter().filter(|v| rv.contains(&v.uuid)).map(|v| v.net)).collect();
    let mut work = b.clone();
    rip(&mut work, &rt, &rv);
    let idx2 = CopperIndex::build(&work);
    let mut r = route_edge(&work, &idx2, e, o, rules).map_err(|why| format!("ripped {} items but still could not route: {why}", rt.len() + rv.len()))?;
    apply_corner_style(&work, &idx2, &mut r, rules);
    add_route(&mut work, &r);
    // The new route may not be ripped by the repairs below.
    let mut keep = protected.clone();
    keep.extend(r.tracks.iter().map(|t| t.uuid.clone()));
    keep.extend(r.vias.iter().map(|v| v.uuid.clone()));
    // In a narrowed scope, a ripped net's connections that were already missing stay missing.
    let narrowed = (!targets.is_all()).then(|| Clusters::new(b));
    // Re-route the connections the rip-up broke, shortest first, without ripping further.
    let mut rerouted = 0;
    let mut failed = 0;
    let mut given_up: HashSet<(NetId, Point, Point)> = HashSet::new();
    loop {
        let mut edges: Vec<RatsnestEdge> = ticad_conn::ratsnest(&work).into_iter().filter(|x| ripped_nets.contains(&x.net) && !given_up.contains(&key(x))).collect();
        if let Some(before) = &narrowed {
            let now = Clusters::new(&work);
            edges.retain(|x| now.restores(before, x.a_item, x.b_item));
        }
        order(&mut edges, &work, rules);
        let Some(x) = edges.into_iter().next() else { break };
        // A re-route that joins nothing leaves a new missing connection, so only the clock ends
        // this loop then. The attempt is given up whole.
        if o.cancel.requested() {
            return Err(STOPPED.into());
        }
        if Instant::now() > deadline {
            return Err("time budget used up".into());
        }
        let idx3 = CopperIndex::build(&work);
        match route_edge(&work, &idx3, &x, o, rules) {
            Ok(mut r) => {
                apply_corner_style(&work, &idx3, &mut r, rules);
                add_route(&mut work, &r);
                keep.extend(r.tracks.iter().map(|t| t.uuid.clone()));
                keep.extend(r.vias.iter().map(|v| v.uuid.clone()));
                rerouted += 1;
            }
            Err(_) if depth > 0 && Instant::now() < deadline => match rip_and_route(&work, &idx3, &x, o, targets, rules, depth - 1, &keep, deadline) {
                Ok((nb, _)) => {
                    work = nb;
                    rerouted += 1;
                }
                Err(_) => {
                    given_up.insert(key(&x));
                    failed += 1;
                }
            },
            Err(_) => {
                given_up.insert(key(&x));
                failed += 1;
            }
        }
    }
    // A re-route cut short would leave a ripped connection open: give the whole attempt up.
    if o.cancel.requested() {
        return Err(STOPPED.into());
    }
    refill(&mut work);
    let after = unrouted(&work);
    if narrowed.is_some_and(|before| !Clusters::new(&work).keeps(&before)) {
        return Err(format!("ripping {} items left a connection broken; undone", rt.len() + rv.len()));
    }
    if after >= before {
        return Err(format!("ripping {} items left {after} unrouted (was {before}); undone", rt.len() + rv.len()));
    }
    Ok((work, format!("routed by ripping up {} track(s) and {} via(s), {rerouted} re-routed, {failed} not; unrouted {before} -> {after}", rt.len(), rv.len())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(b: &mut Board, uuid: &str, a: (f64, f64), e: (f64, f64), locked: bool) {
        let net = b.intern_net("N");
        b.tracks.push(Track { geom: TrackGeom::Segment { a: Point::mm(a.0, a.1), b: Point::mm(e.0, e.1) }, width: 250_000, layer: LayerId::F_CU, net, locked, uuid: uuid.into() });
    }

    /// A half circle of radius 2.5 mm from (5, 0) to (10, 0); its middle is 2.5 mm off the chord.
    fn arc(b: &mut Board, uuid: &str) {
        let net = b.intern_net("N");
        b.tracks.push(Track { geom: TrackGeom::Arc { start: Point::mm(5.0, 0.0), mid: Point::mm(7.5, 2.5), end: Point::mm(10.0, 0.0) }, width: 250_000, layer: LayerId::F_CU, net, locked: false, uuid: uuid.into() });
    }

    fn via(b: &mut Board, uuid: &str, pos: (f64, f64)) {
        let net = b.intern_net("N");
        b.vias.push(Via { pos: Point::mm(pos.0, pos.1), size: 600_000, drill: 300_000, layers: (LayerId::F_CU, LayerId::B_CU), net, locked: true, unused: Default::default(), padstack: Default::default(), uuid: uuid.into(), drill_info: Default::default() });
    }

    fn uuids(b: &Board) -> Vec<&str> {
        b.tracks.iter().map(|t| t.uuid.as_str()).collect()
    }

    #[test]
    fn pruning_follows_a_stub_and_what_joined_it_part_way() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        track(&mut b, "stub", (5.0, 0.0), (10.0, 0.0), false);
        track(&mut b, "stub_end", (10.0, 0.0), (12.0, 0.0), false);
        track(&mut b, "branch", (7.0, 0.0), (7.0, 3.0), false);
        let ripped: HashSet<String> = ["ripped".to_string()].into();
        let loose = stub_points(&b, &ripped, &HashSet::new());
        b.tracks.retain(|t| t.uuid != "ripped");
        prune_stubs(&mut b, loose);
        assert!(uuids(&b).is_empty(), "{:?}", uuids(&b));
    }

    #[test]
    fn pruning_keeps_a_locked_stub() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        track(&mut b, "locked", (5.0, 0.0), (10.0, 0.0), true);
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["locked"]);
    }

    #[test]
    fn pruning_keeps_a_locked_via_and_the_track_beyond_it() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        track(&mut b, "beyond", (5.0, 0.0), (10.0, 0.0), false);
        let net = b.intern_net("N");
        b.vias.push(Via { pos: Point::mm(5.0, 0.0), size: 600_000, drill: 300_000, layers: (LayerId::F_CU, LayerId::B_CU), net, locked: true, unused: Default::default(), padstack: Default::default(), uuid: "v".into(), drill_info: Default::default() });
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["beyond"]);
        assert_eq!(b.vias.len(), 1);
    }

    #[test]
    fn pruning_keeps_a_segment_that_joins_two_held_ends_part_way() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        track(&mut b, "trunk", (5.0, 0.0), (10.0, 0.0), false);
        track(&mut b, "branch", (7.0, 0.0), (7.0, 3.0), false);
        let net = b.intern_net("N");
        for (uuid, pos) in [("v1", Point::mm(10.0, 0.0)), ("v2", Point::mm(7.0, 3.0))] {
            b.vias.push(Via { pos, size: 600_000, drill: 300_000, layers: (LayerId::F_CU, LayerId::B_CU), net, locked: true, unused: Default::default(), padstack: Default::default(), uuid: uuid.into(), drill_info: Default::default() });
        }
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["trunk", "branch"]);
    }

    #[test]
    fn pruning_keeps_an_arc_that_a_branch_leaves_part_way() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        arc(&mut b, "arc");
        track(&mut b, "branch", (7.5, 2.5), (7.5, 5.0), false);
        via(&mut b, "v", (7.5, 5.0));
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["arc", "branch"]);
    }

    #[test]
    fn pruning_removes_a_dangling_branch_with_its_arc_stub() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        arc(&mut b, "arc");
        track(&mut b, "branch", (7.5, 2.5), (7.5, 5.0), false);
        // Ends on the arc's chord, well clear of the arc itself: not part of the stub.
        track(&mut b, "apart", (7.5, 0.0), (7.5, -3.0), false);
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["apart"]);
    }

    #[test]
    fn pruning_keeps_a_track_whose_loose_end_is_in_a_zone_fill_of_its_net() {
        let mut b = Board::new();
        track(&mut b, "ripped", (0.0, 0.0), (5.0, 0.0), false);
        track(&mut b, "into_zone", (5.0, 0.0), (10.0, 0.0), false);
        let net = b.intern_net("N");
        let square = vec![Point::mm(4.0, -1.0), Point::mm(6.0, -1.0), Point::mm(6.0, 1.0), Point::mm(4.0, 1.0)];
        b.zones.push(Zone {
            net,
            layers: Default::default(),
            name: String::new(),
            priority: 0,
            outline: vec![square.clone()],
            fills: std::sync::Arc::new(vec![(LayerId::F_CU, square)]),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: None,
            pad_connection: Default::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid: "z".into(),
        });
        rip(&mut b, &["ripped".to_string()].into(), &HashSet::new());
        assert_eq!(uuids(&b), ["into_zone"]);
    }
}
