//! Pin and gate swap (T2.551, REQ_LIB_161, REQ_LIB_162).
//!
//! Reads swap groups (equivalent pins and equivalent gates) from the netlist or footprint,
//! validates that the requested swap stays within a single swap group, exchanges the pad nets,
//! re-nets attached copper up to the next pad or junction (reporting any copper that cannot be
//! re-netted without shorting), and logs the swap in `board.swap_log` in one commit.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_core::{Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::swap_log::{SwapKind, SwapLogEntry};
use ticad_model::{Board, Footprint, NetId};

use crate::eco::append_swap_op;
use crate::structure::{GateSwapGroup, NetComp, Netlist};
use crate::{EngineError, R};

/// Parse `REF.PAD` into `(ref, pad)`.
fn parse_pad_ref(s: &str) -> R<(&str, &str)> {
    let trimmed = s.trim();
    let Some((r, p)) = trimmed.split_once('.') else {
        return Err(EngineError(format!("'{trimmed}' is not in REF.PAD form")));
    };
    if r.is_empty() || p.is_empty() {
        return Err(EngineError(format!("'{trimmed}' is not in REF.PAD form")));
    }
    Ok((r, p))
}

/// Find the netlist component matching `fp` (by `symbol_path` first, then `reference`).
fn match_net_comp<'a>(fp: &Footprint, nl: &'a Netlist) -> Option<&'a NetComp> {
    if !fp.symbol_path.is_empty()
        && let Some(c) = nl.comps.iter().find(|c| c.symbol_path == fp.symbol_path)
    {
        return Some(c);
    }
    nl.comps.iter().find(|c| c.reference == fp.reference)
}

/// Parse footprint-field pin swap groups such as `"1,2;3,4"`.
fn parse_fp_pin_groups(raw: &str) -> Vec<Vec<String>> {
    raw.split([';', '|'])
        .map(|grp| {
            grp.split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|g| g.len() >= 2)
        .collect()
}

/// Parse footprint-field gate swap groups such as `"A:1,2,3|B:4,5,6"`.
fn parse_fp_gate_groups(raw: &str) -> Vec<GateSwapGroup> {
    raw.split(';')
        .filter_map(|grp| {
            let gates: Vec<(String, Vec<String>)> = grp
                .split(['|', '/'])
                .filter_map(|g| {
                    let (name, pads_raw) = g.split_once(':')?;
                    let name = name.trim();
                    let pads: Vec<String> = pads_raw
                        .split(|c: char| c == ',' || c.is_whitespace())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    (!name.is_empty() && !pads.is_empty()).then(|| (name.to_owned(), pads))
                })
                .collect();
            (gates.len() >= 2).then_some(GateSwapGroup { gates })
        })
        .collect()
}

/// Collect all pin swap groups for `fp` from `netlist` and `fp`'s own fields.
pub fn pin_swap_groups_for(fp: &Footprint, netlist: Option<&Netlist>) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    if let Some(nl) = netlist {
        if let Some(g) = nl.comp_pin_swap_groups.get(&fp.reference) {
            out.extend(g.iter().cloned());
        }
        if let Some(c) = match_net_comp(fp, nl) {
            if c.reference != fp.reference
                && let Some(g) = nl.comp_pin_swap_groups.get(&c.reference)
            {
                out.extend(g.iter().cloned());
            }
            if let Some(g) = nl.part_pin_swap_groups.get(&(c.lib.clone(), c.part.clone())) {
                out.extend(g.iter().cloned());
            }
        }
    }
    for key in ["pin_swap_groups", "swap_groups"] {
        if let Some(raw) = fp.prop(key) {
            out.extend(parse_fp_pin_groups(raw));
        }
    }
    out
}

/// Collect all gate swap groups for `fp` from `netlist` and `fp`'s own fields.
pub fn gate_swap_groups_for(fp: &Footprint, netlist: Option<&Netlist>) -> Vec<GateSwapGroup> {
    let mut out = Vec::new();
    if let Some(nl) = netlist {
        if let Some(g) = nl.comp_gate_swap_groups.get(&fp.reference) {
            out.extend(g.iter().cloned());
        }
        if let Some(c) = match_net_comp(fp, nl) {
            if c.reference != fp.reference
                && let Some(g) = nl.comp_gate_swap_groups.get(&c.reference)
            {
                out.extend(g.iter().cloned());
            }
            if let Some(g) = nl.part_gate_swap_groups.get(&(c.lib.clone(), c.part.clone())) {
                out.extend(g.iter().cloned());
            }
        }
    }
    if let Some(raw) = fp.prop("gate_swap_groups") {
        out.extend(parse_fp_gate_groups(raw));
    }
    out
}

fn pad_net_id(fp: &Footprint, pad_num: &str) -> R<NetId> {
    fp.pads
        .iter()
        .find(|p| p.number == pad_num)
        .map(|p| p.net)
        .ok_or_else(|| EngineError(format!("no pad {}.{}", fp.reference, pad_num)))
}

/// Plan a pin swap between `pad_a` and `pad_b` (both in `REF.PAD` form).
pub fn plan_pin_swap(
    snapshot: &Snapshot,
    netlist: Option<&Netlist>,
    pad_a: &str,
    pad_b: &str,
) -> R<(Vec<Op>, String)> {
    let (ref_a, num_a) = parse_pad_ref(pad_a)?;
    let (ref_b, num_b) = parse_pad_ref(pad_b)?;
    if ref_a != ref_b {
        return Err(EngineError(format!(
            "cannot swap {pad_a} and {pad_b}: pins on different components are not in the same swap group"
        )));
    }
    if num_a == num_b {
        return Err(EngineError(format!("cannot swap pad {pad_a} with itself")));
    }

    let board = &snapshot.board;
    let fp_idx = board
        .footprints
        .iter()
        .position(|f| f.reference == ref_a)
        .ok_or_else(|| EngineError(format!("no footprint {ref_a}")))?;
    let fp = &board.footprints[fp_idx];

    let net_a_id = pad_net_id(fp, num_a)?;
    let net_b_id = pad_net_id(fp, num_b)?;

    let groups = pin_swap_groups_for(fp, netlist);
    let allowed = groups
        .iter()
        .any(|g| g.iter().any(|p| p == num_a) && g.iter().any(|p| p == num_b));
    if !allowed {
        return Err(EngineError(format!(
            "{pad_a} and {pad_b} are not in the same pin swap group"
        )));
    }

    let net_a_name = board.net_name(net_a_id).to_owned();
    let net_b_name = board.net_name(net_b_id).to_owned();
    let pairs = vec![(num_a.to_owned(), num_b.to_owned())];
    let log_kind = SwapKind::Pin {
        pin_a: num_a.to_owned(),
        pin_b: num_b.to_owned(),
        net_a: net_a_name.clone(),
        net_b: net_b_name.clone(),
    };
    let (ops, warnings) = build_swap_ops(board, fp_idx, &pairs, log_kind);
    let mut msg = format!("swapped pins {pad_a} ({net_a_name}) <-> {pad_b} ({net_b_name})");
    append_warnings(&mut msg, &warnings);
    Ok((ops, msg))
}

/// Plan a gate swap between `gate_a` and `gate_b` on component `reference`.
pub fn plan_gate_swap(
    snapshot: &Snapshot,
    netlist: Option<&Netlist>,
    reference: &str,
    gate_a: &str,
    gate_b: &str,
) -> R<(Vec<Op>, String)> {
    let reference = reference.trim();
    let gate_a = gate_a.trim();
    let gate_b = gate_b.trim();
    if gate_a == gate_b {
        return Err(EngineError(format!("cannot swap gate {gate_a} with itself")));
    }

    let board = &snapshot.board;
    let fp_idx = board
        .footprints
        .iter()
        .position(|f| f.reference == reference)
        .ok_or_else(|| EngineError(format!("no footprint {reference}")))?;
    let fp = &board.footprints[fp_idx];

    let groups = gate_swap_groups_for(fp, netlist);
    let found = groups.iter().find_map(|g| {
        let a = g.gates.iter().find(|(n, _)| n == gate_a)?;
        let b = g.gates.iter().find(|(n, _)| n == gate_b)?;
        Some((&a.1, &b.1))
    });
    let Some((pads_a, pads_b)) = found else {
        return Err(EngineError(format!(
            "gates {gate_a} and {gate_b} on {reference} are not in the same gate swap group"
        )));
    };
    if pads_a.is_empty() || pads_a.len() != pads_b.len() {
        return Err(EngineError(format!(
            "gates {gate_a} and {gate_b} on {reference} have mismatched pin counts"
        )));
    }
    for p in pads_a.iter().chain(pads_b.iter()) {
        pad_net_id(fp, p)?;
    }

    let pairs: Vec<(String, String)> = pads_a.iter().cloned().zip(pads_b.iter().cloned()).collect();
    let log_kind = SwapKind::Gate {
        gate_a: gate_a.to_owned(),
        gate_b: gate_b.to_owned(),
        pins: pairs.clone(),
    };
    let (ops, warnings) = build_swap_ops(board, fp_idx, &pairs, log_kind);
    let mut msg = format!("swapped gates {reference}: {gate_a} <-> {gate_b}");
    append_warnings(&mut msg, &warnings);
    Ok((ops, msg))
}

fn append_warnings(msg: &mut String, warnings: &[String]) {
    for w in warnings {
        msg.push_str("; ");
        msg.push_str(w);
    }
}

/// Build the `Op`s for one commit: `SetPadNet` for each swapped pad, `SetNet` for attached copper
/// that does not reach another unswapped pad or zone fill, and `append_swap_op` for the log.
fn build_swap_ops(
    board: &Board,
    fp_idx: usize,
    pairs: &[(String, String)],
    log_kind: SwapKind,
) -> (Vec<Op>, Vec<String>) {
    let fp = &board.footprints[fp_idx];

    // Map each swapped pad number to (old_net_id, new_net_id).
    let mut pad_targets: Vec<(String, NetId, NetId)> = Vec::with_capacity(pairs.len() * 2);
    for (pa, pb) in pairs {
        let na = fp.pads.iter().find(|p| p.number == *pa).map(|p| p.net).unwrap_or(NetId::NONE);
        let nb = fp.pads.iter().find(|p| p.number == *pb).map(|p| p.net).unwrap_or(NetId::NONE);
        pad_targets.push((pa.clone(), na, nb));
        pad_targets.push((pb.clone(), nb, na));
    }

    // Target net for every pad index on `fp` that is participating in this swap.
    let mut swapped_pad_net: HashMap<(usize, usize), NetId> = HashMap::new();
    for (pad_num, _, new_net) in &pad_targets {
        for (p_idx, p) in fp.pads.iter().enumerate() {
            if p.number == *pad_num {
                swapped_pad_net.insert((fp_idx, p_idx), *new_net);
            }
        }
    }

    let idx = CopperIndex::build(board);
    let mut ops = Vec::new();
    let mut warnings = Vec::new();
    let mut renetted_uuids: HashSet<String> = HashSet::new();

    for (pad_num, old_net, new_net) in &pad_targets {
        if old_net == new_net {
            continue;
        }
        let new_net_name = board.net_name(*new_net).to_owned();
        ops.push(Op::SetPadNet {
            reference: fp.reference.clone(),
            pad: pad_num.clone(),
            net: new_net_name.clone(),
        });

        let (copper_uuids, blocker) =
            collect_attached_copper(board, &idx, fp_idx, pad_num, *old_net, *new_net, &swapped_pad_net);
        if let Some(reason) = blocker {
            if !copper_uuids.is_empty() {
                warnings.push(format!(
                    "warning: copper attached to {}.{} reaches {} and could not be re-netted",
                    fp.reference, pad_num, reason
                ));
            }
        } else {
            for uuid in copper_uuids {
                if renetted_uuids.insert(uuid.clone()) {
                    ops.push(Op::SetNet {
                        uuid,
                        net: new_net_name.clone(),
                    });
                }
            }
        }
    }

    ops.push(append_swap_op(
        board,
        SwapLogEntry {
            symbol_path: fp.symbol_path.clone(),
            reference: fp.reference.clone(),
            kind: log_kind,
        },
    ));
    (ops, warnings)
}

/// Trace copper (tracks and vias) on `old_net` connected to `(fp_idx, pad_num)`.
/// Returns `(copper_uuids, blocker_description)` where `blocker_description` is `Some(...)` if
/// the connected copper reaches another pad (not swapping to `new_net`) or a zone fill.
fn collect_attached_copper(
    board: &Board,
    idx: &CopperIndex,
    fp_idx: usize,
    pad_num: &str,
    old_net: NetId,
    new_net: NetId,
    swapped_pad_net: &HashMap<(usize, usize), NetId>,
) -> (Vec<String>, Option<String>) {
    let fp = &board.footprints[fp_idx];
    let mut starts = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        if let ItemRef::Pad { fp: f, pad: p } = it.item
            && f as usize == fp_idx
            && fp.pads[p as usize].number == pad_num
        {
            starts.push(i as u32);
        }
    }
    if starts.is_empty() {
        return (Vec::new(), None);
    }

    let mut visited: HashSet<u32> = starts.iter().copied().collect();
    let mut queue: VecDeque<u32> = starts.into_iter().collect();
    let mut copper_uuids = BTreeSet::new();
    let mut blocker: Option<String> = None;
    let mut cand = Vec::new();

    while let Some(i) = queue.pop_front() {
        let it = &idx.items[i as usize];
        let r = it.bbox.inflate(1);
        for l in it.layers.iter() {
            cand.clear();
            idx.query_nonfill(l, &r, &mut cand);
            cand.extend(
                idx.fills_on(l)
                    .filter(|&j| idx.items[j as usize].net == old_net && idx.items[j as usize].bbox.intersects(&r))
                    .map(|j| (j, 0)),
            );
            cand.sort_unstable();
            cand.dedup_by_key(|e| e.0);

            for &(j, _) in &cand {
                if visited.contains(&j) {
                    continue;
                }
                let jt = &idx.items[j as usize];
                if jt.hole_only || jt.net != old_net || !jt.bbox.intersects(&r) {
                    continue;
                }
                let (lo, hi) = if i < j { (i, j) } else { (j, i) };
                if idx.gap_items(lo, hi, l, 1.0) > CONNECTIVITY_EPS_NM {
                    continue;
                }
                match jt.item {
                    ItemRef::Track(t_idx) => {
                        visited.insert(j);
                        queue.push_back(j);
                        copper_uuids.insert(board.tracks[t_idx as usize].uuid.clone());
                    }
                    ItemRef::Via(v_idx) => {
                        visited.insert(j);
                        queue.push_back(j);
                        copper_uuids.insert(board.vias[v_idx as usize].uuid.clone());
                    }
                    ItemRef::Pad { fp: ofp, pad: opad } => {
                        let key = (ofp as usize, opad as usize);
                        if swapped_pad_net.get(&key) == Some(&new_net) {
                            visited.insert(j);
                            queue.push_back(j);
                        } else if blocker.is_none() {
                            let of = &board.footprints[ofp as usize];
                            blocker = Some(format!("{}.{}", of.reference, of.pads[opad as usize].number));
                        }
                    }
                    ItemRef::ZoneFill { .. } if blocker.is_none() => {
                        blocker = Some("a zone fill".into());
                    }
                    _ => {}
                }
            }

            if blocker.is_none()
                && !old_net.is_none()
                && let Some(p) = it.prims.first()
                && idx.net_fills_containing(l, old_net, p.anchor()).next().is_some()
            {
                blocker = Some("a zone fill".into());
            }
        }
    }

    (copper_uuids.into_iter().collect(), blocker)
}
