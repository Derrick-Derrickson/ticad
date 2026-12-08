//! Via-in-pad placement validation and fill/cap fabrication flagging (T2.488, REQ_RTE_112, REQ_RTE_113).
//!
//! Shares `ticad_rules::Resolver::via_in_pad_policy` and `via_in_pad_fill` with DRC so
//! interactive routing accepts a via inside an SMD pad of the same net when permitted by the
//! active design rules, and flags accepted via-in-pad vias with KiCad's native `(filling yes)` /
//! `(capping yes)` protection attributes (`Protection` / `IpcType::V` or `IpcType::VII`).

use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, NetId, PadKind, Point, Rect, Via};
use ticad_rules::{Resolver, Subject, ViaInPadPolicy};

pub use ticad_rules::ViaInPadFill;

use crate::session::Blocker;

/// An SMD pad hit by a candidate via on one of its copper layers.
#[derive(Clone, Debug, PartialEq)]
pub struct ViaInPadHit {
    pub pad_item: ItemRef,
    pub pad_net: NetId,
    pub pad_prims: Vec<Prim>,
    pub layer: LayerId,
}

/// Summary entry for a filled or capped via (used by fabrication reports and outputs).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViaInPadReportEntry {
    pub uuid: String,
    pub pos: Point,
    pub net: NetId,
    pub layers: (LayerId, LayerId),
    pub fill: ViaInPadFill,
}

/// Check whether `via` lies inside any SMD pad on its copper layers, enforcing
/// `Resolver::via_in_pad_policy` for same-net pads and rejecting foreign-net pads.
///
/// Uses the same 1 nm centre probe (`Prim::cap(via.pos, via.pos, 1)`) as
/// `ticad_drc::checks::routing_layers` so the router and DRC agree on when a via is in-pad.
///
/// Returns the list of same-net SMD pads that contain `via` (empty if `via` is not inside
/// any SMD pad).
pub fn check_via_in_pad(
    b: &Board,
    idx: &CopperIndex,
    via: &Via,
    res: &Resolver,
) -> Result<Vec<ViaInPadHit>, Blocker> {
    let stack = b.copper_stack();
    let via_layers = crate::via::span_layers_of(&stack, via.layers);
    let via_probe = [Prim::cap(via.pos, via.pos, 1)];
    let via_subj = Subject {
        item: ItemRef::Via(u32::MAX),
        net: via.net,
        prims: &via_probe,
    };
    let pt_box = Rect::from_points(via.pos, via.pos);
    let mut hits = Vec::new();

    for &layer in &via_layers {
        for cand_id in idx.query_items(layer, &pt_box) {
            let cand = &idx.items[cand_id as usize];
            let ItemRef::Pad { fp, pad } = cand.item else {
                continue;
            };
            let Some(fp_ref) = b.footprints.nth(fp as usize) else {
                continue;
            };
            let Some(pad_ref) = fp_ref.pads.get(pad as usize) else {
                continue;
            };
            if pad_ref.kind != PadKind::Smd {
                continue;
            }
            let inside = cand
                .prims
                .iter()
                .any(|p| gap(p, &via_probe[0]) <= ticad_drc::DRC_EPSILON);
            if !inside {
                continue;
            }
            if pad_ref.net != via.net {
                return Err(Blocker {
                    item: Some(cand.item),
                    what: format!("{} on {layer} (different net)", ticad_drc::describe(b, cand.item)),
                    required: 0,
                    actual: 0,
                    at: via.pos,
                });
            }
            let pad_subj = Subject {
                item: cand.item,
                net: pad_ref.net,
                prims: &cand.prims,
            };
            if let Some((ViaInPadPolicy::Forbid, rule, _sev)) =
                res.via_in_pad_policy(b, via_subj, pad_subj, layer)
            {
                return Err(Blocker {
                    item: Some(cand.item),
                    what: format!("via in SMD pad forbidden by rule '{rule}' on {layer}"),
                    required: 0,
                    actual: 0,
                    at: via.pos,
                });
            }
            hits.push(ViaInPadHit {
                pad_item: cand.item,
                pad_net: pad_ref.net,
                pad_prims: cand.prims.clone(),
                layer,
            });
        }
    }

    Ok(hits)
}

/// Resolve whether a via-in-pad should be flagged `Filled` or `Capped`, consulting matching
/// rules via `res.via_in_pad_fill` first and falling back to `default_fill`.
pub fn resolve_via_in_pad_fill(
    b: &Board,
    via: &Via,
    hits: &[ViaInPadHit],
    res: &Resolver,
    default_fill: ViaInPadFill,
) -> ViaInPadFill {
    if hits.is_empty() {
        return default_fill;
    }
    let via_probe = [Prim::cap(via.pos, via.pos, 1)];
    let via_subj = Subject {
        item: ItemRef::Via(u32::MAX),
        net: via.net,
        prims: &via_probe,
    };
    let mut resolved = None;
    for hit in hits {
        let pad_subj = Subject {
            item: hit.pad_item,
            net: hit.pad_net,
            prims: &hit.pad_prims,
        };
        if let Some(fill) = res.via_in_pad_fill(b, via_subj, pad_subj, hit.layer) {
            resolved = Some(fill);
        }
    }
    resolved.unwrap_or(default_fill)
}

/// Apply the fill/cap fabrication attribute to `via` if it is placed inside an SMD pad.
pub fn apply_via_in_pad_protection(
    b: &Board,
    via: &mut Via,
    hits: &[ViaInPadHit],
    res: &Resolver,
    default_fill: ViaInPadFill,
) {
    if hits.is_empty() {
        return;
    }
    let fill = resolve_via_in_pad_fill(b, via, hits, res, default_fill);
    via.padstack.protection = fill.protection();
}

/// Returns `Some(ViaInPadFill)` if `via` is flagged as filled or capped.
pub fn via_fill_status(via: &Via) -> Option<ViaInPadFill> {
    let sides = [via.padstack.protection.top, via.padstack.protection.bottom];
    if sides.iter().flatten().any(|s| s.capped) {
        Some(ViaInPadFill::Capped)
    } else if sides.iter().flatten().any(|s| s.filled) {
        Some(ViaInPadFill::Filled)
    } else {
        None
    }
}

/// List every via on `b` flagged for fill or cap, in board order, for fabrication outputs and reports.
pub fn list_filled_or_capped_vias(b: &Board) -> Vec<ViaInPadReportEntry> {
    b.vias
        .iter()
        .filter_map(|v| {
            let fill = via_fill_status(v)?;
            Some(ViaInPadReportEntry {
                uuid: v.uuid.clone(),
                pos: v.pos,
                net: v.net,
                layers: v.layers,
                fill,
            })
        })
        .collect()
}
