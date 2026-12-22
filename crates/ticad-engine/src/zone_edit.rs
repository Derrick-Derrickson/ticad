//! Zone merge (`zone.merge`) and duplication to other layers (`zone.duplicate`)
//! (T2.463, REQ_RTE_127, REQ_RTE_128).

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use ticad_core::ops::{BoardPart, ItemRef};
use ticad_core::{new_uuid, Op};
use ticad_geom::poly::{intersection, ring_area, union, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::Zone;
use ticad_model::layer::LayerSet;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Item, ItemKind};

use crate::structure::zone_matches;
use crate::{Engine, EngineError, R};

const MIN_RING_AREA_SQ_NM: f64 = 1.0;

pub(crate) fn resolve_zones<'a>(b: &'a Board, selectors: &[String]) -> R<Vec<&'a Zone>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in selectors {
        let sel = raw.trim();
        if sel.is_empty() {
            continue;
        }
        let mut matched = false;
        for z in &b.zones {
            if zone_matches(b, z, sel) {
                matched = true;
                if seen.insert(z.uuid.clone()) {
                    out.push(z);
                }
            }
        }
        if !matched {
            return Err(EngineError(format!(
                "no zone matches '{sel}' (use a zone name, NET, NET@LAYER, or uuid prefix)"
            )));
        }
    }
    Ok(out)
}

fn zone_to_polys(z: &Zone) -> R<Polys> {
    if z.outline.is_empty() || z.outline[0].len() < 3 {
        return Err(EngineError(format!("zone '{}' has no valid outline", z.uuid)));
    }
    let rings: Vec<Vec<P>> = z
        .outline
        .iter()
        .filter(|r| r.len() >= 3)
        .map(|r| r.iter().map(|p| P::from(*p)).collect())
        .collect();
    let norm = union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
    if norm.is_empty() {
        return Err(EngineError(format!("zone '{}' has an empty outline", z.uuid)));
    }
    Ok(norm)
}

fn polys_overlap(a: &Polys, b: &Polys) -> bool {
    let inter = intersection(a.clone(), b.clone(), Rule::NonZero);
    inter
        .rings()
        .iter()
        .any(|r| ring_area(r).abs() > MIN_RING_AREA_SQ_NM)
}

fn all_zones_connected(polys: &[Polys]) -> bool {
    let n = polys.len();
    if n <= 1 {
        return true;
    }
    let mut visited = vec![false; n];
    let mut queue = VecDeque::new();
    visited[0] = true;
    queue.push_back(0);
    while let Some(i) = queue.pop_front() {
        for j in 0..n {
            if !visited[j] && polys_overlap(&polys[i], &polys[j]) {
                visited[j] = true;
                queue.push_back(j);
            }
        }
    }
    visited.into_iter().all(|v| v)
}

fn polys_to_outline(polys: &Polys) -> R<Vec<Vec<Point>>> {
    let mut outers = Vec::new();
    let mut holes = Vec::new();
    for ring in polys.rings() {
        if ring.len() < 3 {
            continue;
        }
        let area = ring_area(&ring);
        if area.abs() <= MIN_RING_AREA_SQ_NM {
            continue;
        }
        let pts: Vec<Point> = ring
            .into_iter()
            .map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm))
            .collect();
        if area > 0.0 {
            outers.push(pts);
        } else {
            holes.push(pts);
        }
    }
    if outers.len() != 1 {
        return Err(EngineError(
            "selected zones do not merge into a single connected outline".into(),
        ));
    }
    outers.extend(holes);
    Ok(outers)
}

impl Engine {
    /// Merge selected overlapping zones of the same net and layers into one zone with the
    /// union outline (preserving cut-outs) and the first zone's settings, in one commit.
    pub fn merge_zones(&mut self, selectors: &[String]) -> R<String> {
        let (merged_zone, remove_uuids, count, need_fill, updated_cutouts) = {
            let b = self.board()?;
            let zones = resolve_zones(b, selectors)?;
            if zones.len() < 2 {
                return Err(EngineError("select at least two zones to merge".into()));
            }
            let first = zones[0];
            for z in &zones[1..] {
                if z.keepout.is_some() != first.keepout.is_some() {
                    return Err(EngineError(
                        "cannot merge a copper zone with a rule area".into(),
                    ));
                }
                if z.net != first.net {
                    return Err(EngineError(format!(
                        "cannot merge zones on different nets ('{}' vs '{}')",
                        b.net_name(first.net),
                        b.net_name(z.net)
                    )));
                }
                if z.layers != first.layers {
                    return Err(EngineError(
                        "cannot merge zones on different layers".into(),
                    ));
                }
            }

            let polys: Vec<Polys> = zones
                .iter()
                .map(|z| zone_to_polys(z))
                .collect::<R<Vec<_>>>()?;
            if !all_zones_connected(&polys) {
                return Err(EngineError(
                    "selected zones are disjoint and cannot be merged".into(),
                ));
            }

            let mut acc = polys[0].clone();
            for p in &polys[1..] {
                acc = union(acc, p.clone(), Rule::NonZero);
            }
            let outline = polys_to_outline(&acc)?;

            let mut merged = first.clone();
            merged.outline = outline;
            merged.fills = Arc::new(Vec::new());
            let remove_uuids: Vec<String> =
                zones[1..].iter().map(|z| z.uuid.clone()).collect();
            let mut cutouts = b.zone_cutouts.clone();
            let mut cutouts_changed = false;
            for uuid in &remove_uuids {
                if let Some(absorbed) = cutouts.remove(uuid) {
                    cutouts.entry(merged.uuid.clone()).or_default().extend(absorbed);
                    cutouts_changed = true;
                }
            }
            let need_fill = first.keepout.is_none() && first.filled;
            (
                merged,
                remove_uuids,
                zones.len(),
                need_fill,
                cutouts_changed.then_some(cutouts),
            )
        };

        let ring_count = merged_zone.outline.len();
        let mut ops = Vec::with_capacity(2 + remove_uuids.len());
        ops.push(Op::Replace(Item::Zone(merged_zone)));
        for uuid in remove_uuids {
            ops.push(Op::Remove(ItemRef::new(ItemKind::Zone, uuid)));
        }
        if let Some(cutouts) = updated_cutouts {
            ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
        }
        let (all_ops, fill_msg) = self.with_zone_fills(ops, need_fill)?;
        self.s_mut()?.apply(all_ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();

        let fill_suffix = if need_fill {
            format!("; {fill_msg}")
        } else {
            String::new()
        };
        Ok(format!(
            "merged {count} zones into 1 ({ring_count} ring(s)){fill_suffix}. One undo step."
        ))
    }

    /// Duplicate the selected zone(s) onto `layers`, optionally assigning `net`, in one commit.
    pub fn duplicate_zone(
        &mut self,
        selectors: &[String],
        layers: &[String],
        net: Option<&str>,
    ) -> R<String> {
        if layers.is_empty() {
            return Err(EngineError("give at least one target layer".into()));
        }
        let net = net.map(str::trim).filter(|s| !s.is_empty());

        let (ops, count, need_fill) = {
            let b = self.board()?;
            let zones = resolve_zones(b, selectors)?;
            if zones.is_empty() {
                return Err(EngineError(
                    "select a zone or pass a zone selector to duplicate".into(),
                ));
            }
            let has_copper = zones.iter().any(|z| z.keepout.is_none());
            let mut target_layers = LayerSet::EMPTY;
            let mut target_layer_ids = Vec::with_capacity(layers.len());
            for name in layers {
                let id = self.layer(name)?;
                if has_copper && !b.copper_stack().contains(&id) {
                    return Err(EngineError(format!("{name} is not a copper layer")));
                }
                if !target_layers.contains(id) {
                    target_layers.insert(id);
                    target_layer_ids.push(id);
                }
            }
            let target_net = match net {
                Some(n) => {
                    if zones.iter().any(|z| z.keepout.is_some()) {
                        return Err(EngineError(
                            "cannot assign a net when duplicating a rule area".into(),
                        ));
                    }
                    let id = b.net(n).ok_or_else(|| {
                        EngineError(format!("no net '{n}' on the board"))
                    })?;
                    Some(id)
                }
                None => None,
            };

            let mut ops = Vec::with_capacity(zones.len() + 1);
            let mut cutouts = b.zone_cutouts.clone();
            let mut cutouts_changed = false;
            let mut degassing = b.zone_degassing.clone();
            let mut degas_changed = false;
            let mut steps = b.stencil_steps.clone();
            let mut steps_changed = false;
            let mut need_fill = false;
            for src in &zones {
                let mut dup = (*src).clone();
                dup.uuid = new_uuid();
                dup.layers = target_layers;
                if let Some(nid) = target_net {
                    dup.net = nid;
                }
                dup.fills = Arc::new(Vec::new());
                if dup.keepout.is_none() && dup.filled {
                    need_fill = true;
                }
                if let Some(d) = b.zone_degassing.get(&src.uuid) {
                    degassing.insert(dup.uuid.clone(), *d);
                    degas_changed = true;
                }
                if let Some(t) = b.stencil_steps.get(&src.uuid) {
                    steps.insert(dup.uuid.clone(), *t);
                    steps_changed = true;
                }
                if let Some(src_cutouts) = b.zone_cutouts.get(&src.uuid) {
                    let mut dup_cutouts = Vec::new();
                    for (_, pts) in src_cutouts {
                        for &tl in &target_layer_ids {
                            let entry = (tl, pts.clone());
                            if !dup_cutouts.contains(&entry) {
                                dup_cutouts.push(entry);
                            }
                        }
                    }
                    if !dup_cutouts.is_empty() {
                        cutouts.insert(dup.uuid.clone(), dup_cutouts);
                        cutouts_changed = true;
                    }
                }
                ops.push(Op::Add(Item::Zone(dup)));
            }
            if cutouts_changed {
                ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
            }
            if degas_changed {
                ops.push(Op::SetBoardPart(BoardPart::ZoneDegassing(degassing)));
            }
            if steps_changed {
                ops.push(Op::SetBoardPart(BoardPart::StencilSteps(steps)));
            }
            (ops, zones.len(), need_fill)
        };

        let (all_ops, fill_msg) = self.with_zone_fills(ops, need_fill)?;
        self.s_mut()?.apply(all_ops).map_err(|e| EngineError(e.0))?;
        self.scene = None;
        self.discard_route();
        self.invalidate_drc();

        let fill_suffix = if need_fill {
            format!("; {fill_msg}")
        } else {
            String::new()
        };
        Ok(format!(
            "duplicated {count} zone(s) onto {}{fill_suffix}. One undo step.",
            layers.join(", ")
        ))
    }
}
