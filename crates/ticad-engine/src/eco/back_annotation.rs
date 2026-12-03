//! Back-annotation change list (REQ_LIB_160, REQ_BRD_136, REQ_BRD_182).
//!
//! Compares a board [`Snapshot`] against the last imported [`Netlist`] and collects board-side
//! changes to reference designator, footprint assignment, value, user fields, pad nets, and logged
//! pin/gate swaps, keyed by persistent symbol path.

use crate::structure::{NetComp, Netlist};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use ticad_core::ops::BoardPart;
use ticad_core::{Op, Snapshot};
use ticad_model::swap_log::{SwapKind, SwapLogEntry};
use ticad_model::Board;
use ticad_sexpr::Sexpr;

/// Typed board-side change to send back to the schematic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackAnnotationKind {
    Reference {
        old_ref: String,
        new_ref: String,
    },
    Footprint {
        reference: String,
        old_footprint: String,
        new_footprint: String,
    },
    Value {
        reference: String,
        old_value: String,
        new_value: String,
    },
    Field {
        reference: String,
        name: String,
        old_value: Option<String>,
        new_value: String,
    },
    Net {
        reference: String,
        pad: String,
        old_net: String,
        new_net: String,
    },
    PinSwap {
        reference: String,
        pin_a: String,
        pin_b: String,
        net_a: String,
        net_b: String,
    },
    GateSwap {
        reference: String,
        gate_a: String,
        gate_b: String,
        pins: Vec<(String, String)>,
    },
}

/// One back-annotation change keyed by persistent `symbol_path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackAnnotationChange {
    pub symbol_path: String,
    pub kind: BackAnnotationKind,
}

impl BackAnnotationChange {
    fn kind_rank(&self) -> u8 {
        match &self.kind {
            BackAnnotationKind::Reference { .. } => 0,
            BackAnnotationKind::Footprint { .. } => 1,
            BackAnnotationKind::Value { .. } => 2,
            BackAnnotationKind::Field { .. } => 3,
            BackAnnotationKind::Net { .. } => 4,
            BackAnnotationKind::PinSwap { .. } => 5,
            BackAnnotationKind::GateSwap { .. } => 6,
        }
    }

    fn secondary_key(&self) -> String {
        match &self.kind {
            BackAnnotationKind::Reference { new_ref, .. } => new_ref.clone(),
            BackAnnotationKind::Footprint { new_footprint, .. } => new_footprint.clone(),
            BackAnnotationKind::Value { new_value, .. } => new_value.clone(),
            BackAnnotationKind::Field { name, .. } => name.clone(),
            BackAnnotationKind::Net { pad, .. } => pad.clone(),
            BackAnnotationKind::PinSwap { .. } | BackAnnotationKind::GateSwap { .. } => String::new(),
        }
    }

    /// Human-readable one-line summary for interactive review.
    pub fn describe(&self) -> String {
        match &self.kind {
            BackAnnotationKind::Reference { old_ref, new_ref } => {
                format!("reference: {old_ref} -> {new_ref}")
            }
            BackAnnotationKind::Footprint {
                reference,
                old_footprint,
                new_footprint,
            } => {
                format!("footprint {reference}: {old_footprint} -> {new_footprint}")
            }
            BackAnnotationKind::Value {
                reference,
                old_value,
                new_value,
            } => {
                format!("value {reference}: \"{old_value}\" -> \"{new_value}\"")
            }
            BackAnnotationKind::Field {
                reference,
                name,
                old_value,
                new_value,
            } => match old_value {
                Some(old) => format!("field {reference}.{name}: \"{old}\" -> \"{new_value}\""),
                None => format!("field {reference}.{name}: (none) -> \"{new_value}\""),
            },
            BackAnnotationKind::Net {
                reference,
                pad,
                old_net,
                new_net,
            } => {
                format!("net {reference}.{pad}: \"{old_net}\" -> \"{new_net}\"")
            }
            BackAnnotationKind::PinSwap {
                reference,
                pin_a,
                pin_b,
                net_a,
                net_b,
            } => {
                format!("pin swap {reference}: {pin_a} ({net_a}) <-> {pin_b} ({net_b})")
            }
            BackAnnotationKind::GateSwap {
                reference,
                gate_a,
                gate_b,
                pins,
            } => {
                let pairs: Vec<String> = pins.iter().map(|(a, b)| format!("{a}<->{b}")).collect();
                if pairs.is_empty() {
                    format!("gate swap {reference}: {gate_a} <-> {gate_b}")
                } else {
                    format!(
                        "gate swap {reference}: {gate_a} <-> {gate_b} ({})",
                        pairs.join(", ")
                    )
                }
            }
        }
    }
}

/// Complete back-annotation change list produced by [`back_annotation`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeList {
    pub changes: Vec<BackAnnotationChange>,
}

impl ChangeList {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    /// Format the change list as a human-readable review summary.
    pub fn format_review(&self) -> String {
        if self.changes.is_empty() {
            return "no back-annotation changes".to_owned();
        }
        let mut out = format!("{} back-annotation change(s):", self.changes.len());
        for c in &self.changes {
            let _ = write!(out, "\n  [{}] {}", c.symbol_path, c.describe());
        }
        out
    }

    /// Format the change list in the documented S-expression back-annotation text format.
    pub fn to_back_annotation_text(&self) -> String {
        let mut out = String::from("(ticad_back_annotation (version 1)");
        for c in &self.changes {
            out.push_str("\n  ");
            out.push_str(&ticad_sexpr::to_compact(&change_to_sexpr(c)));
        }
        out.push_str(")\n");
        out
    }
}

fn kv(key: &str, val: &str) -> Sexpr {
    Sexpr::List(vec![Sexpr::Atom(key.into()), Sexpr::Str(val.into())])
}

fn change_to_sexpr(c: &BackAnnotationChange) -> Sexpr {
    let mut nodes = vec![
        Sexpr::Atom("change".into()),
        kv("symbol_path", &c.symbol_path),
    ];
    match &c.kind {
        BackAnnotationKind::Reference { old_ref, new_ref } => {
            nodes.push(kv("ref", new_ref));
            nodes.push(kv("kind", "reference"));
            nodes.push(kv("from", old_ref));
            nodes.push(kv("to", new_ref));
        }
        BackAnnotationKind::Footprint {
            reference,
            old_footprint,
            new_footprint,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "footprint"));
            nodes.push(kv("from", old_footprint));
            nodes.push(kv("to", new_footprint));
        }
        BackAnnotationKind::Value {
            reference,
            old_value,
            new_value,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "value"));
            nodes.push(kv("from", old_value));
            nodes.push(kv("to", new_value));
        }
        BackAnnotationKind::Field {
            reference,
            name,
            old_value,
            new_value,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "field"));
            nodes.push(kv("name", name));
            if let Some(old) = old_value {
                nodes.push(kv("from", old));
            }
            nodes.push(kv("to", new_value));
        }
        BackAnnotationKind::Net {
            reference,
            pad,
            old_net,
            new_net,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "net"));
            nodes.push(kv("pad", pad));
            nodes.push(kv("from", old_net));
            nodes.push(kv("to", new_net));
        }
        BackAnnotationKind::PinSwap {
            reference,
            pin_a,
            pin_b,
            net_a,
            net_b,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "pin_swap"));
            nodes.push(kv("pin_a", pin_a));
            nodes.push(kv("pin_b", pin_b));
            nodes.push(kv("net_a", net_a));
            nodes.push(kv("net_b", net_b));
        }
        BackAnnotationKind::GateSwap {
            reference,
            gate_a,
            gate_b,
            pins,
        } => {
            nodes.push(kv("ref", reference));
            nodes.push(kv("kind", "gate_swap"));
            nodes.push(kv("gate_a", gate_a));
            nodes.push(kv("gate_b", gate_b));
            if !pins.is_empty() {
                let mut pnodes = vec![Sexpr::Atom("pins".into())];
                for (a, b) in pins {
                    pnodes.push(Sexpr::List(vec![Sexpr::Str(a.clone()), Sexpr::Str(b.clone())]));
                }
                nodes.push(Sexpr::List(pnodes));
            }
        }
    }
    Sexpr::List(nodes)
}

/// Build an [`Op`] that appends `entry` to `board.swap_log` in the current commit so that
/// undoing the commit removes the log entry automatically.
pub fn append_swap_op(board: &Board, entry: SwapLogEntry) -> Op {
    let mut next = board.swap_log.clone();
    next.push(entry);
    Op::SetBoardPart(BoardPart::SwapLog(next))
}

fn collect_swap_changes(board: &Board, changes: &mut Vec<BackAnnotationChange>) {
    for entry in &board.swap_log {
        let kind = match &entry.kind {
            SwapKind::Pin {
                pin_a,
                pin_b,
                net_a,
                net_b,
            } => BackAnnotationKind::PinSwap {
                reference: entry.reference.clone(),
                pin_a: pin_a.clone(),
                pin_b: pin_b.clone(),
                net_a: net_a.clone(),
                net_b: net_b.clone(),
            },
            SwapKind::Gate {
                gate_a,
                gate_b,
                pins,
            } => BackAnnotationKind::GateSwap {
                reference: entry.reference.clone(),
                gate_a: gate_a.clone(),
                gate_b: gate_b.clone(),
                pins: pins.clone(),
            },
        };
        changes.push(BackAnnotationChange {
            symbol_path: entry.symbol_path.clone(),
            kind,
        });
    }
}

/// Collect only logged pin and gate swaps when no previously imported netlist is available.
pub fn back_annotation_swaps_only(snapshot: &Snapshot) -> ChangeList {
    let mut changes = Vec::new();
    collect_swap_changes(&snapshot.board, &mut changes);
    sort_changes(&mut changes);
    ChangeList { changes }
}

/// Compare the board in `snapshot` against the last imported `netlist` and return all
/// board-side changes (reference, footprint, value, user fields, pad nets) plus logged pin and
/// gate swaps, keyed by symbol path.
pub fn back_annotation(snapshot: &Snapshot, netlist: &Netlist) -> ChangeList {
    let board = &snapshot.board;
    let mut changes = Vec::new();

    let mut by_path: HashMap<&str, usize> = HashMap::new();
    let mut by_ref: HashMap<&str, usize> = HashMap::new();
    for (idx, c) in netlist.comps.iter().enumerate() {
        if !c.symbol_path.is_empty() {
            by_path.entry(c.symbol_path.as_str()).or_insert(idx);
        }
        by_ref.entry(c.reference.as_str()).or_insert(idx);
    }

    let mut matched_comps: BTreeSet<usize> = BTreeSet::new();
    let mut fp_matches: Vec<(usize, &NetComp)> = Vec::new();
    for (fi, fp) in board.footprints.iter().enumerate() {
        if fp.is_board_only() || fp.reference.starts_with('#') || fp.reference.is_empty() {
            continue;
        }
        if !fp.symbol_path.is_empty()
            && let Some(&ci) = by_path.get(fp.symbol_path.as_str())
        {
            matched_comps.insert(ci);
            fp_matches.push((fi, &netlist.comps[ci]));
        }
    }
    for (fi, fp) in board.footprints.iter().enumerate() {
        if fp.is_board_only() || fp.reference.starts_with('#') || fp.reference.is_empty() {
            continue;
        }
        if fp_matches.iter().any(|(idx, _)| *idx == fi) {
            continue;
        }
        if let Some(&ci) = by_ref.get(fp.reference.as_str())
            && !matched_comps.contains(&ci)
        {
            matched_comps.insert(ci);
            fp_matches.push((fi, &netlist.comps[ci]));
        }
    }

    for (fi, comp) in fp_matches {
        let fp = &board.footprints[fi];
        let key = if !fp.symbol_path.is_empty() {
            fp.symbol_path.clone()
        } else if !comp.symbol_path.is_empty() {
            comp.symbol_path.clone()
        } else {
            fp.reference.clone()
        };

        if fp.reference != comp.reference {
            changes.push(BackAnnotationChange {
                symbol_path: key.clone(),
                kind: BackAnnotationKind::Reference {
                    old_ref: comp.reference.clone(),
                    new_ref: fp.reference.clone(),
                },
            });
        }

        if fp.lib_id != comp.footprint {
            changes.push(BackAnnotationChange {
                symbol_path: key.clone(),
                kind: BackAnnotationKind::Footprint {
                    reference: fp.reference.clone(),
                    old_footprint: comp.footprint.clone(),
                    new_footprint: fp.lib_id.clone(),
                },
            });
        }

        if fp.value != comp.value {
            changes.push(BackAnnotationChange {
                symbol_path: key.clone(),
                kind: BackAnnotationKind::Value {
                    reference: fp.reference.clone(),
                    old_value: comp.value.clone(),
                    new_value: fp.value.clone(),
                },
            });
        }

        // User fields changed or added on the board.
        for f in fp.user_fields() {
            if f.name.starts_with("ticad:") {
                continue;
            }
            let nl_val = comp
                .props
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(&f.name))
                .map(|(_, v)| v.as_str());
            match nl_val {
                Some(old) if old != f.text => {
                    changes.push(BackAnnotationChange {
                        symbol_path: key.clone(),
                        kind: BackAnnotationKind::Field {
                            reference: fp.reference.clone(),
                            name: f.name.clone(),
                            old_value: Some(old.to_owned()),
                            new_value: f.text.clone(),
                        },
                    });
                }
                None if !f.text.is_empty() => {
                    changes.push(BackAnnotationChange {
                        symbol_path: key.clone(),
                        kind: BackAnnotationKind::Field {
                            reference: fp.reference.clone(),
                            name: f.name.clone(),
                            old_value: None,
                            new_value: f.text.clone(),
                        },
                    });
                }
                _ => {}
            }
        }

        // Pad nets changed on the board (deduplicated by pad number).
        let mut pad_nets: BTreeMap<&str, &str> = BTreeMap::new();
        for pad in &fp.pads {
            if pad.number.is_empty() {
                continue;
            }
            pad_nets
                .entry(pad.number.as_str())
                .or_insert_with(|| board.net_name(pad.net));
        }
        for (pad_num, board_net) in pad_nets {
            let nl_net = netlist
                .pins
                .get(&(comp.reference.clone(), pad_num.to_owned()))
                .map(String::as_str)
                .unwrap_or("");
            if board_net != nl_net {
                changes.push(BackAnnotationChange {
                    symbol_path: key.clone(),
                    kind: BackAnnotationKind::Net {
                        reference: fp.reference.clone(),
                        pad: pad_num.to_owned(),
                        old_net: nl_net.to_owned(),
                        new_net: board_net.to_owned(),
                    },
                });
            }
        }
    }

    collect_swap_changes(board, &mut changes);
    sort_changes(&mut changes);
    ChangeList { changes }
}

fn sort_changes(changes: &mut [BackAnnotationChange]) {
    changes.sort_by(|a, b| {
        a.symbol_path
            .cmp(&b.symbol_path)
            .then_with(|| a.kind_rank().cmp(&b.kind_rank()))
            .then_with(|| a.secondary_key().cmp(&b.secondary_key()))
    });
}
