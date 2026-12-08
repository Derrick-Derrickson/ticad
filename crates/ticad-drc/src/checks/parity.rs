//! Netlist parity (`schematic_parity`, REQ_RUL_112) and footprint net (`footprint_net`,
//! REQ_BRD_212) DRC checks.
//!
//! `ticad-drc` reads no netlist files: `ticad-engine` computes the differences via
//! `plan_update` with neutral options and passes the resulting [`NetlistParity`] data into
//! [`Ctx`](crate::check::Ctx).

use std::collections::BTreeSet;

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::ItemRef;
use ticad_model::{Board, PadKind, Point};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Severity, Violation};

const FOOTPRINT_CHUNK: usize = 100;

/// A component present in the netlist but missing from the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingComponent {
    pub reference: String,
    pub lib_id: String,
    pub detail: String,
}

/// A board footprint reference (used for extra components not in the netlist).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardComponentRef {
    pub fp_idx: usize,
    pub reference: String,
}

/// A duplicate component reference in the netlist or on the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateComponent {
    pub reference: String,
    pub fp_idx: Option<usize>,
    pub detail: String,
}

/// A pad whose board net differs from the netlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadNetMismatch {
    pub fp_idx: usize,
    pub pad_idx: Option<usize>,
    pub reference: String,
    pub pad: String,
    pub board_net: String,
    pub netlist_net: String,
}

/// An attribute or footprint mismatch between a board footprint and its netlist component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeMismatch {
    pub fp_idx: usize,
    pub reference: String,
    pub attribute: String,
    pub board_value: String,
    pub netlist_value: String,
}

/// Differences between the board and the last imported netlist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetlistDiff {
    pub missing_components: Vec<MissingComponent>,
    pub extra_components: Vec<BoardComponentRef>,
    pub duplicate_components: Vec<DuplicateComponent>,
    pub pad_net_mismatches: Vec<PadNetMismatch>,
    pub attribute_mismatches: Vec<AttributeMismatch>,
    /// `(fp_idx, pad_idx)` pairs explicitly marked as no-connect in the netlist.
    pub no_connect_pads: BTreeSet<(usize, usize)>,
}

/// Precomputed netlist parity data passed from `ticad-engine` into [`Ctx`](crate::check::Ctx).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetlistParity {
    /// No netlist has been imported for this board yet.
    NoNetlist,
    /// Differences computed against the last imported netlist.
    Compared(NetlistDiff),
}

/// Reports differences between the board and the last imported netlist (REQ_RUL_112).
pub struct NetlistParityCheck;

impl Check for NetlistParityCheck {
    fn id(&self) -> &'static str {
        "schematic_parity"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        ctx.parity.is_some()
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let Some(parity) = ctx.parity else {
            return Ok(Vec::new());
        };
        parity_in(ctx.board, parity, scope, ctx.task)
    }
}

/// Reports each pad without a net and each pad with an unexpected net on placed footprints
/// (REQ_BRD_212).
pub struct FootprintNetCheck;

impl Check for FootprintNetCheck {
    fn id(&self) -> &'static str {
        "footprint_net"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        ctx.parity.is_some()
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let Some(parity) = ctx.parity else {
            return Ok(Vec::new());
        };
        footprint_net_in(ctx.board, parity, scope, ctx.task)
    }
}

/// Registers netlist parity and footprint net DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(NetlistParityCheck);
    reg.register(FootprintNetCheck);
}

fn get_fp(b: &Board, idx: usize) -> Option<&ticad_model::Footprint> {
    (idx < b.footprints.len()).then(|| &b.footprints[idx])
}

fn synthetic_violation(
    b: &Board,
    kind: &'static str,
    rule: String,
    pos: Point,
    key_id: String,
    severity: Severity,
) -> Violation {
    let mut v = Violation::new(b, kind, rule, Vec::new(), pos, None, None, None).with_severity(severity);
    v.item_uuids = vec![key_id];
    v
}

pub(crate) fn parity_in(
    b: &Board,
    parity: &NetlistParity,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if ctx.cancelled() {
        return Err(Cancelled);
    }
    let diff = match parity {
        NetlistParity::NoNetlist => {
            if scope.is_some_and(|r| !r.contains(Point::ZERO)) {
                return Ok(Vec::new());
            }
            return Ok(vec![synthetic_violation(
                b,
                "schematic_parity",
                "no netlist imported".into(),
                Point::ZERO,
                "no_netlist".into(),
                Severity::Warning,
            )]);
        }
        NetlistParity::Compared(diff) => diff,
    };

    let mut out = Vec::new();
    for m in &diff.missing_components {
        if scope.is_some_and(|r| !r.contains(Point::ZERO)) {
            continue;
        }
        let rule = if m.lib_id.is_empty() {
            format!("missing footprint {}: {}", m.reference, m.detail)
        } else {
            format!("missing footprint {} ({}): {}", m.reference, m.lib_id, m.detail)
        };
        out.push(synthetic_violation(
            b,
            "missing_footprint",
            rule,
            Point::ZERO,
            format!("missing:{}", m.reference),
            Severity::Error,
        ));
    }

    for e in &diff.extra_components {
        let Some(fp) = get_fp(b, e.fp_idx) else {
            continue;
        };
        if scope.is_some_and(|r| !r.contains(fp.pos)) {
            continue;
        }
        let rule = format!("extra footprint {} on board is not in netlist", e.reference);
        out.push(synthetic_violation(
            b,
            "extra_footprint",
            rule,
            fp.pos,
            fp.uuid.clone(),
            Severity::Error,
        ));
    }

    for d in &diff.duplicate_components {
        let (pos, key_id) = match d.fp_idx.and_then(|i| get_fp(b, i)) {
            Some(fp) => (fp.pos, fp.uuid.clone()),
            None => (Point::ZERO, format!("dup_nl:{}", d.reference)),
        };
        if scope.is_some_and(|r| !r.contains(pos)) {
            continue;
        }
        let rule = format!("duplicate component {}: {}", d.reference, d.detail);
        out.push(synthetic_violation(
            b,
            "duplicate_footprint",
            rule,
            pos,
            key_id,
            Severity::Error,
        ));
    }

    for p in &diff.pad_net_mismatches {
        let Some(fp) = get_fp(b, p.fp_idx) else {
            continue;
        };
        let (items, pos) = match p.pad_idx.and_then(|pi| fp.pads.get(pi).map(|pad| (pi, pad))) {
            Some((pi, pad)) => (vec![ItemRef::Pad { fp: p.fp_idx as u32, pad: pi as u32 }], pad.pos),
            None => (Vec::new(), fp.pos),
        };
        if scope.is_some_and(|r| !r.contains(pos)) {
            continue;
        }
        let rule = format!(
            "pad {}.{} net mismatch: board has \"{}\", netlist has \"{}\"",
            p.reference, p.pad, p.board_net, p.netlist_net
        );
        let mut v = Violation::new(b, "net_conflict", rule, items, pos, None, None, None);
        if v.item_uuids.is_empty() {
            v.item_uuids = vec![format!("pad_net:{}:{}", fp.uuid, p.pad)];
        }
        out.push(v);
    }

    for a in &diff.attribute_mismatches {
        let Some(fp) = get_fp(b, a.fp_idx) else {
            continue;
        };
        if scope.is_some_and(|r| !r.contains(fp.pos)) {
            continue;
        }
        let rule = format!(
            "{} {} mismatch: board has \"{}\", netlist has \"{}\"",
            a.reference, a.attribute, a.board_value, a.netlist_value
        );
        out.push(synthetic_violation(
            b,
            "schematic_parity",
            rule,
            fp.pos,
            format!("attr:{}:{}", fp.uuid, a.attribute),
            Severity::Error,
        ));
    }

    Ok(out)
}

pub(crate) fn footprint_net_in(
    b: &Board,
    parity: &NetlistParity,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let diff = match parity {
        NetlistParity::NoNetlist => None,
        NetlistParity::Compared(d) => Some(d),
    };
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let fp = &b.footprints[fp_idx];
            if fp.is_board_only() || fp.reference.starts_with('#') || fp.reference.is_empty() {
                continue;
            }
            let is_extra_fp = diff.is_some_and(|d| d.extra_components.iter().any(|e| e.fp_idx == fp_idx));
            for (pad_idx, pad) in fp.pads.iter().enumerate() {
                if pad.number.is_empty() || pad.kind == PadKind::NpThruHole {
                    continue;
                }
                if scope.is_some_and(|r| !r.contains(pad.pos)) {
                    continue;
                }
                let board_net = b.net_name(pad.net);
                let item = vec![ItemRef::Pad { fp: fp_idx as u32, pad: pad_idx as u32 }];
                if board_net.is_empty() {
                    let is_nc = diff.is_some_and(|d| d.no_connect_pads.contains(&(fp_idx, pad_idx)));
                    if !is_nc && !pad.number.starts_with("MP") {
                        let rule = format!("pad {}.{} has no net", fp.reference, pad.number);
                        out.push(Violation::new(b, "footprint_net", rule, item, pad.pos, None, None, None));
                    }
                    continue;
                }
                if let Some(d) = diff {
                    if let Some(m) = d.pad_net_mismatches.iter().find(|m| {
                        m.fp_idx == fp_idx
                            && (m.pad_idx == Some(pad_idx) || m.pad == pad.number)
                            && !m.board_net.is_empty()
                            && m.board_net != m.netlist_net
                    }) {
                        let rule = if m.netlist_net.is_empty() {
                            format!(
                                "pad {}.{} has unexpected net \"{}\" (not in netlist)",
                                fp.reference, pad.number, board_net
                            )
                        } else {
                            format!(
                                "pad {}.{} has unexpected net \"{}\" (netlist expects \"{}\")",
                                fp.reference, pad.number, board_net, m.netlist_net
                            )
                        };
                        out.push(Violation::new(b, "footprint_net", rule, item, pad.pos, None, None, None));
                    } else if is_extra_fp {
                        let rule = format!(
                            "pad {}.{} has unexpected net \"{}\" (footprint not in netlist)",
                            fp.reference, pad.number, board_net
                        );
                        out.push(Violation::new(b, "footprint_net", rule, item, pad.pos, None, None, None));
                    }
                }
            }
        }
        out
    })
}
