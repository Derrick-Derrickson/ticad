//! Track corner fillet and arc-to-segment commands: `route.fillet`, `route.unfillet` (T3.013, REQ_RTE_086, REQ_RTE_087).

use crate::context::{ContextSpec, SelectionState};
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::Nm;
use ticad_route::edit::fillet::{arcs_to_segments_with_report, fillet_with_report, FilletSkip};

fn format_skip_reasons(skipped: &[FilletSkip]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for s in skipped {
        if !seen.contains(&s.reason.as_str()) {
            seen.push(s.reason.as_str());
        }
    }
    seen.join("; ")
}

fn resolve_uuids(sel: &SelectionHandle, raw_items: &str) -> Vec<String> {
    let tokens: Vec<String> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.is_empty() {
        sel.items()
    } else {
        tokens
    }
}

fn items_param() -> ParamSpec {
    ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Optional space- or comma-separated track UUIDs (defaults to current selection).")
}

fn run_fillet(e: &mut Engine, sel: &SelectionHandle, radius: Nm, raw_items: &str) -> Reply {
    if radius <= 0 {
        return Reply::error("fillet radius must be positive");
    }
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let uuids = resolve_uuids(sel, raw_items);
    if uuids.is_empty() {
        return Reply::error("no tracks selected");
    }
    let (ops, report) = fillet_with_report(&snap, &uuids, radius);
    if !ops.is_empty()
        && let Err(err) = e.apply(ops)
    {
        return Reply::error(err.0);
    }
    if report.skipped.is_empty() {
        Reply::text(format!("filleted {} corner(s)", report.applied))
    } else {
        Reply::text(format!(
            "filleted {} corner(s), skipped {} ({})",
            report.applied,
            report.skipped.len(),
            format_skip_reasons(&report.skipped)
        ))
    }
}

fn run_unfillet(e: &mut Engine, sel: &SelectionHandle, raw_items: &str) -> Reply {
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let uuids = resolve_uuids(sel, raw_items);
    if uuids.is_empty() {
        return Reply::error("no tracks selected");
    }
    let (ops, report) = arcs_to_segments_with_report(&snap, &uuids);
    if !ops.is_empty()
        && let Err(err) = e.apply(ops)
    {
        return Reply::error(err.0);
    }
    if report.skipped.is_empty() {
        Reply::text(format!("converted {} arc(s) to segments", report.applied))
    } else {
        Reply::text(format!(
            "converted {} arc(s) to segments, skipped {} ({})",
            report.applied,
            report.skipped.len(),
            format_skip_reasons(&report.skipped)
        ))
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_fillet = r.selection();
    let mut s = CommandSpec::new("route.fillet", "Fillet Track Corners");
    s.description = "Replace selected track corners with tangent arcs of the given radius.".into();
    s.keywords = vec![
        "route".into(),
        "fillet".into(),
        "corner".into(),
        "arc".into(),
        "round".into(),
    ];
    s.menu = Some("Route/Fillet corners".into());
    s.mcp_name = Some("route_fillet".into());
    s.example = Some("route.fillet 1mm".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::required("radius", ParamType::Length)
            .unit("mm")
            .doc("Fillet radius in mm."),
        items_param(),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let radius = p.length("radius").unwrap_or(0);
            let items = p.str("items").unwrap_or("");
            run_fillet(e, &sel_fillet, radius, items)
        }),
    )?;

    let sel_unfillet = r.selection();
    let mut s = CommandSpec::new("route.unfillet", "Unfillet Track Arcs");
    s.description = "Convert selected track arcs back into straight segments meeting at the tangent intersection.".into();
    s.keywords = vec![
        "route".into(),
        "unfillet".into(),
        "arc".into(),
        "segment".into(),
        "corner".into(),
    ];
    s.menu = Some("Route/Unfillet arcs".into());
    s.mcp_name = Some("route_unfillet".into());
    s.example = Some("route.unfillet".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![items_param()];
    r.register(
        s,
        Box::new(move |e, p| {
            let items = p.str("items").unwrap_or("");
            run_unfillet(e, &sel_unfillet, items)
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::format_skip_reasons;
    use ticad_model::Point;
    use ticad_route::edit::fillet::FilletSkip;

    #[test]
    fn format_skip_reasons_lists_all_distinct_reasons() {
        let skipped = vec![
            FilletSkip {
                at: Point::new(0, 0),
                reason: "track is locked".into(),
            },
            FilletSkip {
                at: Point::new(10, 0),
                reason: "track is locked".into(),
            },
            FilletSkip {
                at: Point::new(20, 0),
                reason: "clearance violation with track on F.Cu".into(),
            },
        ];
        assert_eq!(
            format_skip_reasons(&skipped),
            "track is locked; clearance violation with track on F.Cu"
        );
    }
}
