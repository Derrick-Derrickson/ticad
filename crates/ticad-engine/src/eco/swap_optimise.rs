//! Automatic pin and gate swap optimisation (T2.573, REQ_BRD_190).
//!
//! Searches over legal pin and gate swaps of the chosen components to shorten total ratsnest
//! length via greedy improvement with a bounded number of passes, run as a foreground job on a
//! branch and landed as one commit with every swap recorded in `board.swap_log`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use ticad_conn::{ratsnest_in, CONNECTIVITY_EPS_NM};
use ticad_core::jobs::JobClass;
use ticad_core::ops::{apply as apply_op, BoardPart};
use ticad_core::{Op, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::par::TaskCtx;
use ticad_model::{Board, NetId};

use crate::eco::swap::{gate_swap_groups_for, pin_swap_groups_for, plan_gate_swap, plan_pin_swap};
use crate::structure::Netlist;
use crate::{shared_jobs, text_reply, Engine, Reply};

/// Default maximum number of greedy improvement passes.
pub const DEFAULT_MAX_PASSES: usize = 16;

const MIN_IMPROVEMENT_NM: f64 = 1.0;

/// Options for automatic pin and gate swap optimisation (`swap.optimise`).
#[derive(Clone, Debug, Default)]
pub struct SwapOptimiseOptions {
    /// Footprint references to optimise. `None` optimises all footprints on the board.
    pub references: Option<Vec<String>>,
    /// When `true`, pads with routed copper attached are also eligible for swapping.
    pub routed: bool,
    /// Maximum number of greedy passes (`0` uses [`DEFAULT_MAX_PASSES`]).
    pub max_passes: usize,
}

/// Result of an automatic swap optimisation run.
#[derive(Clone, Debug)]
pub struct SwapOptimiseResult {
    pub ops: Vec<Op>,
    pub swaps: usize,
    pub length_before_nm: f64,
    pub length_after_nm: f64,
    pub limit_reached: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CandidateKey {
    Gate {
        reference: String,
        a: String,
        b: String,
    },
    Pin {
        reference: String,
        a: String,
        b: String,
    },
}

/// Format a length in nanometres as millimetres with 3 decimal places.
fn fmt_len_mm(nm: f64) -> String {
    format!("{:.3}", nm / 1_000_000.0)
}

/// Format the user-facing summary reply for a completed swap optimisation.
pub fn format_optimise_reply(res: &SwapOptimiseResult) -> String {
    let mut msg = format!(
        "optimised swaps: {} swap(s), ratsnest {} -> {} mm",
        res.swaps,
        fmt_len_mm(res.length_before_nm),
        fmt_len_mm(res.length_after_nm),
    );
    if res.limit_reached {
        msg.push_str("; pass limit reached");
    }
    for w in &res.warnings {
        msg.push_str("; ");
        msg.push_str(w);
    }
    msg
}

/// Compute total ratsnest length (in nanometres) deterministically across thread counts by sorting
/// edges before summing.
fn total_ratsnest_length(board: &Board, idx: &CopperIndex, ctx: &dyn TaskCtx) -> Result<f64, String> {
    let mut edges = ratsnest_in(board, idx, ctx).map_err(|_| "cancelled".to_string())?;
    edges.sort_by(|a, b| {
        a.net
            .0
            .cmp(&b.net.0)
            .then_with(|| a.a.x.cmp(&b.a.x))
            .then_with(|| a.a.y.cmp(&b.a.y))
            .then_with(|| a.b.x.cmp(&b.b.x))
            .then_with(|| a.b.y.cmp(&b.b.y))
    });
    Ok(edges.iter().map(|e| e.length).sum())
}

/// Returns `true` if `pad_num` on `board.footprints[fp_idx]` has any routed copper (track, via, or
/// zone fill) connected on its net.
fn pad_has_routed_copper(board: &Board, idx: &CopperIndex, fp_idx: usize, pad_num: &str) -> bool {
    let fp = &board.footprints[fp_idx];
    let Some(pad) = fp.pads.iter().find(|p| p.number == pad_num) else {
        return false;
    };
    let net = pad.net;
    if net.is_none() {
        return false;
    }

    let mut cand = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        let ItemRef::Pad { fp: f, pad: p } = it.item else {
            continue;
        };
        if f as usize != fp_idx || fp.pads[p as usize].number != pad_num {
            continue;
        }
        let i_u32 = i as u32;
        let r = it.bbox.inflate(1);
        for l in it.layers.iter() {
            cand.clear();
            idx.query_nonfill(l, &r, &mut cand);
            for &(j, _) in &cand {
                if j == i_u32 {
                    continue;
                }
                let jt = &idx.items[j as usize];
                if jt.hole_only || jt.net != net || !jt.bbox.intersects(&r) {
                    continue;
                }
                if !matches!(jt.item, ItemRef::Track(_) | ItemRef::Via(_)) {
                    continue;
                }
                let (lo, hi) = if i_u32 < j { (i_u32, j) } else { (j, i_u32) };
                if idx.gap_items(lo, hi, l, 1.0) <= CONNECTIVITY_EPS_NM {
                    return true;
                }
            }
            if let Some(prim) = it.prims.first()
                && idx.net_fills_containing(l, net, prim.anchor()).next().is_some()
            {
                return true;
            }
        }
    }
    false
}

fn pad_net(board: &Board, fp_idx: usize, pad_num: &str) -> Option<NetId> {
    board.footprints[fp_idx]
        .pads
        .iter()
        .find(|p| p.number == pad_num)
        .map(|p| p.net)
}

fn collect_candidates(
    board: &Board,
    idx: &CopperIndex,
    netlist: Option<&Netlist>,
    target_refs: &[String],
    routed: bool,
) -> BTreeSet<CandidateKey> {
    let fp_by_ref: HashMap<&str, usize> = board
        .footprints
        .iter()
        .enumerate()
        .map(|(i, f)| (f.reference.as_str(), i))
        .collect();

    let mut out = BTreeSet::new();
    for reference in target_refs {
        let Some(&fp_idx) = fp_by_ref.get(reference.as_str()) else {
            continue;
        };
        let fp = &board.footprints[fp_idx];

        // Gate swap candidates.
        for grp in gate_swap_groups_for(fp, netlist) {
            for i in 0..grp.gates.len() {
                for j in (i + 1)..grp.gates.len() {
                    let (ga, pa) = &grp.gates[i];
                    let (gb, pb) = &grp.gates[j];
                    if pa.is_empty() || pa.len() != pb.len() {
                        continue;
                    }
                    let (a, pads_a, b, pads_b) = if ga <= gb {
                        (ga, pa, gb, pb)
                    } else {
                        (gb, pb, ga, pa)
                    };
                    if a == b {
                        continue;
                    }
                    let all_exist = pads_a
                        .iter()
                        .chain(pads_b.iter())
                        .all(|p| pad_net(board, fp_idx, p).is_some());
                    if !all_exist {
                        continue;
                    }
                    let any_diff_net = pads_a
                        .iter()
                        .zip(pads_b.iter())
                        .any(|(xa, xb)| pad_net(board, fp_idx, xa) != pad_net(board, fp_idx, xb));
                    if !any_diff_net {
                        continue;
                    }
                    if !routed
                        && pads_a
                            .iter()
                            .chain(pads_b.iter())
                            .any(|p| pad_has_routed_copper(board, idx, fp_idx, p))
                    {
                        continue;
                    }
                    out.insert(CandidateKey::Gate {
                        reference: reference.clone(),
                        a: a.clone(),
                        b: b.clone(),
                    });
                }
            }
        }

        // Pin swap candidates.
        for grp in pin_swap_groups_for(fp, netlist) {
            for i in 0..grp.len() {
                for j in (i + 1)..grp.len() {
                    let (pa, pb) = if grp[i] <= grp[j] {
                        (&grp[i], &grp[j])
                    } else {
                        (&grp[j], &grp[i])
                    };
                    if pa == pb {
                        continue;
                    }
                    let (Some(na), Some(nb)) =
                        (pad_net(board, fp_idx, pa), pad_net(board, fp_idx, pb))
                    else {
                        continue;
                    };
                    if na == nb {
                        continue;
                    }
                    if !routed
                        && (pad_has_routed_copper(board, idx, fp_idx, pa)
                            || pad_has_routed_copper(board, idx, fp_idx, pb))
                    {
                        continue;
                    }
                    out.insert(CandidateKey::Pin {
                        reference: reference.clone(),
                        a: pa.clone(),
                        b: pb.clone(),
                    });
                }
            }
        }
    }
    out
}

fn plan_candidate(
    snap: &Snapshot,
    netlist: Option<&Netlist>,
    key: &CandidateKey,
) -> Result<(Vec<Op>, String), String> {
    match key {
        CandidateKey::Gate { reference, a, b } => {
            plan_gate_swap(snap, netlist, reference, a, b).map_err(|e| e.0)
        }
        CandidateKey::Pin { reference, a, b } => {
            let pad_a = format!("{reference}.{a}");
            let pad_b = format!("{reference}.{b}");
            plan_pin_swap(snap, netlist, &pad_a, &pad_b).map_err(|e| e.0)
        }
    }
}

/// Run greedy pin and gate swap optimisation on a snapshot, returning the single-commit `Op` list
/// and summary statistics.
pub fn optimise_swaps_in(
    snapshot: &Snapshot,
    netlist: Option<&Netlist>,
    opts: &SwapOptimiseOptions,
    ctx: &dyn TaskCtx,
    progress: Option<&dyn Fn(usize, usize)>,
) -> Result<SwapOptimiseResult, String> {
    if ctx.cancelled() {
        return Err("cancelled".into());
    }

    let mut target_refs: Vec<String> = match &opts.references {
        Some(refs) => {
            for r in refs {
                if !snapshot.board.footprints.iter().any(|f| f.reference == *r) {
                    return Err(format!("no footprint {r}"));
                }
            }
            refs.clone()
        }
        None => snapshot
            .board
            .footprints
            .iter()
            .map(|f| f.reference.clone())
            .collect(),
    };
    target_refs.sort();
    target_refs.dedup();

    let mut board = snapshot.board.as_ref().clone();
    let mut idx = CopperIndex::build(&board);
    let length_before_nm = total_ratsnest_length(&board, &idx, ctx)?;
    let mut current_len = length_before_nm;

    let max_passes = if opts.max_passes == 0 {
        DEFAULT_MAX_PASSES
    } else {
        opts.max_passes
    };

    let mut all_ops: Vec<Op> = Vec::new();
    let mut swaps = 0usize;
    let mut warnings: Vec<String> = Vec::new();
    let mut limit_reached = false;

    for pass in 0..max_passes {
        if ctx.cancelled() {
            return Err("cancelled".into());
        }
        if let Some(cb) = progress {
            cb(pass, max_passes);
        }

        let candidates = collect_candidates(&board, &idx, netlist, &target_refs, opts.routed);
        if candidates.is_empty() {
            break;
        }

        let mut pass_changed = false;
        for key in candidates {
            if ctx.cancelled() {
                return Err("cancelled".into());
            }
            let base_snap = Snapshot::new(snapshot.rev, Arc::new(board.clone()));
            let Ok((ops, msg)) = plan_candidate(&base_snap, netlist, &key) else {
                continue;
            };
            let mut cand_board = board.clone();
            let mut apply_ok = true;
            for op in &ops {
                if apply_op(&mut cand_board, op.clone()).is_err() {
                    apply_ok = false;
                    break;
                }
            }
            if !apply_ok {
                continue;
            }
            let cand_idx = CopperIndex::build(&cand_board);
            let cand_len = total_ratsnest_length(&cand_board, &cand_idx, ctx)?;
            if cand_len < current_len - MIN_IMPROVEMENT_NM {
                for op in &ops {
                    if !matches!(op, Op::SetBoardPart(BoardPart::SwapLog(_))) {
                        all_ops.push(op.clone());
                    }
                }
                if let Some(warn_idx) = msg.find("warning:") {
                    warnings.push(msg[warn_idx..].to_owned());
                }
                board = cand_board;
                idx = cand_idx;
                current_len = cand_len;
                swaps += 1;
                pass_changed = true;
            }
        }

        if !pass_changed {
            break;
        }
        if pass + 1 == max_passes {
            limit_reached = true;
        }
    }

    if let Some(cb) = progress {
        cb(max_passes, max_passes);
    }

    if swaps > 0 {
        all_ops.push(Op::SetBoardPart(BoardPart::SwapLog(board.swap_log.clone())));
    }

    Ok(SwapOptimiseResult {
        ops: all_ops,
        swaps,
        length_before_nm,
        length_after_nm: current_len,
        limit_reached,
        warnings,
    })
}

/// Wrapper for `JobTasks` passed to `swap.optimise` foreground jobs (used in tests for
/// deterministic cancellation).
#[doc(hidden)]
pub type SwapTaskWrap =
    Arc<dyn Fn(ticad_core::jobs::JobTasks) -> Box<dyn TaskCtx + Send + Sync> + Send + Sync>;

impl Engine {
    /// Optimise equivalent pin and gate swaps on the chosen components as a foreground job on a
    /// branch, landing all swaps as one commit with every swap in the back-annotation log.
    pub fn swap_optimise_reply(&mut self, references: Option<&[String]>, routed: bool) -> Reply {
        self.swap_optimise_reply_with_wrap(references, routed, None)
    }

    #[doc(hidden)]
    pub fn swap_optimise_reply_with_wrap(
        &mut self,
        references: Option<&[String]>,
        routed: bool,
        wrap: Option<SwapTaskWrap>,
    ) -> Reply {
        let s = match self.s() {
            Ok(s) => s,
            Err(e) => return Reply::error(e.0),
        };
        let rev = s.rev();
        let snap = s.snapshot();
        let netlist = match self.last_parsed_netlist() {
            Ok(nl) => nl,
            Err(e) => return Reply::error(e.0),
        };
        let opts = SwapOptimiseOptions {
            references: references.map(<[String]>::to_vec),
            routed,
            max_passes: DEFAULT_MAX_PASSES,
        };
        let jobs = self.jobs.get_or_insert_with(shared_jobs).clone();

        self.run_or_defer_uninstalled(
            move || {
                let handle = jobs.spawn_titled(
                    JobClass::Foreground,
                    "swap.optimise",
                    "Optimise pin and gate swaps",
                    move |ctx| {
                        let tasks = ctx.tasks();
                        let wrapped = wrap.as_ref().map(|w| w(tasks.clone()));
                        let task_ctx: &dyn TaskCtx = match &wrapped {
                            Some(w) => &**w,
                            None => &tasks,
                        };
                        optimise_swaps_in(
                            &snap,
                            netlist.as_ref(),
                            &opts,
                            task_ctx,
                            Some(&|done, total| ctx.progress(done, total)),
                        )
                    },
                );
                match handle.recv() {
                    Some(Ok(res)) => res,
                    Some(Err(_)) => Err("swap.optimise panicked".to_string()),
                    None => Err("cancelled".to_string()),
                }
            },
            move |e, res| match res {
                Ok(out) => {
                    if !e.s().is_ok_and(|s| s.rev() == rev) {
                        return Reply::error(
                            "the board changed while swap.optimise ran, so nothing was changed: run swap.optimise again",
                        );
                    }
                    let msg = format_optimise_reply(&out);
                    if out.ops.is_empty() {
                        Reply::text(msg)
                    } else {
                        text_reply(e.apply(out.ops).map(|()| msg))
                    }
                }
                Err(msg) if msg == "cancelled" => Reply::error("swap.optimise was cancelled"),
                Err(msg) => Reply::error(msg),
            },
        )
    }
}
