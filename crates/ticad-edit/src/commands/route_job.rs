//! `route.auto_keep` and `route.auto_discard` (T3.071, REQ_RTE_157): stop an auto-routing run that
//! is going, or settle one that stopped, by landing its branch as one change or dropping it. The
//! run itself is `ticad_engine::route_job`.

use crate::{CommandSpec, Registry};

fn spec(id: &str, title: &str, description: &str, mcp: &str, menu: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.mcp_name = Some(mcp.into());
    s.aliases = vec![mcp.into()];
    s.keywords = ["route", "autoroute", "abort", "stop", "cancel", "run"].map(str::to_owned).to_vec();
    s.menu = Some(menu.into());
    s.example = Some(id.into());
    s
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    r.register(
        spec(
            "route.auto_keep",
            "Keep Auto-Routed Tracks",
            "Keep what an auto-routing run has routed, as one undoable change: a run that is going (route.finish, route.auto scope=, route.selected) stops first; a run that was cancelled, or started with hold=true, lands its branch.",
            "route_auto_keep",
            "Route/Keep auto-routed tracks",
        ),
        Box::new(|e, _| e.route_run_keep()),
    )?;
    r.register(
        spec(
            "route.auto_discard",
            "Discard Auto-Routed Tracks",
            "Drop what an auto-routing run has routed and leave the board as it is: a run that is going stops first; a run that was cancelled, or started with hold=true, loses its branch.",
            "route_auto_discard",
            "Route/Discard auto-routed tracks",
        ),
        Box::new(|e, _| e.route_run_discard()),
    )
}
