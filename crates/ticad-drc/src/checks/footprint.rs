//! Footprint-level DRC checks: overlapping pad nets (`overlapping_pads`, REQ_RUL_110) and
//! footprint mount-type consistency (`footprint_type_mismatch`, REQ_RUL_116).

use ticad_geom::index::pad_prims;
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::gap;
use ticad_geom::ItemRef;
use ticad_model::footprint::MountType;
use ticad_model::pad::FabProperty;
use ticad_model::{Board, Footprint, LayerId, Pad, PadKind, Point};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Severity, Violation};

const FOOTPRINT_CHUNK: usize = 100;

/// Flags pads of different nets that overlap within the same footprint (net ties exempt).
pub struct OverlappingPadsCheck;

impl Check for OverlappingPadsCheck {
    fn id(&self) -> &'static str {
        "overlapping_pads"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        overlapping_pads_in(ctx.board, scope, ctx.task)
    }
}

/// Flags footprints whose `smd` / `through_hole` attribute does not match their pads.
pub struct FootprintTypeMismatchCheck;

impl Check for FootprintTypeMismatchCheck {
    fn id(&self) -> &'static str {
        "footprint_type_mismatch"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        footprint_type_mismatch_in(ctx.board, scope, ctx.task)
    }
}

/// Registers footprint DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(OverlappingPadsCheck);
    reg.register(FootprintTypeMismatchCheck);
}

pub(crate) fn is_net_tie_pair(fp: &Footprint, a: &str, b: &str) -> bool {
    fp.net_tie_groups
        .iter()
        .any(|g| g.iter().any(|n| n == a) && g.iter().any(|n| n == b))
}

/// KiCad `SameLogicalPadAs`: pads with the same non-empty number in one footprint are one logical
/// pad if either has no net, they share a net, or both are `unconnected-(`.
fn same_logical_pad(b: &Board, p1: &Pad, p2: &Pad) -> bool {
    if p1.number.is_empty() || p1.number != p2.number {
        return false;
    }
    let (n1, n2) = (b.net_name(p1.net), b.net_name(p2.net));
    p1.net.is_none()
        || p2.net.is_none()
        || p1.net == p2.net
        || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-("))
}

pub(crate) fn first_overlapping_copper_layer(b: &Board, p1: &Pad, p2: &Pad) -> Option<LayerId> {
    for l in b.copper_layers().iter() {
        if !(p1.layers.contains(l) && p2.layers.contains(l)) {
            continue;
        }
        let prims1 = pad_prims(&p1.on_layer(l));
        let prims2 = pad_prims(&p2.on_layer(l));
        if prims1
            .iter()
            .any(|a| prims2.iter().any(|c| gap(a, c) <= 0.0))
        {
            return Some(l);
        }
    }
    None
}

pub(crate) fn overlapping_pads_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            for i in 0..fp.pads.len() {
                let p1 = &fp.pads[i];
                if matches!(p1.kind, PadKind::Aperture | PadKind::NpThruHole) {
                    continue;
                }
                for j in (i + 1)..fp.pads.len() {
                    let p2 = &fp.pads[j];
                    if matches!(p2.kind, PadKind::Aperture | PadKind::NpThruHole) {
                        continue;
                    }
                    if p1.net.is_none()
                        || p2.net.is_none()
                        || p1.net == p2.net
                        || is_net_tie_pair(fp, &p1.number, &p2.number)
                        || same_logical_pad(b, p1, p2)
                    {
                        continue;
                    }
                    let Some(layer) = first_overlapping_copper_layer(b, p1, p2) else {
                        continue;
                    };
                    let pos = Point::new((p1.pos.x + p2.pos.x) / 2, (p1.pos.y + p2.pos.y) / 2);
                    if scope.is_some_and(|r| !r.contains(pos)) {
                        continue;
                    }
                    out.push(Violation::new(
                        b,
                        "overlapping_pads",
                        "overlapping pads of different nets",
                        vec![
                            ItemRef::Pad { fp: fp_idx as u32, pad: i as u32 },
                            ItemRef::Pad { fp: fp_idx as u32, pad: j as u32 },
                        ],
                        pos,
                        Some(layer),
                        None,
                        None,
                    ));
                }
            }
        }
        out
    })
}

fn skips_mount_type(p: &Pad) -> bool {
    matches!(
        p.fab_property,
        FabProperty::GlobalFiducial
            | FabProperty::LocalFiducial
            | FabProperty::Heatsink
            | FabProperty::Castellated
            | FabProperty::Mechanical
    )
}

/// Expected mount type from a footprint's pads, matching KiCad's `DRCE_FOOTPRINT_TYPE_MISMATCH` rule:
/// - Pads with `fab_property` in `GlobalFiducial`, `LocalFiducial`, `Heatsink`, `Castellated`, or
///   `Mechanical` are skipped and do not impose a mount type.
/// - Non-electrical / edge-connector / aperture pads (`NpThruHole`, `Connect`, `Aperture`, or `Smd`
///   pads with no copper layers) do not impose a mount type.
/// - Any remaining `ThruHole` pad expects `MountType::ThroughHole` (including mixed SMD + through-hole).
/// - Otherwise, at least one remaining copper `Smd` pad expects `MountType::Smd`.
/// - Footprints with `MountType::Other` (unspecified) are not flagged.
pub(crate) fn expected_mount_type(b: &Board, fp: &Footprint) -> Option<MountType> {
    let has_pth = fp
        .pads
        .iter()
        .any(|p| !skips_mount_type(p) && p.kind == PadKind::ThruHole);
    if has_pth {
        return Some(MountType::ThroughHole);
    }
    let has_copper_smd = fp.pads.iter().any(|p| {
        !skips_mount_type(p)
            && p.kind == PadKind::Smd
            && b.copper_layers().iter().any(|l| p.layers.contains(l))
    });
    if has_copper_smd {
        Some(MountType::Smd)
    } else {
        None
    }
}

pub(crate) fn footprint_type_mismatch_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            if fp.attrs.mount == MountType::Other {
                continue;
            }
            let Some(expected) = expected_mount_type(b, fp) else {
                continue;
            };
            if fp.attrs.mount == expected {
                continue;
            }
            if scope.is_some_and(|r| !r.contains(fp.pos)) {
                continue;
            }
            let rule = match (expected, fp.attrs.mount) {
                (MountType::ThroughHole, MountType::Smd) => {
                    "footprint type mismatch (expected 'Through hole'; actual 'SMD')"
                }
                (MountType::Smd, MountType::ThroughHole) => {
                    "footprint type mismatch (expected 'SMD'; actual 'Through hole')"
                }
                _ => "footprint type mismatch",
            };
            let mut v = Violation::new(
                b,
                "footprint_type_mismatch",
                rule,
                Vec::new(),
                fp.pos,
                None,
                None,
                None,
            )
            .with_severity(Severity::Warning);
            v.item_uuids = vec![fp.uuid.clone()];
            out.push(v);
        }
        out
    })
}
