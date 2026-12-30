//! Refill out-of-date zones before fabrication output (T2.533, REQ_OUT_015, ARCH_OUT_001, ARCH_ZONE_001).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::jobs::{JobClass, JobCtx, Jobs};
use ticad_core::snapshot::Snapshot as CoreSnapshot;
use ticad_fab::framework::{write_outputs_partial_ctx, OutputDef, Registry, Snapshot as FabSnapshot};
use ticad_model::{Board, Zone};
use ticad_zone::job::{fill, out_of_date, ZoneId};

/// Inputs for a fabrication export job, captured from a single board revision.
pub(crate) struct FabJobInput {
    pub core_snap: Arc<CoreSnapshot>,
    pub name: String,
    pub dir: PathBuf,
    pub defs: Vec<OutputDef>,
    pub refill: bool,
    pub registry: Registry,
}

/// Result of a fabrication export job: the files written and any warnings about out-of-date or
/// unfilled zones, plus any per-generator errors.
pub(crate) struct FabJobOutput {
    pub files: Vec<PathBuf>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

/// Run fabrication export as a foreground job with progress reporting.
///
/// Asks [`ticad_zone::job::out_of_date`] first; when `refill` is true, refills those zones
/// inside the job and generates all outputs from the single refilled snapshot. When `refill` is
/// false, generates from the current snapshot as is and warns for each out-of-date zone. Any
/// copper zone left without fills in the generated snapshot is reported as not filled.
pub(crate) fn run_fab_job(jobs: &Arc<Jobs>, input: FabJobInput) -> Result<FabJobOutput, String> {
    let stale: Vec<ZoneId> = out_of_date(&input.core_snap);
    let seq = ticad_core::capture_uuid_sequence();
    let handle = jobs.spawn_titled(
        JobClass::Foreground,
        "fab.export",
        "Export fabrication outputs",
        move |ctx| {
            ticad_core::with_captured_uuid_sequence(seq, || {
                let board = if input.refill {
                    refilled(&input.core_snap, &stale, ctx)?
                } else {
                    Arc::clone(&input.core_snap.board)
                };

                let warnings = collect_warnings(&board, &stale, input.refill);
                let fab_snap = FabSnapshot::new(board, input.name);
                let tasks = ctx.tasks();
                let report = write_outputs_partial_ctx(
                    &fab_snap,
                    &input.dir,
                    &input.registry,
                    &input.defs,
                    &tasks,
                    None,
                )?;
                Ok(FabJobOutput {
                    files: report.files,
                    warnings,
                    errors: report.errors,
                })
            })
        },
    );
    match handle.recv() {
        Some(Ok(res)) => res,
        Some(Err(_)) => Err("fabrication export panicked".into()),
        None => Err("fabrication export was cancelled".into()),
    }
}

/// The board of `snap` with the zones `stale` refilled (REQ_OUT_015).
fn refilled(snap: &CoreSnapshot, stale: &[ZoneId], ctx: &JobCtx) -> Result<Arc<Board>, String> {
    if stale.is_empty() {
        return Ok(Arc::clone(&snap.board));
    }
    let ops = fill(snap, stale, ctx).map_err(|_| "fabrication export was cancelled".to_string())?;
    let mut b = snap.board.as_ref().clone();
    for op in &ops {
        ticad_core::ops::apply(&mut b, op.clone()).map_err(|e| e.0)?;
    }
    Ok(Arc::new(b))
}

/// What outputs are generated from, inside a job: the board of `snap` with its out-of-date zones
/// refilled, and a warning for each zone still without fills.
pub fn refill_for_output(snap: &CoreSnapshot, ctx: &JobCtx) -> Result<(Arc<Board>, Vec<String>), String> {
    let stale = out_of_date(snap);
    let board = refilled(snap, &stale, ctx)?;
    let warnings = collect_warnings(&board, &stale, true);
    Ok((board, warnings))
}

/// Format the fabrication export reply, appending any zone warnings.
pub(crate) fn format_reply(
    out: &FabJobOutput,
    dir: &Path,
    from: Option<&Path>,
    outputs: usize,
) -> String {
    let mut msg = crate::fab_message(&out.files, dir, from, outputs);
    for w in &out.warnings {
        msg.push('\n');
        msg.push_str(w);
    }
    msg
}

fn collect_warnings(board: &Board, stale: &[ZoneId], refill: bool) -> Vec<String> {
    let stale_set: BTreeSet<&str> = stale.iter().map(String::as_str).collect();
    let mut out_of_date_count = 0usize;
    let mut out_of_date_names = Vec::new();
    let mut unfilled_count = 0usize;
    let mut unfilled_names = Vec::new();

    for z in board.zones.iter().filter(|z| z.keepout.is_none()) {
        if z.fills.is_empty() {
            unfilled_count += 1;
            push_zone_labels(board, z, &mut unfilled_names);
        } else if !refill && stale_set.contains(z.uuid.as_str()) {
            out_of_date_count += 1;
            push_zone_labels(board, z, &mut out_of_date_names);
        }
    }

    let mut warnings = Vec::new();
    if out_of_date_count > 0 {
        warnings.push(format!(
            "warning: {out_of_date_count} zone fill(s) out of date: {}; run zone.fill_stale or zone.fill_all",
            out_of_date_names.join(", ")
        ));
    }
    if unfilled_count > 0 {
        warnings.push(format!(
            "warning: {unfilled_count} zone(s) not filled: {}; run zone.fill_all",
            unfilled_names.join(", ")
        ));
    }
    warnings
}

fn push_zone_labels(board: &Board, z: &Zone, out: &mut Vec<String>) {
    if !z.name.is_empty() {
        out.push(z.name.clone());
    } else {
        out.extend(
            z.layers
                .iter()
                .map(|l| format!("{}@{}", board.net_name(z.net), l.name())),
        );
    }
}
