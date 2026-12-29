//! Reusable via structures (REQ_RTE_115): definition from a selection (T2.543) and placement as
//! one unit on a layer change, for a single via and for a differential via pair (T3.192).
//!
//! A single-via structure is placed as it was drawn. A pair structure is turned with the pair: it
//! is taken to be drawn for a pair running towards +x (its signal vias one above the other) and is
//! rotated so that this direction is the pair's. A structure drawn at a slant runs towards the side
//! of the line through its signal vias that has the larger x; one drawn with the signal vias side
//! by side runs towards +y. The drawing is never mirrored: each leg takes the signal via on its
//! own side.

use std::collections::HashSet;

use ticad_core::new_uuid;
use ticad_geom::{gap, CopperIndex, ItemRef, Prim, P};
use ticad_model::board::{Board, Zone};
use ticad_model::group::Group;
use ticad_model::via_structure::{
    ReturnViaTemplate, SignalViaTemplate, TrackTemplate, ViaStructure, ViaStructureKind,
    VoidTemplate,
};
use ticad_model::padstack::Padstack;
use ticad_model::{LayerId, NetId, Nm, Point, Track, TrackGeom, Via};

use crate::line::{pt, F};
use crate::session::{Blocker, Outcome, Route};

fn is_return_net_name(name: &str) -> bool {
    let upper = name.trim().to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "GND" | "AGND" | "DGND" | "PGND" | "SGND" | "VSS" | "VSSA" | "VSSD" | "0V"
    ) || upper.starts_with("GND")
        || upper.starts_with("VSS")
}

fn expand_selection(b: &Board, selected_uuids: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |u: &str| {
        if seen.insert(u.to_owned()) {
            out.push(u.to_owned());
        }
    };
    for u in selected_uuids {
        if let Some(g) = b.groups.iter().find(|g| g.uuid == *u) {
            for m in &g.members {
                push_unique(m);
            }
        } else {
            push_unique(u);
        }
    }
    Ok(out)
}

/// Define a named [`ViaStructure`] from a selection of vias, short tracks and anti-pad keepout
/// zones on `b`.
pub fn define_from_selection(
    b: &Board,
    name: &str,
    selected_uuids: &[String],
) -> Result<ViaStructure, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("via structure name cannot be empty".into());
    }
    if selected_uuids.is_empty() {
        return Err(
            "selection is empty: select a signal via (or via pair) with optional return vias, tracks and anti-pad voids"
                .into(),
        );
    }

    let expanded = expand_selection(b, selected_uuids)?;
    let mut vias: Vec<&Via> = Vec::new();
    let mut tracks: Vec<&Track> = Vec::new();
    let mut voids: Vec<&Zone> = Vec::new();

    for u in &expanded {
        if let Some(v) = b.vias.by_uuid(u).and_then(|id| b.vias.get(id)) {
            vias.push(v);
        } else if let Some(t) = b.tracks.by_uuid(u).and_then(|id| b.tracks.get(id)) {
            tracks.push(t);
        } else if let Some(z) = b.zones.by_uuid(u).and_then(|id| b.zones.get(id)) {
            if z.keepout.is_some() {
                voids.push(z);
            } else {
                return Err(format!(
                    "zone '{u}' is a copper zone, not an anti-pad keepout void"
                ));
            }
        } else {
            return Err(format!(
                "selected item '{u}' is not a via, track or keepout void"
            ));
        }
    }

    if vias.is_empty() {
        return Err("selection must include at least one signal via".into());
    }

    let (signal_vias_ref, return_vias_ref) = classify_vias(b, &vias)?;
    if signal_vias_ref.is_empty() || signal_vias_ref.len() > 2 {
        return Err(format!(
            "via structure requires 1 signal via or a 2-via pair (found {})",
            signal_vias_ref.len()
        ));
    }

    let origin = if signal_vias_ref.len() == 1 {
        signal_vias_ref[0].pos
    } else {
        Point::new(
            (signal_vias_ref[0].pos.x + signal_vias_ref[1].pos.x) / 2,
            (signal_vias_ref[0].pos.y + signal_vias_ref[1].pos.y) / 2,
        )
    };

    let signal_nets: HashSet<NetId> = signal_vias_ref.iter().map(|v| v.net).collect();

    let signal_vias = signal_vias_ref
        .iter()
        .map(|v| SignalViaTemplate {
            offset: v.pos - origin,
            size: v.size,
            drill: v.drill,
            layers: v.layers,
            unused: v.unused.clone(),
            padstack: v.padstack.clone(),
        })
        .collect();

    let return_vias = return_vias_ref
        .iter()
        .map(|v| ReturnViaTemplate {
            offset: v.pos - origin,
            size: v.size,
            drill: v.drill,
            layers: v.layers,
            net_name: b.net_name(v.net).to_owned(),
            unused: v.unused.clone(),
            padstack: v.padstack.clone(),
        })
        .collect();

    let track_templates = tracks
        .iter()
        .map(|t| {
            let (start, end, mid) = match &t.geom {
                TrackGeom::Segment { a, b } => (*a - origin, *b - origin, None),
                TrackGeom::Arc { start, mid, end } => {
                    (*start - origin, *end - origin, Some(*mid - origin))
                }
            };
            let is_signal = signal_nets.contains(&t.net);
            let net_name = if is_signal {
                String::new()
            } else {
                b.net_name(t.net).to_owned()
            };
            TrackTemplate {
                start,
                end,
                mid,
                width: t.width,
                layer: t.layer,
                is_signal,
                net_name,
            }
        })
        .collect();

    let void_templates = voids
        .iter()
        .filter_map(|z| {
            let keepout = z.keepout.clone()?;
            let outer = z.outline.first()?;
            if outer.len() < 3 {
                return None;
            }
            Some(VoidTemplate {
                outline: outer.iter().map(|p| *p - origin).collect(),
                layers: z.layers,
                keepout,
            })
        })
        .collect();

    Ok(ViaStructure {
        name: name.to_owned(),
        signal_vias,
        return_vias,
        tracks: track_templates,
        voids: void_templates,
    })
}

fn classify_vias<'a>(
    b: &Board,
    vias: &[&'a Via],
) -> Result<(Vec<&'a Via>, Vec<&'a Via>), String> {
    if vias.len() == 1 {
        return Ok((vec![vias[0]], Vec::new()));
    }

    // 1. Explicit via_pair in `b.generated` whose two members are both in `vias`.
    let selected_uuids: HashSet<&str> = vias.iter().map(|v| v.uuid.as_str()).collect();
    for g in &b.generated {
        if g.kind == "via_pair"
            && g.members.len() == 2
            && selected_uuids.contains(g.members[0].as_str())
            && selected_uuids.contains(g.members[1].as_str())
        {
            let pair_set: HashSet<&str> = g.members.iter().map(String::as_str).collect();
            let sig: Vec<&Via> = vias
                .iter()
                .copied()
                .filter(|v| pair_set.contains(v.uuid.as_str()))
                .collect();
            let ret: Vec<&Via> = vias
                .iter()
                .copied()
                .filter(|v| !pair_set.contains(v.uuid.as_str()))
                .collect();
            return Ok((sig, ret));
        }
    }

    // 2. Ground/return-named nets vs signal nets.
    let (ret_named, non_ret): (Vec<&Via>, Vec<&Via>) = vias
        .iter()
        .copied()
        .partition(|v| is_return_net_name(b.net_name(v.net)));
    if !ret_named.is_empty() && !non_ret.is_empty() {
        return Ok((non_ret, ret_named));
    }

    // 3. Two vias on the two nets of a differential pair are the signal pair.
    for (i, a) in vias.iter().enumerate() {
        let name = b.net_name(a.net);
        let Some(pair) = ticad_rules::diffpair::pair_of(b, name) else { continue };
        let Some(other) = pair.other(name).and_then(|n| b.net(n)) else { continue };
        if let Some((j, c)) = vias.iter().enumerate().skip(i + 1).find(|(_, v)| v.net == other) {
            let ret = vias.iter().enumerate().filter(|&(k, _)| k != i && k != j).map(|(_, v)| *v).collect();
            return Ok((vec![a, c], ret));
        }
    }

    // 4. First selected via's net vs other nets.
    let first_net = vias[0].net;
    let same_first: Vec<&Via> = vias.iter().copied().filter(|v| v.net == first_net).collect();
    let other: Vec<&Via> = vias.iter().copied().filter(|v| v.net != first_net).collect();
    if !other.is_empty() && same_first.len() <= 2 {
        return Ok((same_first, other));
    }

    // 5. Two vias total -> treat as a pair.
    if vias.len() == 2 {
        return Ok((vec![vias[0], vias[1]], Vec::new()));
    }

    // 6. Fallback: first via is signal, rest are return.
    Ok((vec![vias[0]], vias[1..].to_vec()))
}

fn reject(what: impl Into<String>, at: Point) -> Outcome {
    Outcome::Rejected {
        blocker: Blocker {
            item: None,
            what: what.into(),
            required: 0,
            actual: 0,
            at,
        },
        furthest: at,
    }
}

fn resolve_net(b: &Board, name: &str) -> Result<NetId, String> {
    if name.is_empty() {
        return Ok(NetId::NONE);
    }
    b.net(name)
        .ok_or_else(|| format!("via structure references unknown net '{name}'"))
}

fn track_prim(t: &Track) -> Prim {
    match t.geom {
        TrackGeom::Segment { a, b } => Prim::cap(a, b, t.width / 2),
        TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, t.width / 2),
    }
}

#[derive(Clone, Copy)]
struct PrimRef<'a> {
    prim: &'a Prim,
    layers: &'a [LayerId],
    net: NetId,
    is_via: bool,
}

fn check_cross_clearance(
    b: &Board,
    res: &ticad_rules::Resolver,
    a: PrimRef<'_>,
    c: PrimRef<'_>,
    what: &str,
    at: Point,
) -> Option<Blocker> {
    if a.net == c.net {
        return None;
    }
    let subj_a = ticad_rules::Subject {
        item: if a.is_via { ItemRef::Via(u32::MAX) } else { ItemRef::Track(u32::MAX) },
        net: a.net,
        prims: std::slice::from_ref(a.prim),
    };
    let subj_c = ticad_rules::Subject {
        item: if c.is_via { ItemRef::Via(u32::MAX) } else { ItemRef::Track(u32::MAX) },
        net: c.net,
        prims: std::slice::from_ref(c.prim),
    };
    let mut max_req: Option<Nm> = None;
    for &l in a.layers {
        if c.layers.contains(&l) {
            let req = res.clearance(b, subj_a, subj_c, Some(l));
            max_req = Some(max_req.map_or(req, |m| m.max(req)));
        }
    }
    let req = max_req?;
    let g = gap(a.prim, c.prim);
    if g < req as f64 - ticad_drc::DRC_EPSILON {
        return Some(Blocker {
            item: None,
            what: what.to_owned(),
            required: req,
            actual: g.max(0.0) as Nm,
            at,
        });
    }
    None
}

fn check_void_zones(
    b: &Board,
    idx: &CopperIndex,
    stack: &[LayerId],
    legs: &[Route],
    placed_vias: &[&Via],
    placed_tracks: &[&Track],
    placed_zones: &[Zone],
) -> Option<Blocker> {
    for z in placed_zones {
        let Some(k) = &z.keepout else { continue };
        let Some(outer) = z.outline.first().filter(|r| r.len() >= 3) else {
            continue;
        };
        let poly = Prim::Poly {
            pts: outer.iter().map(|p| P::from(*p)).collect(),
        };
        let bb = poly.bbox();
        for l in z.layers.iter() {
            // 1. Existing board copper under the keepout void.
            for j in idx.query_items(l, &bb) {
                let it = &idx.items[j as usize];
                let forbidden = match it.item {
                    ItemRef::Track(_) => k.tracks,
                    ItemRef::Via(_) => k.vias,
                    ItemRef::Pad { .. } => k.pads,
                    // A fill is no obstacle: the zone filler pours again round the void.
                    _ => false,
                };
                if forbidden && idx.gap_prims_item(std::slice::from_ref(&poly), l, j, 0.0) <= 0.0 {
                    return Some(Blocker {
                        item: Some(it.item),
                        what: format!(
                            "anti-pad void forbids {} on {l}",
                            ticad_drc::describe(b, it.item)
                        ),
                        required: 0,
                        actual: 0,
                        at: it.bbox.center(),
                    });
                }
            }
            // 2. Structure's own vias and tracks under the void.
            if k.vias {
                for via in placed_vias {
                    if !crate::via::span_layers_of(stack, via.layers).contains(&l) {
                        continue;
                    }
                    let via_prim = Prim::cap(via.pos, via.pos, via.size / 2);
                    if gap(&via_prim, &poly) <= 0.0 {
                        return Some(Blocker {
                            item: None,
                            what: format!("anti-pad void forbids structure via on {l}"),
                            required: 0,
                            actual: 0,
                            at: via.pos,
                        });
                    }
                }
                for pv in legs.iter().flat_map(|r| &r.vias) {
                    if !crate::via::span_layers_of(stack, pv.layers).contains(&l) {
                        continue;
                    }
                    let pv_prim = Prim::cap(pv.pos, pv.pos, pv.size / 2);
                    if gap(&pv_prim, &poly) <= 0.0 {
                        return Some(Blocker {
                            item: None,
                            what: format!("anti-pad void forbids pending via on {l}"),
                            required: 0,
                            actual: 0,
                            at: pv.pos,
                        });
                    }
                }
            }
            if k.tracks {
                for trk in placed_tracks {
                    if trk.layer != l {
                        continue;
                    }
                    let trk_prim = track_prim(trk);
                    if gap(&trk_prim, &poly) <= 0.0 {
                        return Some(Blocker {
                            item: None,
                            what: format!("anti-pad void forbids structure track on {l}"),
                            required: 0,
                            actual: 0,
                            at: trk.endpoints().0,
                        });
                    }
                }
                for pt in legs.iter().flat_map(|r| &r.tracks) {
                    if pt.layer != l {
                        continue;
                    }
                    let pt_prim = track_prim(pt);
                    if gap(&pt_prim, &poly) <= 0.0 {
                        return Some(Blocker {
                            item: None,
                            what: format!("anti-pad void forbids pending track on {l}"),
                            required: 0,
                            actual: 0,
                            at: pt.endpoints().0,
                        });
                    }
                }
            }
        }
    }
    None
}

/// The rotation from a structure's drawn frame to the board.
#[derive(Clone, Copy)]
struct Turn {
    cos: f64,
    sin: f64,
}

impl Turn {
    const NONE: Turn = Turn { cos: 1.0, sin: 0.0 };

    /// The rotation that takes the unit vector `from` to the unit vector `to`.
    fn between(from: F, to: F) -> Turn {
        Turn { cos: from.0 * to.0 + from.1 * to.1, sin: from.0 * to.1 - from.1 * to.0 }
    }

    fn apply(self, p: Point) -> Point {
        let (x, y) = (p.x as f64, p.y as f64);
        pt((self.cos * x - self.sin * y, self.sin * x + self.cos * y))
    }

    /// `padstack` turned by this rotation. A layer shape has no angle of its own, so only a
    /// quarter turn changes one: its sides swap.
    fn padstack(self, padstack: &Padstack) -> Padstack {
        let mut out = padstack.clone();
        if self.cos.abs() < 1e-6 {
            for (_, extra) in &mut out.extra {
                for shape in [&mut extra.anti_pad, &mut extra.thermal, &mut extra.keepout].into_iter().flatten() {
                    shape.size = (shape.size.1, shape.size.0);
                }
            }
        }
        out
    }
}

/// The direction a pair structure is drawn for (see the module documentation).
fn drawn_direction(st: &ViaStructure) -> Option<F> {
    let axis = st.signal_vias[1].offset - st.signal_vias[0].offset;
    let len = (axis.x as f64).hypot(axis.y as f64);
    if len < 1.0 {
        return None;
    }
    let d = (-(axis.y as f64) / len, axis.x as f64 / len);
    let flip = if d.0.abs() < 1e-3 { d.1 < 0.0 } else { d.0 < 0.0 };
    Some(if flip { (-d.0, -d.1) } else { d })
}

/// The signal via of `st` that the signal track `t` belongs to: the one on the same side of the
/// structure's centre line.
fn signal_of(st: &ViaStructure, t: &TrackTemplate) -> usize {
    if st.signal_vias.len() < 2 {
        return 0;
    }
    let (a, c) = (st.signal_vias[0].offset, st.signal_vias[1].offset);
    let mid = t.mid.unwrap_or_else(|| Point::new((t.start.x + t.end.x) / 2, (t.start.y + t.end.y) / 2));
    let side = mid.x as f64 * (c.x - a.x) as f64 + mid.y as f64 * (c.y - a.y) as f64;
    if side.abs() < 1.0 {
        let near = |v: Point| t.start.dist(v).min(t.end.dist(v));
        usize::from(near(c) < near(a))
    } else {
        usize::from(side > 0.0)
    }
}

/// A structure's copper and voids on the board. Each via and track carries the leg that lays it;
/// the signal vias come first, and return-path items belong to leg 0.
struct Parts {
    vias: Vec<(usize, Via)>,
    tracks: Vec<(usize, Track)>,
    zones: Vec<Zone>,
}

/// `st` turned by `turn` and put at `origin`. `signal` gives the leg and net of each signal via.
/// Fails when a return net of the structure is not on the board.
fn instantiate(
    b: &Board,
    st: &ViaStructure,
    origin: Point,
    turn: Turn,
    signal: &[(usize, NetId)],
) -> Result<Parts, (String, Point)> {
    let at = |p: Point| origin + turn.apply(p);
    let via = |pos, size, drill, layers, net, unused: &ticad_model::board::UnusedLayers, padstack: &Padstack| Via {
        pos,
        size,
        drill,
        layers,
        net,
        locked: false,
        unused: unused.clone(),
        padstack: turn.padstack(padstack),
        uuid: new_uuid(),
        drill_info: Default::default(),
    };

    let mut vias: Vec<(usize, Via)> = st
        .signal_vias
        .iter()
        .zip(signal)
        .map(|(t, &(leg, net))| (leg, via(at(t.offset), t.size, t.drill, t.layers, net, &t.unused, &t.padstack)))
        .collect();
    for rv in &st.return_vias {
        let net = resolve_net(b, &rv.net_name).map_err(|msg| (msg, at(rv.offset)))?;
        vias.push((0, via(at(rv.offset), rv.size, rv.drill, rv.layers, net, &rv.unused, &rv.padstack)));
    }

    let mut tracks = Vec::with_capacity(st.tracks.len());
    for t in &st.tracks {
        let (leg, net) = if t.is_signal {
            signal[signal_of(st, t)]
        } else {
            (0, resolve_net(b, &t.net_name).map_err(|msg| (msg, at(t.start)))?)
        };
        let geom = match t.mid {
            Some(mid) => TrackGeom::Arc { start: at(t.start), mid: at(mid), end: at(t.end) },
            None => TrackGeom::Segment { a: at(t.start), b: at(t.end) },
        };
        tracks.push((leg, Track { geom, width: t.width, layer: t.layer, net, locked: false, uuid: new_uuid() }));
    }

    let zones = st
        .voids
        .iter()
        .map(|v| Zone {
            net: NetId::NONE,
            layers: v.layers,
            name: String::new(),
            priority: 0,
            outline: vec![v.outline.iter().map(|p| at(*p)).collect()],
            fills: Default::default(),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: Some(v.keepout.clone()),
            pad_connection: Default::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: new_uuid(),
        })
        .collect();

    Ok(Parts { vias, tracks, zones })
}

/// Check every part against the board, the pending items of every leg and the other parts.
fn check_parts(b: &Board, idx: &CopperIndex, legs: &[Route], parts: &Parts) -> Result<(), Blocker> {
    let res = ticad_rules::Resolver::new(b);
    let stack = b.copper_stack();
    let found = |blocker: Option<Blocker>| blocker.map_or(Ok(()), Err);
    let pending_tracks: Vec<(&Track, Prim)> = legs.iter().flat_map(|r| &r.tracks).map(|t| (t, track_prim(t))).collect();
    // A leg's own checks see its own pending vias and voids, so only the other legs' are added.
    let others = |leg: usize| legs.iter().enumerate().filter(move |&(k, _)| k != leg).map(|(_, r)| r);

    for (i, (leg, via)) in parts.vias.iter().enumerate() {
        let mut siblings: Vec<Via> =
            parts.vias.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, (_, v))| v.clone()).collect();
        siblings.extend(others(*leg).flat_map(|r| r.vias.iter().cloned()));
        legs[*leg].check_via_candidate_hits_for_net(b, idx, via, via.net, &siblings)?;
        let prim = Prim::cap(via.pos, via.pos, via.size / 2);
        let layers = crate::via::span_layers_of(&stack, via.layers);
        let me = PrimRef { prim: &prim, layers: &layers, net: via.net, is_via: true };
        let against_via = |other: &Via, what: &str| {
            let prim = Prim::cap(other.pos, other.pos, other.size / 2);
            let layers = crate::via::span_layers_of(&stack, other.layers);
            found(check_cross_clearance(b, &res, me, PrimRef { prim: &prim, layers: &layers, net: other.net, is_via: true }, what, via.pos))
        };
        for (_, other) in &parts.vias[i + 1..] {
            against_via(other, "via structure internal clearance")?;
        }
        for other in others(*leg).flat_map(|r| &r.vias) {
            against_via(other, "pending via")?;
        }
        for (t, p) in &pending_tracks {
            let them = PrimRef { prim: p, layers: std::slice::from_ref(&t.layer), net: t.net, is_via: false };
            found(check_cross_clearance(b, &res, me, them, "pending track", via.pos))?;
        }
        found(void_forbids(others(*leg).flat_map(|r| &r.zones), &prim, &layers, true))?;
    }

    for (i, (leg, trk)) in parts.tracks.iter().enumerate() {
        let prim = track_prim(trk);
        let layers = std::slice::from_ref(&trk.layer);
        found(legs[*leg].check_item_for_net(b, idx, trk.net, (&prim, &prim), layers, false))?;
        let me = PrimRef { prim: &prim, layers, net: trk.net, is_via: false };
        for (_, via) in &parts.vias {
            let via_prim = Prim::cap(via.pos, via.pos, via.size / 2);
            let via_layers = crate::via::span_layers_of(&stack, via.layers);
            let them = PrimRef { prim: &via_prim, layers: &via_layers, net: via.net, is_via: true };
            found(check_cross_clearance(b, &res, me, them, "via structure internal clearance", via.pos))?;
        }
        for (_, other) in &parts.tracks[i + 1..] {
            let p = track_prim(other);
            let them = PrimRef { prim: &p, layers: std::slice::from_ref(&other.layer), net: other.net, is_via: false };
            found(check_cross_clearance(b, &res, me, them, "via structure internal clearance", trk.endpoints().0))?;
        }
        for (t, p) in &pending_tracks {
            let them = PrimRef { prim: p, layers: std::slice::from_ref(&t.layer), net: t.net, is_via: false };
            found(check_cross_clearance(b, &res, me, them, "pending track", trk.endpoints().0))?;
        }
        for other in others(*leg).flat_map(|r| &r.vias) {
            let via_prim = Prim::cap(other.pos, other.pos, other.size / 2);
            let via_layers = crate::via::span_layers_of(&stack, other.layers);
            let them = PrimRef { prim: &via_prim, layers: &via_layers, net: other.net, is_via: true };
            found(check_cross_clearance(b, &res, me, them, "pending via", trk.endpoints().0))?;
        }
        found(void_forbids(others(*leg).flat_map(|r| &r.zones), &prim, layers, false))?;
    }

    let vias: Vec<&Via> = parts.vias.iter().map(|(_, v)| v).collect();
    let tracks: Vec<&Track> = parts.tracks.iter().map(|(_, t)| t).collect();
    found(check_void_zones(b, idx, &stack, legs, &vias, &tracks, &parts.zones))
}

/// Whether a pending void of `zones` forbids a via or track with shape `prim` on `layers`.
pub(crate) fn void_forbids<'a>(
    zones: impl IntoIterator<Item = &'a Zone>,
    prim: &Prim,
    layers: &[LayerId],
    is_via: bool,
) -> Option<Blocker> {
    zones.into_iter().find_map(|z| {
        let k = z.keepout.as_ref()?;
        let outer = z.outline.first().filter(|r| r.len() >= 3)?;
        let l = *layers.iter().find(|&&l| z.layers.contains(l))?;
        let poly = Prim::Poly { pts: outer.iter().map(|p| P::from(*p)).collect() };
        ((if is_via { k.vias } else { k.tracks }) && gap(prim, &poly) <= 0.0).then(|| Blocker {
            item: None,
            what: format!("pending rule area on {l} (no {} allowed)", if is_via { "vias" } else { "tracks" }),
            required: 0,
            actual: 0,
            at: outer[0],
        })
    })
}

/// Add the checked `parts` to the pending items of `legs` and switch every leg to `layer`: one
/// step each, with the voids on the first leg and the group, which holds everything, on the last
/// so that its members are committed before it.
fn push_parts(b: &Board, legs: &mut [Route], st: &ViaStructure, parts: Parts, layer: LayerId) {
    let members: Vec<String> = parts
        .vias
        .iter()
        .map(|(_, v)| v.uuid.clone())
        .chain(parts.tracks.iter().map(|(_, t)| t.uuid.clone()))
        .chain(parts.zones.iter().map(|z| z.uuid.clone()))
        .collect();
    let number = legs.iter().map(|r| r.groups.len()).sum::<usize>() + 1;
    let mut group = Some(Group { name: format!("{}_{number}", st.name), uuid: new_uuid(), members });
    let mut zones = parts.zones;
    let last = legs.len() - 1;
    for (i, leg) in legs.iter_mut().enumerate() {
        let tracks = parts.tracks.iter().filter(|(k, _)| *k == i).map(|(_, t)| t.clone()).collect();
        let vias = parts.vias.iter().filter(|(k, _)| *k == i).map(|(_, v)| v.clone()).collect();
        let group = if i == last { group.take() } else { None };
        leg.push_structure_batch(b, tracks, vias, std::mem::take(&mut zones), group, layer);
    }
}

fn check_span(b: &Board, st: &ViaStructure, from: LayerId, to: LayerId) -> Result<(), String> {
    let stack = b.copper_stack();
    for via in &st.signal_vias {
        let span = crate::via::span_layers_of(&stack, via.layers);
        if !span.contains(&from) || !span.contains(&to) {
            return Err(format!(
                "via structure '{}' span ({}..{}) does not connect {} to {}",
                st.name,
                b.layer_name(via.layers.0),
                b.layer_name(via.layers.1),
                b.layer_name(from),
                b.layer_name(to)
            ));
        }
    }
    Ok(())
}

/// Place a single-via [`ViaStructure`] named `structure_name` at `route.head` on a layer change
/// to `layer`. Checked as a whole: if any via, track or void violates rules, nothing is placed.
pub fn place_single_via_structure(
    route: &mut Route,
    b: &Board,
    idx: &CopperIndex,
    layer: LayerId,
    structure_name: &str,
) -> Outcome {
    let Some(st) = b.via_structures.get(structure_name) else {
        return reject(
            format!("unknown via structure '{structure_name}'"),
            route.head,
        );
    };
    if st.kind() != ViaStructureKind::Single || st.signal_vias.len() != 1 {
        return reject(
            format!(
                "via structure '{structure_name}' is a via-pair structure (use pair routing)"
            ),
            route.head,
        );
    }

    let head = route.head;
    let res = ticad_rules::Resolver::new(b);
    let via_prim = Prim::cap(head, head, 1);
    if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, route.net, layer, head, &via_prim) {
        return Outcome::Rejected { blocker, furthest: head };
    }
    if let Err(why) = check_span(b, st, route.layer, layer) {
        return reject(why, head);
    }

    let parts = match instantiate(b, st, head, Turn::NONE, &[(0, route.net)]) {
        Ok(parts) => parts,
        Err((why, at)) => return reject(why, at),
    };
    if let Err(blocker) = check_parts(b, idx, std::slice::from_ref(route), &parts) {
        return Outcome::Rejected { blocker, furthest: head };
    }

    // All checks passed: commit the whole structure as one group onto the pending route.
    push_parts(b, std::slice::from_mut(route), st, parts, layer);
    Outcome::Accepted {
        head: route.head,
        reached_pad: route.pad_at(b, route.head),
    }
}

/// A pair structure turned to a pair's direction, with its signal vias given to the legs.
pub(crate) struct PairUnit {
    st: ViaStructure,
    turn: Turn,
    /// The leg that takes each signal via.
    leg_of: [usize; 2],
    /// The signed offset (positive = left of the pair's direction) of each leg's signal via.
    lanes: [Nm; 2],
}

impl PairUnit {
    /// The structure `name` for a change from `from` to `to` of a pair running in `dir` with its
    /// legs at the signed offsets `offs`.
    pub(crate) fn new(
        b: &Board,
        name: &str,
        from: LayerId,
        to: LayerId,
        dir: F,
        offs: [Nm; 2],
    ) -> Result<PairUnit, String> {
        let st = b.via_structures.get(name).ok_or_else(|| format!("unknown via structure '{name}'"))?;
        if st.kind() != ViaStructureKind::Pair || st.signal_vias.len() != 2 {
            return Err(format!(
                "via structure '{name}' is a single-via structure: a differential pair needs a via-pair structure"
            ));
        }
        check_span(b, st, from, to)?;
        let drawn = drawn_direction(st)
            .ok_or_else(|| format!("via structure '{name}' has its two signal vias in one place"))?;
        let turn = Turn::between(drawn, dir);
        let side = |k: usize| {
            let p = turn.apply(st.signal_vias[k].offset);
            p.y as f64 * dir.0 - p.x as f64 * dir.1
        };
        let sides = [side(0), side(1)];
        let first = usize::from((sides[0] > 0.0) != (offs[0] > 0));
        let leg_of = [first, 1 - first];
        let mut lanes = [0; 2];
        for (k, &leg) in leg_of.iter().enumerate() {
            lanes[leg] = sides[k].round() as Nm;
        }
        Ok(PairUnit { st: st.clone(), turn, leg_of, lanes })
    }

    pub(crate) fn lanes(&self) -> [Nm; 2] {
        self.lanes
    }

    /// Where each leg's signal via lands with the structure at `origin`.
    pub(crate) fn signal_positions(&self, origin: Point) -> [Point; 2] {
        let mut out = [origin; 2];
        for (via, &leg) in self.st.signal_vias.iter().zip(&self.leg_of) {
            out[leg] = origin + self.turn.apply(via.offset);
        }
        out
    }

    /// Check the whole structure at `origin` and add it to the legs, which switch to `layer`; on
    /// a refusal the legs are unchanged. Returns the UUIDs of the structure's tracks.
    pub(crate) fn place(
        &self,
        b: &Board,
        idx: &CopperIndex,
        legs: &mut [Route],
        origin: Point,
        layer: LayerId,
    ) -> Result<Vec<String>, Blocker> {
        let refused = |blocker: Blocker| Blocker {
            what: format!("via structure '{}': {}", self.st.name, blocker.what),
            ..blocker
        };
        let res = ticad_rules::Resolver::new(b);
        let probe = Prim::cap(origin, origin, 1);
        for r in legs.iter() {
            if let Some(blocker) = crate::limits_region::check_permitted_layer(b, &res, r.net, layer, origin, &probe) {
                return Err(refused(blocker));
            }
        }
        let signal = self.leg_of.map(|leg| (leg, legs[leg].net));
        let parts = instantiate(b, &self.st, origin, self.turn, &signal).map_err(|(what, at)| {
            refused(Blocker { item: None, what, required: 0, actual: 0, at })
        })?;
        check_parts(b, idx, legs, &parts).map_err(refused)?;
        let tracks = parts.tracks.iter().map(|(_, t)| t.uuid.clone()).collect();
        push_parts(b, legs, &self.st, parts, layer);
        Ok(tracks)
    }
}
