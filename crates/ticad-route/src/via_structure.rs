//! Reusable via structures: definition from selection and whole-unit placement on layer change
//! (T2.543, groundwork for REQ_RTE_115).

use std::collections::HashSet;

use ticad_core::new_uuid;
use ticad_geom::{gap, CopperIndex, ItemRef, Prim, P};
use ticad_model::board::{Board, Zone};
use ticad_model::group::Group;
use ticad_model::via_structure::{
    ReturnViaTemplate, SignalViaTemplate, TrackTemplate, ViaStructure, ViaStructureKind,
    VoidTemplate,
};
use ticad_model::{LayerId, NetId, Nm, Point, Track, TrackGeom, Via};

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

    // 3. First selected via's net vs other nets.
    let first_net = vias[0].net;
    let same_first: Vec<&Via> = vias.iter().copied().filter(|v| v.net == first_net).collect();
    let other: Vec<&Via> = vias.iter().copied().filter(|v| v.net != first_net).collect();
    if !other.is_empty() && same_first.len() <= 2 {
        return Ok((same_first, other));
    }

    // 4. Two vias total -> treat as a pair.
    if vias.len() == 2 {
        return Ok((vec![vias[0], vias[1]], Vec::new()));
    }

    // 5. Fallback: first via is signal, rest are return.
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
    route: &Route,
    placed_vias: &[Via],
    placed_tracks: &[Track],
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
                    ItemRef::ZoneFill { .. } => k.copperpour,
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
                for pv in &route.vias {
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
                for pt in &route.tracks {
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

    let res = ticad_rules::Resolver::new(b);
    {
        let via_prim = Prim::cap(route.head, route.head, 1);
        if let Some(blocker) = crate::limits_region::check_permitted_layer(
            b,
            &res,
            route.net,
            layer,
            route.head,
            &via_prim,
        ) {
            return Outcome::Rejected {
                blocker,
                furthest: route.head,
            };
        }
    }

    let stack = b.copper_stack();
    let sig_tmpl = &st.signal_vias[0];
    let sig_span = crate::via::span_layers_of(&stack, sig_tmpl.layers);
    if !sig_span.contains(&route.layer) || !sig_span.contains(&layer) {
        return reject(
            format!(
                "via structure '{structure_name}' span ({}..{}) does not connect {} to {}",
                b.layer_name(sig_tmpl.layers.0),
                b.layer_name(sig_tmpl.layers.1),
                b.layer_name(route.layer),
                b.layer_name(layer)
            ),
            route.head,
        );
    }

    let pos = route.head;
    let sig_via = Via {
        pos: pos + sig_tmpl.offset,
        size: sig_tmpl.size,
        drill: sig_tmpl.drill,
        layers: sig_tmpl.layers,
        net: route.net,
        locked: false,
        unused: sig_tmpl.unused.clone(),
        padstack: sig_tmpl.padstack.clone(),
        uuid: new_uuid(),
        drill_info: Default::default(),
    };

    let mut placed_vias = vec![sig_via];
    for rv in &st.return_vias {
        let rv_net = match resolve_net(b, &rv.net_name) {
            Ok(n) => n,
            Err(msg) => return reject(msg, pos + rv.offset),
        };
        placed_vias.push(Via {
            pos: pos + rv.offset,
            size: rv.size,
            drill: rv.drill,
            layers: rv.layers,
            net: rv_net,
            locked: false,
            unused: rv.unused.clone(),
            padstack: rv.padstack.clone(),
            uuid: new_uuid(),
            drill_info: Default::default(),
        });
    }

    let mut placed_tracks = Vec::with_capacity(st.tracks.len());
    for t in &st.tracks {
        let t_net = if t.is_signal {
            route.net
        } else {
            match resolve_net(b, &t.net_name) {
                Ok(n) => n,
                Err(msg) => return reject(msg, pos + t.start),
            }
        };
        let geom = match t.mid {
            Some(mid) => TrackGeom::Arc {
                start: pos + t.start,
                mid: pos + mid,
                end: pos + t.end,
            },
            None => TrackGeom::Segment {
                a: pos + t.start,
                b: pos + t.end,
            },
        };
        placed_tracks.push(Track {
            geom,
            width: t.width,
            layer: t.layer,
            net: t_net,
            locked: false,
            uuid: new_uuid(),
        });
    }

    let mut placed_zones = Vec::with_capacity(st.voids.len());
    for v in &st.voids {
        placed_zones.push(Zone {
            net: NetId::NONE,
            layers: v.layers,
            name: String::new(),
            priority: 0,
            outline: vec![v.outline.iter().map(|p| pos + *p).collect()],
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
        });
    }

    // Check every via in the structure against the board, pending route items, and sibling vias.
    for (i, via) in placed_vias.iter().enumerate() {
        let others: Vec<Via> = placed_vias
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(_, v)| v.clone())
            .collect();
        if let Err(blocker) = route.check_via_candidate_hits_for_net(b, idx, via, via.net, &others)
        {
            return Outcome::Rejected {
                blocker,
                furthest: route.head,
            };
        }
        let via_prim = Prim::cap(via.pos, via.pos, via.size / 2);
        let via_layers = crate::via::span_layers_of(&stack, via.layers);
        for (j, other) in placed_vias.iter().enumerate() {
            if j <= i {
                continue;
            }
            let other_prim = Prim::cap(other.pos, other.pos, other.size / 2);
            let other_layers = crate::via::span_layers_of(&stack, other.layers);
            if let Some(blocker) = check_cross_clearance(
                b,
                &res,
                PrimRef { prim: &via_prim, layers: &via_layers, net: via.net, is_via: true },
                PrimRef { prim: &other_prim, layers: &other_layers, net: other.net, is_via: true },
                "via structure internal clearance",
                via.pos,
            ) {
                return Outcome::Rejected {
                    blocker,
                    furthest: route.head,
                };
            }
        }
        for pt in &route.tracks {
            let pt_prim = track_prim(pt);
            if let Some(blocker) = check_cross_clearance(
                b,
                &res,
                PrimRef { prim: &via_prim, layers: &via_layers, net: via.net, is_via: true },
                PrimRef { prim: &pt_prim, layers: &[pt.layer], net: pt.net, is_via: false },
                "pending track",
                via.pos,
            ) {
                return Outcome::Rejected {
                    blocker,
                    furthest: route.head,
                };
            }
        }
    }

    // Check every track in the structure against the board, pending route items, and sibling items.
    for (i, trk) in placed_tracks.iter().enumerate() {
        let trk_prim = track_prim(trk);
        if let Some(blocker) =
            route.check_item_for_net(b, idx, trk.net, (&trk_prim, &trk_prim), &[trk.layer], false)
        {
            return Outcome::Rejected {
                blocker,
                furthest: route.head,
            };
        }
        for via in &placed_vias {
            let via_prim = Prim::cap(via.pos, via.pos, via.size / 2);
            let via_layers = crate::via::span_layers_of(&stack, via.layers);
            if let Some(blocker) = check_cross_clearance(
                b,
                &res,
                PrimRef { prim: &trk_prim, layers: &[trk.layer], net: trk.net, is_via: false },
                PrimRef { prim: &via_prim, layers: &via_layers, net: via.net, is_via: true },
                "via structure internal clearance",
                via.pos,
            ) {
                return Outcome::Rejected {
                    blocker,
                    furthest: route.head,
                };
            }
        }
        for (j, other) in placed_tracks.iter().enumerate() {
            if j <= i {
                continue;
            }
            let other_prim = track_prim(other);
            if let Some(blocker) = check_cross_clearance(
                b,
                &res,
                PrimRef { prim: &trk_prim, layers: &[trk.layer], net: trk.net, is_via: false },
                PrimRef { prim: &other_prim, layers: &[other.layer], net: other.net, is_via: false },
                "via structure internal clearance",
                trk.endpoints().0,
            ) {
                return Outcome::Rejected {
                    blocker,
                    furthest: route.head,
                };
            }
        }
        for pt in &route.tracks {
            let pt_prim = track_prim(pt);
            if let Some(blocker) = check_cross_clearance(
                b,
                &res,
                PrimRef { prim: &trk_prim, layers: &[trk.layer], net: trk.net, is_via: false },
                PrimRef { prim: &pt_prim, layers: &[pt.layer], net: pt.net, is_via: false },
                "pending track",
                trk.endpoints().0,
            ) {
                return Outcome::Rejected {
                    blocker,
                    furthest: route.head,
                };
            }
        }
    }

    // Check every anti-pad void zone against existing copper, structure items, and pending items.
    if let Some(blocker) = check_void_zones(
        b,
        idx,
        &stack,
        route,
        &placed_vias,
        &placed_tracks,
        &placed_zones,
    ) {
        return Outcome::Rejected {
            blocker,
            furthest: route.head,
        };
    }

    // All checks passed: commit the whole structure as one group onto the pending route.
    let mut members = Vec::with_capacity(
        placed_vias.len() + placed_tracks.len() + placed_zones.len(),
    );
    members.extend(placed_vias.iter().map(|v| v.uuid.clone()));
    members.extend(placed_tracks.iter().map(|t| t.uuid.clone()));
    members.extend(placed_zones.iter().map(|z| z.uuid.clone()));

    let group = Group {
        name: format!("{}_{}", st.name, route.groups.len() + 1),
        uuid: new_uuid(),
        members,
    };

    route.push_structure_batch(b, placed_tracks, placed_vias, placed_zones, group, layer);
    Outcome::Accepted {
        head: route.head,
        reached_pad: route.pad_at(b, route.head),
    }
}
