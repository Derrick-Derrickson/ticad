//! Automatic return vias at layer transitions (T3.191, REQ_RTE_174).
//!
//! When the route setting [`RouteSettings::return_via`](crate::RouteSettings) is on and a layer
//! change takes the route to another reference plane (as `ticad_signal::reference_planes` gives
//! them, at the signal via), the step also adds the path for the return current: a via of the
//! planes' net beside the signal via where one net is on both sides, or else a mark for a
//! stitching capacitor between the two nets and, where one is nominated, the capacitor itself.
//! What is added belongs to the via step: it is committed with the route and undone with the step.
//! Positions that leave the way ahead of the signal vias open are taken before any that would
//! stand where the route, or a pair or bus laid with it, is heading.

use ticad_core::new_uuid;
use ticad_core::ops::place_footprint_in_place;
use ticad_geom::index::pad_prims;
use ticad_geom::{gap, CopperIndex, ItemRef, Prim, P};
use ticad_model::annot::TextItem;
use ticad_model::units::to_mm;
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, NetId, Nm, Point, TrackGeom, Via};
use ticad_signal::{plane_net_at, reference_planes};

use crate::line::{pt, F};
use crate::session::Route;
use crate::session_state::{CapacitorState, ReturnPathState};

/// Default of [`crate::RouteSettings::return_via_distance`].
pub const DEFAULT_DISTANCE: Nm = 2_000_000;

/// Directions tried on each ring around the signal via.
const DIRECTIONS: u32 = 32;
/// Ring spacing of the return via search.
const VIA_STEP: Nm = 50_000;
/// Ring spacing of the capacitor search.
const CAPACITOR_STEP: Nm = 100_000;

/// Where the copper goes on after a layer change: past each of the signal vias `from`, in
/// direction `heading` (a unit vector).
pub(crate) struct Onward {
    pub(crate) heading: F,
    pub(crate) from: Vec<Point>,
}

/// What one pending via step added for the return current.
#[derive(Clone, Debug)]
pub(crate) struct ReturnPath {
    step: usize,
    /// UUID of the return via, which is one of the route's pending vias.
    via: Option<String>,
    capacitor: Option<Capacitor>,
}

#[derive(Clone, Debug)]
struct Capacitor {
    mark: TextItem,
    nets: (NetId, NetId),
    footprint: Option<Footprint>,
}

impl Route {
    /// Stitching capacitors the pending layer changes place.
    pub fn pending_footprints(&self) -> impl Iterator<Item = &Footprint> {
        self.returns.iter().filter_map(|r| r.capacitor.as_ref()?.footprint.as_ref())
    }

    /// The pending return vias, which are among the route's pending vias.
    pub(crate) fn return_vias(&self) -> impl Iterator<Item = &Via> {
        self.returns.iter().filter_map(|r| {
            let uuid = r.via.as_ref()?;
            self.vias.iter().find(|v| v.uuid == *uuid)
        })
    }

    /// Marks of the spots where the pending layer changes call for a stitching capacitor.
    pub fn pending_marks(&self) -> impl Iterator<Item = &TextItem> {
        self.returns.iter().filter_map(|r| Some(&r.capacitor.as_ref()?.mark))
    }

    /// Take what layer changes have reported about return paths since the last call: a via or
    /// capacitor that did not fit, or a capacitor marked or placed.
    pub fn take_step_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.step_notes)
    }

    /// Pending vias that are steps of their own, so not return vias.
    pub(crate) fn step_via_count(&self) -> usize {
        self.vias.len() - self.returns.iter().filter(|r| r.via.is_some()).count()
    }

    /// Drop what via step `step` added.
    pub(crate) fn drop_return_path(&mut self, step: usize) {
        let Some(at) = self.returns.iter().position(|r| r.step == step) else { return };
        let path = self.returns.remove(at);
        if let Some(uuid) = path.via {
            self.vias.retain(|v| v.uuid != uuid);
        }
        if path.capacitor.is_some_and(|c| c.footprint.is_some()) {
            self.invalidate_effective();
        }
    }

    pub(crate) fn return_path_states(&self, b: &Board) -> Vec<ReturnPathState> {
        let name = |n: NetId| b.net_name(n).to_owned();
        self.returns
            .iter()
            .map(|r| ReturnPathState {
                step: r.step,
                via: r.via.as_ref().and_then(|uuid| {
                    let via = self.vias.iter().find(|v| v.uuid == *uuid)?;
                    Some((uuid.clone(), name(via.net)))
                }),
                capacitor: r.capacitor.as_ref().map(|c| CapacitorState {
                    mark_uuid: c.mark.uuid.clone(),
                    at: [c.mark.at.x, c.mark.at.y],
                    nets: (name(c.nets.0), name(c.nets.1)),
                    footprint: c
                        .footprint
                        .as_ref()
                        .map(|f| (f.reference.clone(), [f.pos.x, f.pos.y], (f.angle * 1000.0).round() as i64)),
                }),
            })
            .collect()
    }

    /// Rebuild the return paths of a resumed route. A net or nominated footprint that has gone
    /// from the board takes its part of the path with it.
    pub(crate) fn restore_return_paths(&mut self, b: &Board, states: &[ReturnPathState]) {
        for s in states {
            let via = s.via.as_ref().and_then(|(uuid, net)| {
                let v = self.vias.iter_mut().find(|v| v.uuid == *uuid)?;
                v.net = b.net(net).unwrap_or(NetId::NONE);
                Some(uuid.clone())
            });
            let capacitor = s.capacitor.as_ref().and_then(|c| {
                let nets = (b.net(&c.nets.0)?, b.net(&c.nets.1)?);
                let footprint = c.footprint.as_ref().and_then(|(reference, pos, mdeg)| {
                    let template = nominated(b, self.settings.return_via_capacitor.as_deref()?)?;
                    let mut f = instance(template, reference.clone(), nets).ok()?;
                    place_footprint_in_place(&mut f, Point::new(pos[0], pos[1]), *mdeg as f64 / 1000.0);
                    Some(f)
                });
                let mut mark = mark(b, Point::new(c.at[0], c.at[1]), nets);
                mark.uuid = c.mark_uuid.clone();
                Some(Capacitor { mark, nets, footprint })
            });
            self.returns.push(ReturnPath { step: s.step, via, capacitor });
        }
        self.invalidate_effective();
    }
}

/// Add the return paths of the via steps from step `from` on, against `b` with the route's own
/// pushes applied.
pub(crate) fn add_return_paths_from(route: &mut Route, b: &Board, idx: &CopperIndex, from: usize) {
    for step in from..route.steps.len() {
        let eff = route.effective_board_and_index(b);
        let (b, idx) = match &eff {
            Some(arc) => (&arc.0, &arc.1),
            None => (b, idx),
        };
        add_return_path(route, b, idx, step, &[], None);
    }
}

/// A plane a layer references, with the net its copper has at the signal via.
struct Plane {
    layer: LayerId,
    height: Nm,
    net: NetId,
}

/// The reference planes of `layer` that have copper under `at`, nearest first.
fn netted_planes(b: &Board, layer: LayerId, at: Point) -> Vec<Plane> {
    let refs = reference_planes(&b.stack, &b.layers, layer);
    let mut planes: Vec<Plane> = [refs.above, refs.below]
        .into_iter()
        .flatten()
        .filter_map(|r| Some(Plane { layer: r.layer, height: r.height, net: plane_net_at(b, r.layer, at)? }))
        .collect();
    planes.sort_by_key(|p| p.height);
    planes
}

/// The direction in which the route arrives at `at` on `layer`.
fn arrival(route: &Route, at: Point, layer: LayerId) -> Option<F> {
    let track = route.tracks.iter().rev().find(|t| t.layer == layer && t.endpoints().1 == at)?;
    let from = match track.geom {
        TrackGeom::Segment { a, .. } => a,
        TrackGeom::Arc { mid, .. } => mid,
    };
    let (x, y) = ((at.x - from.x) as f64, (at.y - from.y) as f64);
    let len = x.hypot(y);
    (len >= 1.0).then_some((x / len, y / len))
}

/// The room the onward tracks need: whatever comes nearer to one than the clearance would stop
/// the route going straight on.
struct Lanes {
    tracks: Vec<Prim>,
    clearance: Nm,
}

impl Lanes {
    fn new(route: &Route, onward: Option<&Onward>) -> Self {
        // Far enough to pass everything a search around the signal via can put down.
        let length = (2 * route.settings.return_via_distance + 1_000_000) as f64;
        let tracks = onward.map_or_else(Vec::new, |o| {
            o.from
                .iter()
                .map(|&p| {
                    let end = pt((p.x as f64 + o.heading.0 * length, p.y as f64 + o.heading.1 * length));
                    Prim::cap(p, end, route.width / 2)
                })
                .collect()
        });
        Self { tracks, clearance: route.clearance }
    }

    fn blocked_by(&self, prim: &Prim) -> bool {
        self.tracks.iter().any(|t| gap(prim, t) < self.clearance as f64 - ticad_drc::DRC_EPSILON)
    }

    /// The search passes: first only positions that leave the lanes open, then any.
    fn passes(&self) -> &'static [bool] {
        if self.tracks.is_empty() {
            &[false]
        } else {
            &[true, false]
        }
    }
}

/// If `step` is a via step that changes the reference plane and the setting is on, add its return
/// path. `b` and `idx` are the board the step was checked against; `others` are routes laid with
/// this one (the other members of a pair or bus), whose pending copper must be cleared too, and
/// `onward` says where they all go from here (by default, `route` alone straight on).
/// The signal via stands whatever happens here: what does not fit is noted on the route.
pub(crate) fn add_return_path(
    route: &mut Route,
    b: &Board,
    idx: &CopperIndex,
    step: usize,
    others: &[Route],
    onward: Option<&Onward>,
) {
    if !route.settings.return_via || route.net.is_none() || route.returns.iter().any(|r| r.step == step) {
        return;
    }
    let Some(&(true, at, from)) = route.steps.get(step) else { return };
    let to = route.steps.get(step + 1).map_or(route.layer, |s| s.2);
    let (old, new) = (netted_planes(b, from, at), netted_planes(b, to, at));
    // A plane both layers reference carries the return current across the change.
    if old.is_empty() || new.is_empty() || old.iter().any(|p| new.iter().any(|q| p.layer == q.layer)) {
        return;
    }
    // A plane net routed as a track needs no return path of its own.
    if old.iter().chain(&new).any(|p| p.net == route.net) {
        return;
    }

    let mut probe = route.clone();
    for o in others {
        probe.tracks.extend(o.tracks.iter().cloned());
        probe.vias.extend(o.vias.iter().cloned());
        probe.returns.extend(o.returns.iter().cloned());
    }
    // Capacitors pending so far are copper to clear; `b` may hold them already.
    let missing: Vec<&Footprint> = probe.pending_footprints().filter(|f| b.footprints.by_uuid(&f.uuid).is_none()).collect();
    let held = (!missing.is_empty()).then(|| {
        let mut held = b.clone();
        for f in missing {
            held.footprints.push(f.clone());
        }
        let idx = CopperIndex::build(&held);
        (held, idx)
    });
    let (b, idx) = held.as_ref().map_or((b, idx), |(b, i)| (b, i));

    let own = arrival(&probe, at, from).map(|heading| Onward { heading, from: vec![at] });
    let onward = onward.or(own.as_ref());
    let lanes = Lanes::new(&probe, onward);
    let heading = onward.map(|o| o.heading);

    let shared = old.iter().find_map(|p| new.iter().find(|q| q.net == p.net).map(|q| (p, q)));
    match shared {
        Some((p, q)) => match return_via(&probe, b, idx, (at, heading, &lanes), p.net, (p.layer, q.layer)) {
            Ok(via) => {
                route.returns.push(ReturnPath { step, via: Some(via.uuid.clone()), capacitor: None });
                // Undo takes vias from the end, so it goes with its own step's: ahead of the
                // signal vias of any later step (auto-routing adds return paths after those).
                route.vias.insert(route.vias.len() - route.vias_after_step(step), via);
            }
            Err(why) => route.step_notes.push(format!(
                "return path: no return via on {} within {} mm of {at}: {why}",
                b.net_name(p.net),
                to_mm(route.settings.return_via_distance),
            )),
        },
        None => {
            let nets = (old[0].net, new[0].net);
            let spot = format!("between {} and {} at {at}", b.net_name(nets.0), b.net_name(nets.1));
            let footprint = match route.settings.return_via_capacitor.as_deref() {
                Some(name) => capacitor(&probe, b, idx, (at, heading, &lanes), name, nets),
                None => Err("no capacitor footprint is nominated".to_owned()),
            };
            route.step_notes.push(match &footprint {
                Ok(f) => format!("return path: stitching capacitor {} placed {spot}", f.reference),
                Err(why) => format!("return path: stitching capacitor needed {spot}, marked only: {why}"),
            });
            let placed = footprint.is_ok();
            let capacitor = Capacitor { mark: mark(b, at, nets), nets, footprint: footprint.ok() };
            route.returns.push(ReturnPath { step, via: None, capacitor: Some(capacitor) });
            if placed {
                route.invalidate_effective();
            }
        }
    }
}

/// The points around `at`, ring by ring outwards from radius `from` to `to`. With a `heading`,
/// each ring starts behind and works round both sides to straight ahead.
fn rings(at: Point, heading: Option<F>, from: Nm, to: Nm, step: Nm) -> impl Iterator<Item = Point> {
    let count = if to < from { 0 } else { (to - from) / step + 1 };
    let behind = heading.map(|h| (-h.1).atan2(-h.0));
    (0..count).flat_map(move |i| {
        let r = (from + i * step) as f64;
        (0..DIRECTIONS).map(move |k| {
            let turn = std::f64::consts::TAU / f64::from(DIRECTIONS);
            let a = match behind {
                // 0, 1, -1, 2, -2, ... turns from straight behind.
                Some(behind) => {
                    let side = if k % 2 == 1 { 1.0 } else { -1.0 };
                    behind + side * f64::from(k.div_ceil(2)) * turn
                }
                None => f64::from(k) * turn,
            };
            Point::new(at.x + (r * a.cos()).round() as Nm, at.y + (r * a.sin()).round() as Nm)
        })
    })
}

/// The nearest legal via of `net` to the signal via at `at` that lands on the planes of both
/// `layers`, or why there is none. The nearest one clear of the onward `lanes` comes first.
fn return_via(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    (at, heading, lanes): (Point, Option<F>, &Lanes),
    net: NetId,
    layers: (LayerId, LayerId),
) -> Result<Via, String> {
    let pad = crate::via::via_for_board(b, net, layers.0, layers.1, at).map_err(|e| e.0)?;
    let signal = route.vias.iter().filter(|v| v.pos == at).map(|v| v.size).min().unwrap_or(route.via_size);
    let mut why = "the copper of the two nets would overlap".to_owned();
    // Nearer than this the pads of the two vias overlap.
    for &open_only in lanes.passes() {
        for p in rings(at, heading, (signal + pad.size) / 2, route.settings.return_via_distance, VIA_STEP) {
            if open_only && lanes.blocked_by(&Prim::cap(p, p, pad.size / 2)) {
                continue;
            }
            if [layers.0, layers.1].iter().any(|&l| plane_net_at(b, l, p) != Some(net)) {
                why = "outside the plane copper".to_owned();
                continue;
            }
            let via = pad.to_via(p, net, new_uuid());
            match route.check_via_candidate_hits_for_net(b, idx, &via, net, &[]) {
                Ok(hits) if hits.is_empty() => return Ok(via),
                Ok(_) => why = "in a pad".to_owned(),
                Err(blocker) => why = blocker.what,
            }
        }
    }
    Err(why)
}

/// The footprint on the board the user nominated, by reference or else by library id.
fn nominated<'a>(b: &'a Board, name: &str) -> Option<&'a Footprint> {
    b.footprints
        .iter()
        .find(|f| f.reference == name)
        .or_else(|| b.footprints.iter().find(|f| f.lib_id == name))
}

/// A copy of the two-terminal footprint `template` as `reference`, its terminals on `nets`.
fn instance(template: &Footprint, reference: String, nets: (NetId, NetId)) -> Result<Footprint, String> {
    let mut numbers: Vec<&str> =
        template.pads.iter().filter(|p| !p.layers.copper().is_empty()).map(|p| p.number.as_str()).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let [first, second] = numbers[..] else {
        return Err(format!("{} does not have two terminals", template.reference));
    };
    let mut f = template.clone();
    f.uuid = new_uuid();
    f.reference = reference.clone();
    f.locked = false;
    // It is in no netlist yet, so a netlist import must keep it.
    f.attrs.board_only = true;
    f.sheet_path.clear();
    f.symbol_path.clear();
    if let Some(field) = f.field_mut("Reference") {
        field.text = reference.clone();
    }
    for p in &mut f.pads {
        p.uuid = new_uuid();
        p.net = match p.number.as_str() {
            n if n == first => nets.0,
            n if n == second => nets.1,
            _ => NetId::NONE,
        };
    }
    for g in &mut f.graphics {
        if !g.uuid.is_empty() {
            g.uuid = new_uuid();
        }
        g.net = NetId::NONE;
        if let GraphicGeom::Text { item, .. } = &mut g.geom
            && item.text == template.reference
        {
            item.text = reference.clone();
        }
    }
    for z in &mut f.zones {
        z.uuid = new_uuid();
        z.net = NetId::NONE;
    }
    for bc in &mut f.barcodes {
        bc.uuid = new_uuid();
    }
    Ok(f)
}

/// The next reference after every one with the template's prefix, pending capacitors included.
fn next_reference(b: &Board, route: &Route, template: &str) -> String {
    let prefix = template.trim_end_matches(|c: char| c.is_ascii_digit());
    let highest = b
        .footprints
        .iter()
        .chain(route.pending_footprints())
        .filter_map(|f| f.reference.strip_prefix(prefix)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", highest.saturating_add(1))
}

/// The nominated capacitor at the nearest legal position to `at`, or why it cannot be placed.
/// The nearest one clear of the onward `lanes` comes first.
fn capacitor(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    (at, heading, lanes): (Point, Option<F>, &Lanes),
    name: &str,
    nets: (NetId, NetId),
) -> Result<Footprint, String> {
    let template = nominated(b, name).ok_or_else(|| format!("no footprint '{name}' on the board"))?;
    let proto = instance(template, next_reference(b, route, &template.reference), nets)?;
    let reach = route.settings.return_via_distance;
    for &open_only in lanes.passes() {
        for p in rings(at, heading, route.via_size / 2, reach, CAPACITOR_STEP) {
            for turn in [0.0, 90.0] {
                let mut f = proto.clone();
                place_footprint_in_place(&mut f, p, template.angle + turn);
                if open_only && f.pads.iter().any(|pad| pad_prims(pad).iter().any(|x| lanes.blocked_by(x))) {
                    continue;
                }
                if fits(route, b, idx, &f) {
                    return Ok(f);
                }
            }
        }
    }
    Err(format!("{name} fits nowhere within {} mm", to_mm(reach)))
}

/// Whether `f` can stand where it is: its pads clear other nets' copper, the board edge and rule
/// areas and touch no pad or via, and its courtyard meets no other.
fn fits(route: &Route, b: &Board, idx: &CopperIndex, f: &Footprint) -> bool {
    let stack = b.copper_stack();
    for pad in &f.pads {
        let layers: Vec<LayerId> = stack.iter().copied().filter(|&l| pad.layers.contains(l)).collect();
        if layers.is_empty() {
            continue;
        }
        for prim in pad_prims(pad) {
            if route.check_item_for_net(b, idx, pad.net, (&prim, &prim), &layers, false).is_some() {
                return false;
            }
            // Same-net copper is no clearance violation, but a part cannot sit on it.
            let on_item = layers.iter().any(|&l| {
                idx.query_items(l, &prim.bbox()).into_iter().any(|j| {
                    matches!(idx.items[j as usize].item, ItemRef::Pad { .. } | ItemRef::Via(_))
                        && idx.gap_prims_item(std::slice::from_ref(&prim), l, j, 1.0) <= 0.0
                })
            });
            let on_pending_via = route.vias.iter().any(|v| {
                crate::via::span_layers_of(&stack, v.layers).iter().any(|l| layers.contains(l))
                    && gap(&prim, &Prim::cap(v.pos, v.pos, v.size / 2)) <= 0.0
            });
            if on_item || on_pending_via {
                return false;
            }
        }
    }
    let side = if f.layer == LayerId::B_CU { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
    let rings_of = |f: &Footprint| -> Vec<Prim> {
        f.courtyard(side).map_or_else(Vec::new, |c| {
            c.rings.iter().map(|r| Prim::Poly { pts: r.iter().map(|&p| P::from(p)).collect() }).collect()
        })
    };
    let mine = rings_of(f);
    !b.footprints.iter().any(|other| rings_of(other).iter().any(|o| mine.iter().any(|m| gap(m, o) <= 0.0)))
}

/// The mark of a stitching capacitor spot: a comment text at the signal via.
fn mark(b: &Board, at: Point, nets: (NetId, NetId)) -> TextItem {
    TextItem {
        uuid: new_uuid(),
        text: format!("Stitching capacitor {} / {}", b.net_name(nets.0), b.net_name(nets.1)),
        at,
        layer: LayerId::CMTS_USER,
        size: (500_000, 500_000),
        thickness: 80_000,
        ..TextItem::default()
    }
}
