//! Batch DRC runner with progress, cancellation, and first-or-all reporting
//! (REQ_RUL_149, REQ_RUL_152, ARCH_DRC_001, ARCH_CORE_004).

use std::collections::HashSet;

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::Board;

use crate::checks::library::LibraryComparison;
use crate::{run_core, DrcOptions, Violation};

/// How violations are reported per object in a batch DRC run (REQ_RUL_152).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReportMode {
    /// Report only the first violation of each check for each object (by the stable sort key).
    First,
    /// Report every violation (default).
    #[default]
    All,
}

/// Parses `"first"` or `"all"` (case-insensitive).
pub fn parse_report_mode(s: &str) -> Option<ReportMode> {
    match s.trim().to_ascii_lowercase().as_str() {
        "first" => Some(ReportMode::First),
        "all" => Some(ReportMode::All),
        _ => None,
    }
}

/// Options for a batch DRC run.
#[derive(Clone, Debug, Default)]
pub struct BatchOptions {
    pub drc: DrcOptions,
    pub report: ReportMode,
}

/// Filters `violations` according to `mode`.
///
/// Assumes `violations` is already sorted by the stable sort key; when `mode` is
/// [`ReportMode::First`], keeps only the first violation of each check for each object.
pub fn apply_report_mode(violations: Vec<Violation>, mode: ReportMode) -> Vec<Violation> {
    if mode == ReportMode::All || violations.len() <= 1 {
        return violations;
    }
    let mut seen: HashSet<(&'static str, ItemRef)> = HashSet::new();
    let mut out = Vec::with_capacity(violations.len());
    for v in violations {
        let keep = v.items.is_empty()
            || v.items.iter().all(|item| !seen.contains(&(v.kind, *item)));
        if keep {
            for &item in &v.items {
                seen.insert((v.kind, item));
            }
            out.push(v);
        }
    }
    out
}

/// Runs a batch DRC over `board` using `ctx` for task progress and cancellation.
pub fn run_batch(
    board: &Board,
    idx: &CopperIndex,
    opt: &BatchOptions,
    gpu: Option<&ticad_gpu::CapsuleBroadphase>,
    library: Option<&LibraryComparison>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let violations = run_core(board, idx, &opt.drc, gpu, library, ctx)?;
    Ok(apply_report_mode(violations, opt.report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_geom::par::NoCtx;
    use ticad_model::Point;

    struct AlwaysCancelled;
    impl TaskCtx for AlwaysCancelled {
        fn cancelled(&self) -> bool {
            true
        }
    }

    #[test]
    fn parse_report_mode_accepts_first_and_all() {
        assert_eq!(parse_report_mode("first"), Some(ReportMode::First));
        assert_eq!(parse_report_mode("FIRST "), Some(ReportMode::First));
        assert_eq!(parse_report_mode("all"), Some(ReportMode::All));
        assert_eq!(parse_report_mode(" All"), Some(ReportMode::All));
        assert_eq!(parse_report_mode("other"), None);
    }

    #[test]
    fn apply_report_mode_first_keeps_first_per_check_and_object() {
        let b = Board::default();
        let t0 = ItemRef::Track(0);
        let p0 = ItemRef::Pad { fp: 0, pad: 0 };
        let p1 = ItemRef::Pad { fp: 0, pad: 1 };
        let violations = vec![
            Violation::new(&b, "clearance", "r", vec![t0, p0], Point::new(0, 0), None, None, None),
            Violation::new(&b, "clearance", "r", vec![t0, p1], Point::new(1, 0), None, None, None),
            Violation::new(&b, "track_width", "w", vec![t0], Point::new(2, 0), None, None, None),
            Violation::new(&b, "track_width", "w", vec![t0], Point::new(3, 0), None, None, None),
        ];

        let all = apply_report_mode(violations.clone(), ReportMode::All);
        assert_eq!(all.len(), 4);

        let first = apply_report_mode(violations, ReportMode::First);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].kind, "clearance");
        assert_eq!(first[0].pos, Point::new(0, 0));
        assert_eq!(first[1].kind, "track_width");
        assert_eq!(first[1].pos, Point::new(2, 0));
    }

    #[test]
    fn run_batch_cancels_when_ctx_cancelled() {
        let b = Board::default();
        let idx = CopperIndex::build(&b);
        let ok = run_batch(&b, &idx, &BatchOptions::default(), None, None, &NoCtx);
        assert!(ok.is_ok());
        let cancelled = run_batch(&b, &idx, &BatchOptions::default(), None, None, &AlwaysCancelled);
        assert_eq!(cancelled, Err(Cancelled));
    }
}
