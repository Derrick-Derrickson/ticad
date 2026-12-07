//! Library footprint mismatch (`lib_footprint_mismatch`, REQ_RUL_113) and missing library
//! footprint (`lib_footprint_issues`, REQ_RUL_114) DRC checks.
//!
//! `ticad-drc` reads no files: the engine resolves and compares footprints on a job and passes
//! the resulting [`LibraryComparison`] data into [`Ctx`](crate::check::Ctx).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_model::Board;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Severity, Violation};

const FOOTPRINT_CHUNK: usize = 100;

/// Per-footprint comparison status against its library source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryFootprintStatus {
    /// Placed footprint matches its library source.
    Match,
    /// Placed footprint differs from its library source; holds the first difference found.
    Mismatch(String),
    /// Library source could not be found.
    Missing,
    /// Library source file exists but failed to read or parse.
    Unreadable(String),
}

/// Precomputed library comparison results for a board's footprints, indexed by `Board::footprints`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryComparison {
    pub statuses: Vec<LibraryFootprintStatus>,
}

impl LibraryComparison {
    /// Wraps per-footprint comparison statuses.
    pub fn new(statuses: Vec<LibraryFootprintStatus>) -> Self {
        Self { statuses }
    }
}

fn has_library_data(ctx: &Ctx<'_>) -> bool {
    ctx.library.is_some()
}

/// Flags placed footprints whose pads, graphics, or attributes differ from their library source.
pub struct LibFootprintMismatchCheck;

impl Check for LibFootprintMismatchCheck {
    fn id(&self) -> &'static str {
        "lib_footprint_mismatch"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_library_data(ctx)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let Some(lib) = ctx.library else {
            return Ok(Vec::new());
        };
        mismatch_in(ctx.board, lib, scope, ctx.task)
    }
}

/// Flags placed footprints whose library source cannot be found.
pub struct LibFootprintIssuesCheck;

impl Check for LibFootprintIssuesCheck {
    fn id(&self) -> &'static str {
        "lib_footprint_issues"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        has_library_data(ctx)
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let Some(lib) = ctx.library else {
            return Ok(Vec::new());
        };
        missing_in(ctx.board, lib, scope, ctx.task)
    }
}

/// Registers library footprint DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(LibFootprintMismatchCheck);
    reg.register(LibFootprintIssuesCheck);
}

fn footprint_violation(b: &Board, fp_idx: usize, kind: &'static str, rule: String) -> Violation {
    let fp = &b.footprints[fp_idx];
    let mut v = Violation::new(b, kind, rule, Vec::new(), fp.pos, None, None, None)
        .with_severity(Severity::Warning);
    v.item_uuids = vec![fp.uuid.clone()];
    v
}

pub(crate) fn mismatch_in(
    b: &Board,
    lib: &LibraryComparison,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let Some(LibraryFootprintStatus::Mismatch(diff)) = lib.statuses.get(fp_idx) else {
                continue;
            };
            let fp = &b.footprints[fp_idx];
            if scope.is_some_and(|r| !r.contains(fp.pos)) {
                continue;
            }
            let rule = format!(
                "footprint {} ({}) differs from library: {}",
                fp.reference, fp.lib_id, diff
            );
            out.push(footprint_violation(b, fp_idx, "lib_footprint_mismatch", rule));
        }
        out
    })
}

pub(crate) fn missing_in(
    b: &Board,
    lib: &LibraryComparison,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fp_idx in range {
            let status = lib.statuses.get(fp_idx);
            let fp = &b.footprints[fp_idx];
            if scope.is_some_and(|r| !r.contains(fp.pos)) {
                continue;
            }
            let rule = match status {
                Some(LibraryFootprintStatus::Missing) => format!(
                    "footprint {} library source '{}' not found",
                    fp.reference, fp.lib_id
                ),
                Some(LibraryFootprintStatus::Unreadable(err)) => format!(
                    "footprint {} library source '{}' could not be parsed: {}",
                    fp.reference, fp.lib_id, err
                ),
                _ => continue,
            };
            out.push(footprint_violation(b, fp_idx, "lib_footprint_issues", rule));
        }
        out
    })
}
