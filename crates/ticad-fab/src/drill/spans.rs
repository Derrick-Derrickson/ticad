//! Span-grouped Excellon drill files and back-drill output
//! (REQ_OUT_020, REQ_OUT_031, ARCH_OUT_003).

use std::collections::BTreeMap;

use crate::drill::excellon::{render_excellon_tools, ExcellonSettings};
use crate::drill::{DrillSpan, DrillTable, DrillTool};
use crate::drill_cbore;
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::layer::LayerId;
use ticad_model::stack::ViaKind;
use ticad_model::units::Point;
use ticad_model::Board;

/// Classification of a [`DrillSpan`] within a board's copper stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpanKind {
    Through,
    Blind,
    Buried,
    Micro,
    BackDrill,
    /// Counterbores and countersinks of one side.
    PostMachining,
}

/// A group of [`DrillTool`]s sharing one drill file (one span, back-drill span, or side of
/// post-machining).
#[derive(Clone, Debug)]
pub struct DrillSpanGroup<'a> {
    pub span: DrillSpan,
    pub span_name: String,
    pub kind: SpanKind,
    pub tools: Vec<&'a DrillTool>,
}

fn through_span_for(copper: &[LayerId]) -> DrillSpan {
    let first = copper.first().copied().unwrap_or(LayerId::F_CU);
    let last = copper.last().copied().unwrap_or(LayerId::B_CU);
    if first <= last {
        DrillSpan { start: first, end: last }
    } else {
        // Keep stack order as DrillSpan::normalized does.
        DrillSpan { start: first, end: last }
    }
}

/// Format a [`DrillSpan`] in human-readable form matching [`super::report::DrillReportGenerator`].
pub fn format_span_name(span: DrillSpan) -> String {
    format!("{} - {}", span.start.name(), span.end.name())
}

/// Format a [`DrillSpan`] as a filename-safe layer-pair stem (e.g. `F_Cu-In1_Cu`).
pub fn span_file_stem(span: DrillSpan) -> String {
    let a = span.start.name().replace('.', "_");
    let b = span.end.name().replace('.', "_");
    format!("{a}-{b}")
}

/// Classify a [`DrillSpan`] as through, blind, buried, micro, or back-drill.
pub fn classify_span(board: &Board, span: DrillSpan, is_back_drill: bool) -> SpanKind {
    if is_back_drill {
        return SpanKind::BackDrill;
    }
    let copper = board.copper_stack();
    let outer_top = copper.first().copied().unwrap_or(LayerId::F_CU);
    let outer_bottom = copper.last().copied().unwrap_or(LayerId::B_CU);

    if is_micro_via_span(board, span) {
        return SpanKind::Micro;
    }
    if (span.start == outer_top && span.end == outer_bottom)
        || (span.start == outer_bottom && span.end == outer_top)
    {
        return SpanKind::Through;
    }
    if span.start == outer_top
        || span.start == outer_bottom
        || span.end == outer_top
        || span.end == outer_bottom
    {
        SpanKind::Blind
    } else {
        SpanKind::Buried
    }
}

fn is_micro_via_span(board: &Board, span: DrillSpan) -> bool {
    let name_of = |uid| {
        board
            .stack
            .layer_by_uid(uid)
            .and_then(|l| LayerId::from_name(&l.name))
    };
    board.stack.spans.iter().any(|s| {
        matches!(
            s.kind,
            ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro
        ) && matches!((name_of(s.from), name_of(s.to)), (Some(a), Some(b)) if (a == span.start && b == span.end) || (a == span.end && b == span.start))
    })
}

/// Group all tools in `table` by `(is_post_machining, span, is_back_drill)` in deterministic order.
///
/// Every tool (and therefore every hole) appears in exactly one group.
pub fn group_by_span<'a>(board: &Board, table: &'a DrillTable) -> Vec<DrillSpanGroup<'a>> {
    let mut grouped: BTreeMap<(bool, DrillSpan, bool), Vec<&'a DrillTool>> = BTreeMap::new();
    for tool in table.tools() {
        grouped
            .entry((tool.post_machining.is_some(), tool.span, tool.back_drill.is_some()))
            .or_default()
            .push(tool);
    }
    grouped
        .into_iter()
        .map(|((is_post, span, is_bd), tools)| DrillSpanGroup {
            span,
            span_name: format_span_name(span),
            kind: if is_post { SpanKind::PostMachining } else { classify_span(board, span, is_bd) },
            tools,
        })
        .collect()
}

/// Build the Gerber X2 `TF.FileFunction` value for a drill span file.
pub fn span_file_function(
    board: &Board,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
) -> String {
    let copper = board.copper_stack();
    let n_copper = copper.len();
    let idx = |layer: LayerId| -> usize {
        copper
            .iter()
            .position(|&l| l == layer)
            .map(|i| i + 1)
            .unwrap_or(1)
    };
    let from_idx = idx(span.start);
    let to_idx = idx(span.end);

    match kind {
        SpanKind::Through => match plated_filter {
            Some(true) => format!("Plated,1,{n_copper},PTH"),
            Some(false) => format!("NonPlated,1,{n_copper},PTH"),
            None => format!("MixedPlating,1,{n_copper}"),
        },
        SpanKind::Blind => format!("Plated,{from_idx},{to_idx},Blind"),
        SpanKind::Buried => format!("Plated,{from_idx},{to_idx},Buried"),
        SpanKind::Micro => format!("Plated,{from_idx},{to_idx},Micro"),
        SpanKind::BackDrill => format!("NonPlated,{from_idx},{to_idx},Backdrill"),
        SpanKind::PostMachining => drill_cbore::file_function(span),
    }
}

/// Output filename for a drill span file.
pub fn span_file_name(
    board_name: &str,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
    merge_pth_npth: bool,
) -> String {
    match kind {
        SpanKind::Through => {
            if merge_pth_npth {
                format!("{board_name}.drl")
            } else if plated_filter == Some(false) {
                format!("{board_name}-NPTH.drl")
            } else {
                format!("{board_name}-PTH.drl")
            }
        }
        SpanKind::Blind | SpanKind::Buried | SpanKind::Micro => {
            format!("{board_name}-{}.drl", span_file_stem(span))
        }
        SpanKind::BackDrill => {
            format!("{board_name}-{}-backdrill.drl", span_file_stem(span))
        }
        SpanKind::PostMachining => format!("{board_name}-{}.drl", drill_cbore::file_stem(span)),
    }
}

struct SpanRenderJob<'a> {
    filename: String,
    span: DrillSpan,
    kind: SpanKind,
    plated_filter: Option<bool>,
    tools: Vec<&'a DrillTool>,
}

/// Generate all Excellon drill files for `board`, grouped by span (through, blind, buried,
/// micro via, back-drill, and post-machining per side).
///
/// On a 2-layer board (or any board with only through-hole spans, no back-drills and no
/// post-machining), the
/// emitted filenames and contents are identical to the stage 1 PTH/NPTH output.
pub fn generate_drill_files(
    board: &Board,
    board_name: &str,
    origin: Point,
    settings: &ExcellonSettings,
) -> Result<Vec<(String, String)>, String> {
    let table = DrillTable::from_board(board, settings.plating_allowance_nm);
    let groups = group_by_span(board, &table);
    let copper = board.copper_stack();
    let through = through_span_for(&copper);

    let mut jobs: Vec<SpanRenderJob<'_>> = Vec::new();

    // 1. Through-hole files (always emitted so 2-layer and empty boards match stage 1 output).
    let through_tools: Vec<&DrillTool> = groups
        .iter()
        .filter(|g| g.kind == SpanKind::Through)
        .flat_map(|g| g.tools.iter().copied())
        .collect();

    if settings.merge_pth_npth {
        let tools = through_tools
            .iter()
            .copied()
            .filter(|t| settings.plated.is_none_or(|p| t.plated == p))
            .collect();
        jobs.push(SpanRenderJob {
            filename: span_file_name(board_name, through, SpanKind::Through, settings.plated, true),
            span: through,
            kind: SpanKind::Through,
            plated_filter: settings.plated,
            tools,
        });
    } else {
        let platings: Vec<bool> = match settings.plated {
            Some(p) => vec![p],
            None => vec![true, false],
        };
        for plated in platings {
            let tools = through_tools
                .iter()
                .copied()
                .filter(|t| t.plated == plated)
                .collect();
            jobs.push(SpanRenderJob {
                filename: span_file_name(
                    board_name,
                    through,
                    SpanKind::Through,
                    Some(plated),
                    false,
                ),
                span: through,
                kind: SpanKind::Through,
                plated_filter: Some(plated),
                tools,
            });
        }
    }

    // 2. Non-through spans (blind, buried, micro), back-drills and post-machining.
    for group in groups {
        if group.kind == SpanKind::Through {
            continue;
        }
        let tools: Vec<&DrillTool> = group
            .tools
            .iter()
            .copied()
            .filter(|t| settings.plated.is_none_or(|p| t.plated == p))
            .collect();
        if tools.is_empty() {
            continue;
        }
        let plated_filter = if matches!(group.kind, SpanKind::BackDrill | SpanKind::PostMachining) {
            Some(false)
        } else {
            Some(true)
        };
        jobs.push(SpanRenderJob {
            filename: span_file_name(board_name, group.span, group.kind, plated_filter, false),
            span: group.span,
            kind: group.kind,
            plated_filter,
            tools,
        });
    }

    let rendered: Vec<Result<(String, String), String>> = par_items(&jobs, &NoCtx, |_, job, _| {
        let file_function = span_file_function(board, job.span, job.kind, job.plated_filter);
        let span_comment = (job.kind != SpanKind::Through).then(|| format_span_name(job.span));
        let emit_aper_plating = job.kind == SpanKind::Through && job.plated_filter.is_none();
        let text = render_excellon_tools(
            &job.tools,
            &file_function,
            emit_aper_plating,
            span_comment.as_deref(),
            origin,
            settings,
        )?;
        Ok((job.filename.clone(), text))
    })
    .expect("no cancellation");

    rendered.into_iter().collect()
}
