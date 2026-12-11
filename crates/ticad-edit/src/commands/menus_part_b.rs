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
use ticad_model::layerdefs::RouteLayerPairs;
use ticad_route::{RouteSettings, ViaChoice, WidthChoice};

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

fn option_from_spec(
    reg: &Registry,
    cmd_id: &str,
    param_name: &str,
    out_name: &str,
    default: String,
    fallback_doc: &str,
) -> ParamSpec {
    let base = reg
        .get(cmd_id)
        .and_then(|s| s.params.iter().find(|p| p.name == param_name));
    let ty = base.map_or(ParamType::Text, |p| p.ty);
    let doc = base
        .map(|p| p.doc.as_str())
        .filter(|d| !d.is_empty())
        .unwrap_or(fallback_doc);
    let mut spec = ParamSpec::optional(out_name, ty, Value::Text(default)).doc(doc);
    if let Some(unit) = base.and_then(|p| p.unit.as_deref()) {
        spec = spec.unit(unit);
    }
    spec
}

fn format_width_choice(w: WidthChoice) -> String {
    match w {
        WidthChoice::Rule => "rule".into(),
        WidthChoice::Fixed(nm) => format!("{}mm", nm as f64 / 1_000_000.0),
    }
}

fn format_via_choice(v: ViaChoice) -> String {
    match v {
        ViaChoice::Rule => "rule".into(),
        ViaChoice::Fixed { size, drill } => {
            format!("{}/{}", size as f64 / 1_000_000.0, drill as f64 / 1_000_000.0)
        }
    }
}

/// Tool options schema for the interactive Route tool (UIG-012), derived from
/// `RouteSettings` and the `route.options` / `route.use_pair` command schemas.
pub fn route_tool_options_from(settings: &RouteSettings, reg: &Registry) -> Schema {
    let default_pair = RouteLayerPairs::default().active.unwrap_or_default();
    Schema::new()
        .with(option_from_spec(
            reg,
            "route.options",
            "width",
            "width",
            format_width_choice(settings.width_choice),
            "Track width: \"rule\" (from netclass) or a length in mm.",
        ))
        .with(option_from_spec(
            reg,
            "route.options",
            "via",
            "via_size",
            format_via_choice(settings.via_choice),
            "Via size/drill: \"rule\" (from netclass) or \"<size>/<drill>\" in mm.",
        ))
        .with(option_from_spec(
            reg,
            "route.use_pair",
            "name",
            "layer_pair",
            default_pair,
            "Active copper layer pair toggled when dropping a via.",
        ))
        .with(option_from_spec(
            reg,
            "route.options",
            "mode",
            "mode",
            settings.conflict_mode.as_str().into(),
            "Conflict mode.",
        ))
        .with(option_from_spec(
            reg,
            "route.options",
            "corner",
            "corner",
            settings.corner_style.as_str().into(),
            "Corner style.",
        ))
        .with(option_from_spec(
            reg,
            "route.options",
            "posture",
            "posture",
            settings.posture.as_str().into(),
            "Two-segment posture.",
        ))
}

/// Tool options schema for the interactive Route tool (UIG-012).
pub fn route_tool_options() -> Schema {
    let engine = Engine::new();
    let reg = super::registry();
    route_tool_options_from(&engine.route_settings, &reg)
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
}
