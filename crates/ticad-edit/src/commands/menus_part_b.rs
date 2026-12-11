//! Command specifications, menu locations, icons, default bindings, disabled reasons, and
//! tool options for Part B (T2.578, ARCH_UI_003, UIG-008, UIG-012, UIG-063, UIG-067, UIG-118..120).

use crate::params::{ParamSpec, ParamType};
use crate::registry::Registry;
use crate::tool::{Schema, Tool};
use crate::tools::{
    DragTool, DrawTool, MoveTool, DRAW_TOOL_ID, DRAG_TOOL_ID, MOVE_TOOL_ID,
};
use ticad_engine::command::Value;
use ticad_engine::Engine;

/// A Part B parity test case for `every_part_b_command_runs_through_tl_and_mcp`.
pub struct ParityCase {
    pub id: &'static str,
    pub pre: &'static [&'static str],
    pub params: &'static [(&'static str, &'static str)],
    pub tl_line: &'static str,
    pub expect_steps: i64,
}

/// Part B commands that require an open board and report `"No board is open"` when none is open.
pub const PART_B_BOARD_COMMANDS: &[&str] = &[
    "edit.move",
    "edit.rotate",
    "edit.flip",
    "edit.duplicate",
    "edit.lock",
    "edit.unlock",
    "route.begin",
    "route.drag",
    "route.mode",
    "route.next_mode",
    "route.toggle_posture",
    "route.width",
    "route.via_size",
    "route.layer_pair",
    "route.use_pair",
    "route.optimise",
    "place.move",
    "place.flip",
    "place.pick",
    "place.find",
    "place.unplaced",
    "zone.add",
    "zone.fill_all",
    "zone.fill_stale",
    "check.drc",
    "check.integrity",
    "fab.export",
];

/// Representative Part B commands exercised through registry, tl, and MCP.
pub const PART_B_PARITY_CASES: &[ParityCase] = &[
    ParityCase {
        id: "edit.lock",
        pre: &[],
        params: &[("items", "U1")],
        tl_line: "edit.lock U1",
        expect_steps: 1,
    },
    ParityCase {
        id: "edit.unlock",
        pre: &["edit.lock U1"],
        params: &[("items", "U1")],
        tl_line: "edit.unlock U1",
        expect_steps: 1,
    },
    ParityCase {
        id: "route.mode",
        pre: &[],
        params: &[("mode", "walkaround")],
        tl_line: "route.mode walkaround",
        expect_steps: 0,
    },
    ParityCase {
        id: "route.next_mode",
        pre: &[],
        params: &[],
        tl_line: "route.next_mode",
        expect_steps: 0,
    },
    ParityCase {
        id: "route.toggle_posture",
        pre: &[],
        params: &[],
        tl_line: "route.toggle_posture",
        expect_steps: 0,
    },
    ParityCase {
        id: "route.width",
        pre: &[],
        params: &[("value", "0.25mm")],
        tl_line: "route.width 0.25mm",
        expect_steps: 0,
    },
    ParityCase {
        id: "place.unplaced",
        pre: &[],
        params: &[],
        tl_line: "place.unplaced",
        expect_steps: 0,
    },
    ParityCase {
        id: "check.drc",
        pre: &[],
        params: &[],
        tl_line: "check.drc",
        expect_steps: 0,
    },
];

/// Tool options schema for the interactive Route tool (UIG-012).
pub fn route_tool_options() -> Schema {
    Schema::new()
        .with(
            ParamSpec::optional("width", ParamType::Text, Value::Text("rule".into()))
                .doc("Track width: 'rule' for netclass width, or a length such as 0.25mm."),
        )
        .with(
            ParamSpec::optional("via_size", ParamType::Text, Value::Text("rule".into()))
                .doc("Via size: 'rule' for netclass via, or 'diameter/drill' such as 0.6/0.3."),
        )
        .with(
            ParamSpec::optional("layer_pair", ParamType::Text, Value::Text("F.Cu/B.Cu".into()))
                .doc("Active copper layer pair toggled when dropping a via."),
        )
        .with(
            ParamSpec::optional("mode", ParamType::Text, Value::Text("shove".into()))
                .doc("Conflict resolution mode: shove, walkaround, or ignore."),
        )
        .with(
            ParamSpec::optional("corner", ParamType::Text, Value::Text("45".into()))
                .doc("Corner style: 45, 90, or arc."),
        )
        .with(
            ParamSpec::optional("posture", ParamType::Text, Value::Text("straight_first".into()))
                .doc("Corner posture: straight_first or angled_first."),
        )
}

/// Tool options schema for the interactive Drag tool.
pub fn drag_tool_options() -> Schema {
    DragTool::default().options()
}

/// Tool options schema for the interactive Move tool.
pub fn move_tool_options() -> Schema {
    MoveTool::default().options()
}

/// Tool options schema for the interactive Draw tool.
pub fn draw_tool_options() -> Schema {
    DrawTool::default().options()
}

/// Return the tool options schema for a Part B canvas tool by ID.
pub fn tool_options(tool_id: &str) -> Option<Schema> {
    match tool_id {
        "route" => Some(route_tool_options()),
        DRAG_TOOL_ID => Some(drag_tool_options()),
        MOVE_TOOL_ID => Some(move_tool_options()),
        id if id == DRAW_TOOL_ID || id.starts_with("draw.") => Some(draw_tool_options()),
        _ => None,
    }
}

fn require_board(e: &Engine) -> Result<(), String> {
    if e.board().is_err() {
        Err("No board is open".into())
    } else {
        Ok(())
    }
}

fn require_active_route(e: &Engine) -> Result<(), String> {
    require_board(e)?;
    if e.route.is_none() {
        Err("No route is in progress".into())
    } else {
        Ok(())
    }
}

const DEFAULT_BINDINGS: &[(&str, &[&str])] = &[
    ("board.new", &["Ctrl+N"]),
    ("board.open", &["Ctrl+O"]),
    ("board.save", &["Ctrl+S"]),
    ("edit.copy", &["Ctrl+C"]),
    ("edit.duplicate", &["Ctrl+D"]),
    ("edit.flip", &["F"]),
    ("edit.move", &["M"]),
    ("edit.repeat", &["."]),
    ("edit.rotate", &["R"]),
    ("grid.fast1", &["Alt+1"]),
    ("grid.fast2", &["Alt+2"]),
    ("grid.next", &["N"]),
    ("grid.prev", &["Shift+N"]),
    ("layer.next", &["+"]),
    ("layer.prev", &["-"]),
    ("route.begin", &["X"]),
    ("route.drag", &["G"]),
    ("route.finish", &["End"]),
    ("route.via", &["V"]),
    ("select.all", &["Ctrl+A"]),
    ("select.connected", &["U"]),
    ("view.back", &["Alt+Left"]),
    ("view.forward", &["Alt+Right"]),
    ("view.toggle_units", &["Ctrl+U"]),
    ("view.zoom_in", &["Ctrl++", "Ctrl+="]),
    ("view.zoom_out", &["Ctrl+-"]),
    ("zone.fill_all", &["B"]),
];

const TITLE_OVERRIDES: &[(&str, &str)] = &[
    ("edit.lock", "Lock Objects"),
    ("edit.unlock", "Unlock Objects"),
    ("route.drag", "Drag Segment or Corner"),
    ("route.layer_pair", "Define Layer Pair"),
    ("route.mode", "Set Conflict Mode"),
    ("route.next_mode", "Cycle Conflict Mode"),
    ("route.optimise", "Optimise Routes"),
    ("route.toggle_posture", "Toggle Corner Posture"),
    ("route.use_pair", "Use Layer Pair"),
    ("route.via_size", "Set Via Size"),
    ("route.via_type", "Set Via Type"),
    ("route.width", "Set Track Width"),
];

const ACTIVE_ROUTE_COMMANDS: &[&str] = &[
    "route.auto",
    "route.commit",
    "route.follow",
    "route.shove",
    "route.to",
    "route.undo",
    "route.via",
];

fn icon_for(id: &str) -> Option<&'static str> {
    match id {
        "board.new" => Some("new"),
        "board.open" | "import.board" => Some("open"),
        "board.save" | "board.save_template" => Some("save"),
        "edit.undo" | "route.undo" => Some("undo"),
        "edit.redo" => Some("redo"),
        "edit.flip" | "place.flip" | "view.flip" => Some("flip-board"),
        "view.zoom_in" => Some("zoom-in"),
        "view.zoom_out" => Some("zoom-out"),
        "view.fit" | "view.fit_board" | "view.fit_selection" => Some("zoom-fit"),
        "route.via" | "route.via_type" => Some("via"),
        "route.options" | "route.mode" | "route.next_mode" | "route.width" | "route.via_size"
        | "route.layer_pair" | "route.use_pair" | "route.toggle_posture" | "route.arc_radius" => {
            Some("route-settings")
        }
        "zone.keepout" => Some("rule-area"),
        _ if id.starts_with("route.") => Some("route"),
        _ if id.starts_with("via.") => Some("via"),
        _ if id.starts_with("place.") => Some("place"),
        _ if id.starts_with("zone.") || id.starts_with("plane.") => Some("zone"),
        _ if id.starts_with("area.") || id.starts_with("region.") => Some("rule-area"),
        _ if id.starts_with("diffpair.") || id.starts_with("matched.") => Some("differential-pair"),
        _ if id.starts_with("check.") => Some("inspect"),
        _ if id.starts_with("find.") || id.starts_with("query.") => Some("search"),
        _ if id.starts_with("layer.") => Some("layers"),
        _ if id.starts_with("select.") => Some("select"),
        _ if id.starts_with("history.") || id.starts_with("checkpoint.") => Some("history"),
        _ if id.starts_with("net") => Some("nets"),
        _ if id.starts_with("rules.") || id.starts_with("rule.") || id.starts_with("fab.") => {
            Some("settings")
        }
        _ => None,
    }
}

/// Apply Part B command specifications, fixed menu locations, icons, default bindings, and
/// disabled-reason predicates to `reg`.
pub(crate) fn apply(reg: &mut Registry) {
    for &(id, keys) in DEFAULT_BINDINGS {
        reg.update_spec(id, |spec| {
            for &key in keys {
                if !spec.bindings.iter().any(|b| b == key) {
                    spec.bindings.push(key.to_owned());
                }
            }
        });
    }

    for &(id, title) in TITLE_OVERRIDES {
        reg.update_spec(id, |spec| {
            spec.title = title.to_owned();
        });
    }

    let ids: Vec<String> = reg.iter().map(|s| s.id.clone()).collect();
    for id in ids {
        if let Some(icon) = icon_for(&id) {
            reg.update_spec(&id, |spec| {
                if spec.icon.is_none() {
                    spec.icon = Some(icon.to_owned());
                }
            });
        }
    }

    for &id in PART_B_BOARD_COMMANDS {
        if !reg.has_enabled(id) {
            reg.set_enabled(id, Box::new(require_board));
        }
    }

    for &id in ACTIVE_ROUTE_COMMANDS {
        if !reg.has_enabled(id) {
            reg.set_enabled(id, Box::new(require_active_route));
        }
    }
}
