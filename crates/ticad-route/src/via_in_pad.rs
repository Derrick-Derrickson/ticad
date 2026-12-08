//! Via-in-pad placement validation and fill/cap fabrication flagging (T2.488, REQ_RTE_112, REQ_RTE_113).
//!
//! Shares the `ticad_rules::Resolver::via_in_pad_policy` evaluation with DRC so interactive
//! routing accepts a via inside an SMD pad of the same net when permitted by the active design
//! rules, and flags accepted via-in-pad vias with KiCad's native `(filling yes)` / `(capping yes)`
//! protection attributes (`Protection` / `IpcType::V` or `IpcType::VII`).

use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::padstack::{IpcType, Protection};
use ticad_model::{Board, LayerId, NetId, PadKind, Point, Rect, Via};
use ticad_rules::{Ctx, Expr, Resolver, Subject, ViaInPadPolicy};
use ticad_sexpr::{parse, Sexpr};

use crate::session::Blocker;

/// Fabrication fill/cap treatment applied to a via placed inside an SMD pad (REQ_RTE_113).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViaInPadFill {
    /// IPC-4761 Type V: filled on both sides, not capped (`(filling yes) (capping no)`).
    #[default]
    Filled,
    /// IPC-4761 Type VII: filled and capped on both sides (`(filling yes) (capping yes)`).
    Capped,
}

impl ViaInPadFill {
    /// KiCad-native [`Protection`] corresponding to this fill/cap treatment.
    pub fn protection(self) -> Protection {
        match self {
            Self::Filled => IpcType::V.protection(),
            Self::Capped => IpcType::VII.protection(),
        }
    }

    /// Lowercase label for reports and diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Filled => "filled",
            Self::Capped => "capped",
        }
    }
}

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
/// rules in `b.custom_rules` first and falling back to `default_fill`.
pub fn resolve_via_in_pad_fill(
    b: &Board,
    via: &Via,
    hits: &[ViaInPadHit],
    default_fill: ViaInPadFill,
) -> ViaInPadFill {
    if hits.is_empty() || b.custom_rules.trim().is_empty() {
        return default_fill;
    }
    let wrapped = format!("(rules {})", b.custom_rules);
    let Ok(tree) = parse(&wrapped) else {
        return default_fill;
    };
    let via_probe = [Prim::cap(via.pos, via.pos, 1)];
    let via_subj = Subject {
        item: ItemRef::Via(u32::MAX),
        net: via.net,
        prims: &via_probe,
    };
    let mut resolved: Option<ViaInPadFill> = None;

    for rule in tree.children("rule") {
        if rule_disabled_or_ignored(rule) {
            continue;
        }
        let Some(fill) = rule_fill_choice(rule) else {
            continue;
        };
        if !rule_layer_matches(rule, hits, b) {
            continue;
        }
        if let Some(cond_str) = rule.child_str("condition") {
            let Ok(expr) = Expr::parse(cond_str) else {
                continue;
            };
            let matches = hits.iter().any(|hit| {
                let pad_subj = Subject {
                    item: hit.pad_item,
                    net: hit.pad_net,
                    prims: &hit.pad_prims,
                };
                let via_ctx = Ctx {
                    b,
                    a: via_subj,
                    bb: Some(pad_subj),
                    layer: Some(hit.layer),
                    cache: None,
                    maybe: None,
                };
                let pad_ctx = Ctx {
                    b,
                    a: pad_subj,
                    bb: Some(via_subj),
                    layer: Some(hit.layer),
                    cache: None,
                    maybe: None,
                };
                via_ctx.matches(&expr) || pad_ctx.matches(&expr)
            });
            if !matches {
                continue;
            }
        }
        resolved = Some(fill);
    }

    resolved.unwrap_or(default_fill)
}

/// Apply the fill/cap fabrication attribute to `via` if it is placed inside an SMD pad.
pub fn apply_via_in_pad_protection(
    b: &Board,
    via: &mut Via,
    hits: &[ViaInPadHit],
    default_fill: ViaInPadFill,
) {
    if hits.is_empty() {
        return;
    }
    let fill = resolve_via_in_pad_fill(b, via, hits, default_fill);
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

fn rule_disabled_or_ignored(rule: &Sexpr) -> bool {
    if rule
        .child_str("severity")
        .is_some_and(|s| s.eq_ignore_ascii_case("ignore"))
    {
        return true;
    }
    rule.child_str("enabled")
        .is_some_and(|s| s.eq_ignore_ascii_case("no") || s.eq_ignore_ascii_case("false"))
}

fn rule_fill_choice(rule: &Sexpr) -> Option<ViaInPadFill> {
    let mut found = None;
    for c in rule.children("constraint") {
        let Some(kind) = c.arg(0).and_then(|a| a.as_str()) else {
            continue;
        };
        if !matches!(
            kind,
            "via_in_pad" | "vias_under_smd" | "via_in_pad_fill" | "via_protection" | "via_tenting"
        ) {
            continue;
        }
        for arg in c.args().iter().skip(1) {
            if let Some(word) = arg.as_str()
                && let Some(fill) = parse_fill_word(word)
            {
                found = Some(fill);
            } else if matches!(
                arg.head(),
                Some("value" | "fill" | "protection" | "ipc" | "cap")
            ) && let Some(word) = arg.arg(0).and_then(|a| a.as_str())
                && let Some(fill) = parse_fill_word(word)
            {
                found = Some(fill);
            }
        }
    }
    found
}

fn parse_fill_word(word: &str) -> Option<ViaInPadFill> {
    match word.trim().to_ascii_lowercase().as_str() {
        "filled" | "fill" | "ipc_v" | "type_v" | "v" => Some(ViaInPadFill::Filled),
        "capped" | "cap" | "ipc_vii" | "type_vii" | "vii" => Some(ViaInPadFill::Capped),
        _ => None,
    }
}

fn rule_layer_matches(rule: &Sexpr, hits: &[ViaInPadHit], b: &Board) -> bool {
    let Some(layer_spec) = rule.child_str("layer") else {
        return true;
    };
    hits.iter().any(|h| match layer_spec {
        "*" | "all" | "any" => true,
        "outer" => h.layer == LayerId::F_CU || h.layer == LayerId::B_CU,
        "inner" => {
            h.layer.is_copper()
                && h.layer != LayerId::F_CU
                && h.layer != LayerId::B_CU
                && b.copper_layers().contains(h.layer)
        }
        name => LayerId::from_name(name) == Some(h.layer),
    })
}
