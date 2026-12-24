//! Netlist ECO commands: `netlist.plan`, `netlist.apply`, `netlist.log`, `netlist.rule_diff`,
//! `netlist.back_annotate`, and `netlist.export`.

use super::lib_recent::noting_placed;
use super::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use ticad_engine::command::Value;
use ticad_engine::place_auto::pack::parse_arrange_group_by;
use ticad_engine::Engine;

fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = spec(
        "netlist.plan",
        "Plan Netlist Update",
        "Compute the Engineering Change Order (ECO) for a netlist (.net) against the current board without modifying the board, and print the typed change list.",
    );
    s.keywords = ["netlist", "plan", "eco", "diff", "schematic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Plan netlist update".into());
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Path to the .net file."),
        ParamSpec::optional_keep("libs", ParamType::TextList)
            .doc("Extra footprint folders (.pretty libraries, or folders holding them or .kicad_mod files)."),
        ParamSpec::optional("remove_extra", ParamType::Bool, Value::Bool(false))
            .doc("Plan removal of board footprints absent from the netlist."),
        ParamSpec::optional("replace_footprints", ParamType::Bool, Value::Bool(false))
            .doc("Plan replacement of footprints whose library ID differs from the netlist."),
        ParamSpec::optional("match_by_reference", ParamType::Bool, Value::Bool(false))
            .doc("Match footprints strictly by reference instead of persistent symbol path."),
        ParamSpec::optional("override_locks", ParamType::Bool, Value::Bool(false))
            .doc("Allow updating or removing locked footprints."),
        ParamSpec::optional("update_fields", ParamType::Bool, Value::Bool(true))
            .doc("Update user fields on matched footprints from the netlist."),
        ParamSpec::optional("remove_extra_fields", ParamType::Bool, Value::Bool(false))
            .doc("Remove user fields on matched footprints absent from the netlist."),
        ParamSpec::optional("transfer_groups", ParamType::Bool, Value::Bool(false))
            .doc("Transfer schematic component groups to board groups."),
        ParamSpec::optional("apply_design_blocks", ParamType::Bool, Value::Bool(false))
            .doc("Apply design block layout positions and orientations from the netlist."),
        ParamSpec::optional("group_by", ParamType::Text, Value::Text("auto".into()))
            .doc("How added components are grouped beside the board: 'auto' (room, else sheet, else value), 'sheet', 'room', 'value', or 'none'."),
    ];
    s.mcp_name = Some("netlist_plan".into());
    s.read_only = true;
    s.example = Some("netlist.plan path=board.net".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let libs: Vec<PathBuf> = p
                .str("libs")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(PathBuf::from)
                .collect();
            let fields = e.project_config().map(|(c, _)| c.fields).unwrap_or_default();
            let group_new_by = match parse_arrange_group_by(p.str("group_by").unwrap_or("auto")) {
                Ok(g) => g,
                Err(err) => return reply(Err(err)),
            };
            let opts = ticad_engine::eco::PlanOptions {
                group_new_by,
                libs,
                board_path: None,
                fields,
                match_by: if p.bool("match_by_reference").unwrap_or(false) {
                    ticad_engine::eco::MatchBy::Reference
                } else {
                    ticad_engine::eco::MatchBy::PersistentId
                },
                remove_extra: p.bool("remove_extra").unwrap_or(false),
                replace_footprints: p.bool("replace_footprints").unwrap_or(false),
                override_locks: p.bool("override_locks").unwrap_or(false),
                update_fields: p.bool("update_fields").unwrap_or(true),
                remove_extra_fields: p.bool("remove_extra_fields").unwrap_or(false),
                transfer_groups: p.bool("transfer_groups").unwrap_or(false),
                apply_design_blocks: p.bool("apply_design_blocks").unwrap_or(false),
            };
            reply(e.plan_netlist_with_options(
                Path::new(p.str("path").unwrap_or_default()),
                opts,
            ))
        }),
    )?;

    let mut s = spec(
        "netlist.apply",
        "Apply Planned Netlist Update",
        "Apply the last planned netlist ECO (from netlist.plan) to the board in one commit.",
    );
    s.keywords = ["netlist", "apply", "eco", "schematic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Apply netlist update".into());
    s.params = vec![
        ParamSpec::optional_keep("exclude", ParamType::TextList)
            .doc("Comma-separated change IDs from netlist.plan to exclude."),
    ];
    s.mcp_name = Some("netlist_apply".into());
    s.example = Some("netlist.apply".into());
    let user = reg.user_libraries();
    let prefs = reg.prefs();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let exclude_owned: Vec<String> = p
                .str("exclude")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(str::to_owned)
                .collect();
            let exclude: Vec<&str> = exclude_owned.iter().map(String::as_str).collect();
            reply(noting_placed(&user, &prefs, e, |e| e.apply_netlist(&exclude)))
        }),
    )?;

    let mut s = spec(
        "netlist.log",
        "Netlist ECO Log",
        "Print the project's Engineering Change Order (ECO) log of applied and excluded netlist changes.",
    );
    s.keywords = ["netlist", "eco", "log", "history", "changes"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Netlist ECO log".into());
    s.mcp_name = Some("netlist_log".into());
    s.read_only = true;
    s.example = Some("netlist.log".into());
    reg.register(s, Box::new(|e: &mut Engine, _p| reply(e.netlist_log())))?;

    let mut s = spec(
        "netlist.rule_diff",
        "Netlist Rule Diff",
        "Report differences between design rules carried in a netlist (.net) and the rules on the board (only in netlist, only on board, different value).",
    );
    s.keywords = ["netlist", "rule", "diff", "schematic", "compare"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Netlist rule differences".into());
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Path to the .net file."),
    ];
    s.mcp_name = Some("netlist_rule_diff".into());
    s.read_only = true;
    s.example = Some("netlist.rule_diff path=board.net".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.netlist_rule_diff(Path::new(p.str("path").unwrap_or_default())))
        }),
    )?;

    let mut s = spec(
        "netlist.back_annotate",
        "Back-Annotate Changes",
        "Compare the board against the last imported netlist and list board-side changes (reference, footprint, value, fields, nets, and pin/gate swaps) for review or export.",
    );
    s.keywords = ["netlist", "back_annotate", "eco", "swap", "schematic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Back-annotate to schematic".into());
    s.params = vec![
        ParamSpec::optional_keep("path", ParamType::Text)
            .doc("Optional output file path to write the back-annotation change list."),
    ];
    s.mcp_name = Some("netlist_back_annotate".into());
    s.read_only = true;
    s.example = Some("netlist.back_annotate".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let out = p.str("path").filter(|s| !s.is_empty()).map(Path::new);
            reply(e.back_annotation_report(out))
        }),
    )?;

    let mut s = spec(
        "netlist.export",
        "Export Netlist",
        "Export the board's current connectivity (components with footprint, value and path; nets with their pads) to a native .net file.",
    );
    s.keywords = ["netlist", "export", "connectivity", "schematic"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.menu = Some("File/Export netlist".into());
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Output .net file path."),
    ];
    s.mcp_name = Some("netlist_export".into());
    s.read_only = true;
    s.example = Some("netlist.export path=board.net".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.export_netlist(Path::new(p.str("path").unwrap_or_default())))
        }),
    )
}
