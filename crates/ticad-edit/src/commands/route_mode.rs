//! Route conflict mode commands: `route.mode` and `route.next_mode` (T2.468, REQ_RTE_002, REQ_RTE_007, REQ_RTE_008).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{ConflictMode, Engine, Reply};

fn mode_cmd(e: &mut Engine, p: &Params) -> Reply {
    let raw = p.str("mode").unwrap_or_default().trim();
    if !raw.is_empty() {
        let mode = match ConflictMode::parse(raw) {
            Ok(m) => m,
            Err(err) => return Reply::error(format!("route.mode: {err}")),
        };
        e.route_settings.conflict_mode = mode;
        if let Some(r) = e.route.as_mut() {
            r.set_conflict_mode(mode);
        }
    }
    Reply::text(format!("mode={}", e.route_settings.conflict_mode))
}

fn next_mode_cmd(e: &mut Engine, _p: &Params) -> Reply {
    let next = e.route_settings.conflict_mode.next();
    e.route_settings.conflict_mode = next;
    if let Some(r) = e.route.as_mut() {
        r.set_conflict_mode(next);
    }
    Reply::text(format!("mode={next}"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut mode = CommandSpec::new("route.mode", "Route conflict mode");
    mode.description = "Set or report the interactive routing conflict mode (reject, stop, ignore, walkaround, shove).".into();
    mode.keywords = vec![
        "route".into(),
        "mode".into(),
        "conflict".into(),
        "ignore".into(),
        "stop".into(),
    ];
    mode.menu = Some("Route/Conflict mode".into());
    mode.mcp_name = Some("route_mode".into());
    mode.aliases = vec!["route_mode".into()];
    mode.read_only = true;
    mode.example = Some("route.mode ignore".into());
    mode.params = vec![
        ParamSpec::optional_keep("mode", ParamType::Text)
            .doc("Conflict mode: \"reject\", \"stop\", \"ignore\", \"walkaround\", \"shove\", or omit to report."),
    ];
    r.register(mode, Box::new(mode_cmd))?;

    let mut next_mode = CommandSpec::new("route.next_mode", "Cycle route conflict mode");
    next_mode.description = "Cycle to the next interactive routing conflict mode while keeping any active route's pending segments.".into();
    next_mode.keywords = vec![
        "route".into(),
        "mode".into(),
        "cycle".into(),
        "next".into(),
        "conflict".into(),
    ];
    next_mode.menu = Some("Route/Next conflict mode".into());
    next_mode.mcp_name = Some("route_next_mode".into());
    next_mode.aliases = vec!["route_next_mode".into()];
    next_mode.bindings = vec!["W".into()];
    next_mode.read_only = true;
    next_mode.example = Some("route.next_mode".into());
    r.register(next_mode, Box::new(next_mode_cmd))?;

    Ok(())
}
