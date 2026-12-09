//! Solder mask and solder paste opening checks (ARCH_DRC_004):
//! - SMD pad with no solder mask opening (`missing_mask_opening`, REQ_RUL_082)
//! - SMD pad with no solder paste opening (`missing_paste_opening`, REQ_RUL_083)
//! - Paste opening on an unmarked through-hole pad (`through_hole_paste`, REQ_RUL_084)
//!
//! Uses [`ticad_rules::Resolver::mask_opening`] and [`ticad_rules::Resolver::paste_opening`] so
//! checks and Gerber writers read the exact same resolved openings.

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::{Board, Footprint, LayerId, Pad, PadKind};
use ticad_rules::{Resolver, Side};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Severity, Violation};

const FOOTPRINT_CHUNK: usize = 100;

const OUTER_SIDES: [(LayerId, Side, LayerId, LayerId); 2] = [
    (LayerId::F_CU, Side::Top, LayerId::F_MASK, LayerId::F_PASTE),
    (LayerId::B_CU, Side::Bottom, LayerId::B_MASK, LayerId::B_PASTE),
];

/// Flags SMD pads that have no solder mask opening on their copper side (REQ_RUL_082).
pub struct MissingMaskOpeningCheck;

impl Check for MissingMaskOpeningCheck {
    fn id(&self) -> &'static str {
        "missing_mask_opening"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        missing_smd_opening_in(ctx.board, scope, ctx.task, OpeningKind::Mask)
    }
}

/// Flags SMD pads that have no solder paste opening on their copper side (REQ_RUL_083).
pub struct MissingPasteOpeningCheck;

impl Check for MissingPasteOpeningCheck {
    fn id(&self) -> &'static str {
        "missing_paste_opening"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        missing_smd_opening_in(ctx.board, scope, ctx.task, OpeningKind::Paste)
    }
}

/// Flags through-hole pads with a paste opening when not marked to receive paste (REQ_RUL_084).
pub struct ThroughHolePasteCheck;

impl Check for ThroughHolePasteCheck {
    fn id(&self) -> &'static str {
        "through_hole_paste"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        through_hole_paste_in(ctx.board, scope, ctx.task)
    }
}

/// Registers mask/paste opening DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(MissingMaskOpeningCheck);
    reg.register(MissingPasteOpeningCheck);
    reg.register(ThroughHolePasteCheck);
}

#[derive(Clone, Copy)]
enum OpeningKind {
    Mask,
    Paste,
}

fn missing_smd_opening_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
    kind: OpeningKind,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let (check_id, rule_msg) = match kind {
        OpeningKind::Mask => ("missing_mask_opening", "SMD pad has no solder mask opening"),
        OpeningKind::Paste => ("missing_paste_opening", "SMD pad has no solder paste opening"),
    };
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            for (pad_idx, p) in fp.pads.iter().enumerate() {
                if p.kind != PadKind::Smd || scope.is_some_and(|r| !r.contains(p.pos)) {
                    continue;
                }
                let item = ItemRef::Pad {
                    fp: fp_idx as u32,
                    pad: pad_idx as u32,
                };
                for (cu, side, mask_layer, paste_layer) in OUTER_SIDES {
                    if !p.layers.contains(cu) {
                        continue;
                    }
                    let (empty, layer) = match kind {
                        OpeningKind::Mask => (res.mask_opening(b, item, side).is_empty(), mask_layer),
                        OpeningKind::Paste => (
                            res.paste_opening(b, item, side).is_empty()
                                && res.window_pane_paste_opening(b, item, side).is_empty(),
                            paste_layer,
                        ),
                    };
                    if empty {
                        let mut v = Violation::new(
                            b,
                            check_id,
                            rule_msg,
                            vec![item],
                            p.pos,
                            Some(layer),
                            None,
                            None,
                        );
                        if matches!(kind, OpeningKind::Paste) {
                            v = v.with_severity(Severity::Warning);
                        }
                        out.push(v);
                    }
                }
            }
        }
        out
    })
}

fn is_marked_for_paste(fp: &Footprint, p: &Pad, side: Side) -> bool {
    match side {
        Side::Top => p.mask_paste.paste_on.front.or(fp.mask_paste.paste_on.front) == Some(true),
        Side::Bottom => p.mask_paste.paste_on.back.or(fp.mask_paste.paste_on.back) == Some(true),
    }
}

fn through_hole_paste_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            for (pad_idx, p) in fp.pads.iter().enumerate() {
                if !matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole)
                    || scope.is_some_and(|r| !r.contains(p.pos))
                {
                    continue;
                }
                let item = ItemRef::Pad {
                    fp: fp_idx as u32,
                    pad: pad_idx as u32,
                };
                for (_, side, _, paste_layer) in OUTER_SIDES {
                    if !res.paste_opening(b, item, side).is_empty() && !is_marked_for_paste(fp, p, side) {
                        out.push(Violation::new(
                            b,
                            "through_hole_paste",
                            "through-hole pad has solder paste opening without paste mark",
                            vec![item],
                            p.pos,
                            Some(paste_layer),
                            None,
                            None,
                        ));
                    }
                }
            }
        }
        out
    })
}
