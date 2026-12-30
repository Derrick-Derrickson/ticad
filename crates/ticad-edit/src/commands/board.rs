//! Board and file family: open, save, info, new, outline, netlist import, rules reload.
//! Handlers only convert parameters and call the `Engine` methods; replies are unchanged.

use crate::documents::DocumentsHandle;
use crate::net_colours::NetColoursHandle;
use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use ticad_engine::command::Value;
use super::lib_recent::noting_placed;
use super::reply;
use ticad_engine::{Engine, Outline, Reply};

fn nums(s: &str, sep: &[char]) -> Option<Vec<f64>> {
    s.split(sep).map(|x| x.trim().parse().ok()).collect()
}

/// `X0,Y0,X1,Y1[,rR]` as used by `ticad new --outline`.
fn rect_outline(s: &str) -> Result<Outline, String> {
    let usage = || format!("outline '{s}': expected X0,Y0,X1,Y1[,rRADIUS] in mm");
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() < 4 || parts.len() > 5 {
        return Err(usage());
    }
    let v = nums(&parts[..4].join(","), &[',']).filter(|v| v.len() == 4).ok_or_else(usage)?;
    let r = match parts.get(4) {
        Some(p) => p.trim().strip_prefix('r').and_then(|x| x.parse().ok()).ok_or_else(usage)?,
        None => 0.0,
    };
    Ok(Outline::Rect { x0: v[0], y0: v[1], x1: v[2], y1: v[3], r })
}

fn text(name: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamType::Text, Value::Text(String::new()))
}

fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s
}

/// Preference key controlling periodic autosave snapshots in local history (REQ_UI_183).
pub const PREF_AUTOSAVE_HISTORY: &str = "editor.autosave_history";
/// Preference key for the periodic autosave history interval in seconds (REQ_UI_183).
pub const PREF_AUTOSAVE_SECS: &str = "editor.autosave_history_interval_secs";

/// Register board/history preferences into a preference [`PrefSchema`].
pub fn register_board_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_AUTOSAVE_HISTORY).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_AUTOSAVE_HISTORY,
            "Editor",
            "Autosave versions to history",
            "Periodically record unsaved changes to the local version history at the autosave interval.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_AUTOSAVE_SECS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_AUTOSAVE_SECS,
            "Editor",
            "Autosave history interval (seconds)",
            "Interval in seconds between automatic local history versions when autosave history is enabled.",
            PrefValue::Int(300),
        ));
    }
}

/// Open the board at `path` as `board.open` does, also for `project.open_file` and
/// `project.open_recent`: queued as a document tab when a GUI is attached. `shown` names the
/// board in the reply to a queued open.
pub(super) fn open_board(
    e: &mut Engine,
    docs: &DocumentsHandle,
    net_colours: &NetColoursHandle,
    path: &Path,
    shown: &str,
) -> Reply {
    if !shown.is_empty() && docs.request_open(path) {
        return Reply::text(format!("board open requested {shown}"));
    }
    let res = e.open(path);
    if res.is_ok()
        && let Some(bp) = e.board_path()
    {
        let _ = net_colours.load_from_project(&bp);
    }
    reply(res)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let _ = reg.prefs().register_schema(register_board_prefs);
    let docs_open = reg.documents();
    let net_colours_open = reg.net_colours();
    let mut s = spec("board.open", "Open Board", "Open a KiCad .kicad_pcb board and return a summary (outline, layers, rules, unrouted count), or, when a GUI is attached, queue opening or reloading it in a document tab on the next UI poll and reply that the open was requested, after which board.info gives the summary once the tab is active.");
    s.keywords = ["open", "load", "file", "board", "pcb"].iter().map(|k| k.to_string()).collect();
    s.example = Some("board.open path=board.kicad_pcb".into());
    s.params = vec![ParamSpec::required("path", ParamType::Text).doc("Path to a .kicad_pcb board or a .ticad_dwg drawing.")];
    s.mcp_name = Some("board_open".into());
    s.menu = Some("File/Open".into());
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let path_str = p.str("path").unwrap_or_default();
            open_board(e, &docs_open, &net_colours_open, &PathBuf::from(path_str), path_str)
        }),
    )?;

    let mut s = spec("board.save", "Save Board", "Save the board in KiCad format, losslessly for untouched items, overwriting the opened file when the path is empty.");
    s.keywords = ["save", "write", "file", "board"].iter().map(|k| k.to_string()).collect();
    s.example = Some("board.save path=copy.kicad_pcb".into());
    s.params = vec![ParamSpec::optional_keep("path", ParamType::Text).doc("Output path; omit to overwrite the opened file.")];
    s.mcp_name = Some("board_save".into());
    s.tl_short = Some("save".into());
    s.menu = Some("File/Save".into());
    reg.register(s,
        Box::new(|e: &mut Engine, p| {
            let path = p.str("path").filter(|x| !x.is_empty());
            reply(e.save(path.map(Path::new)))
        }),
    )?;

    let mut s = spec("board.info", "Show Board Info", "Board summary: outline, copper stack, counts, design rules, netclasses, unrouted count.");
    s.keywords = ["info", "summary", "board", "stack", "rules"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("File/Board info".into());
    s.example = Some("board.info".into());
    s.mcp_name = Some("board_info".into());
    s.tl_short = Some("?i".into());
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, _| reply(e.info())))?;

    let mut s = spec("board.new", "New Board", "Create an empty board file (refuses to overwrite) and open it.");
    s.keywords = ["new", "create", "empty", "board", "file"].iter().map(|k| k.to_string()).collect();
    s.params = vec![
        ParamSpec::required("path", ParamType::Text),
        ParamSpec::optional("layers", ParamType::Int, Value::Int(2)),
        text("planes"),
        text("outline"),
        text("template"),
        text("rules"),
    ];
    s.example = Some("board.new path=new.kicad_pcb layers=4 planes=In1.Cu,In2.Cu outline=0,0,60,45,r2".into());
    s.menu = Some("File/New".into());
    let net_colours_new = reg.net_colours();
    reg.register(s,
        Box::new(move |e: &mut Engine, p| {
            let template = p.str("template").filter(|x| !x.is_empty()).map(PathBuf::from);
            let rules = p.str("rules").filter(|x| !x.is_empty()).map(PathBuf::from);
            let layers = match usize::try_from(p.int("layers").unwrap_or(2)) {
                Ok(n) => n,
                Err(_) => return Reply::error(format!("{} copper layers: use 1, 2, 4...", p.int("layers").unwrap_or(2))),
            };
            let planes: Vec<String> = p.str("planes").unwrap_or_default().split(',').map(|x| x.trim().to_owned()).filter(|x| !x.is_empty()).collect();
            let outline = match p.str("outline").filter(|x| !x.is_empty()).map(rect_outline).transpose() {
                Ok(o) => o,
                Err(m) => return Reply::error(m),
            };
            let res = e.new_board_from(Path::new(p.str("path").unwrap_or_default()), template.as_deref(), rules.as_deref(), layers, &planes, outline);
            if res.is_ok()
                && let Some(bp) = e.board_path()
            {
                let _ = net_colours_new.load_from_project(&bp);
            }
            reply(res)
        }),
    )?;

    let docs_close = reg.documents();
    let mut s = spec("board.close", "Close Board", "Close the active board or a named open board.");
    s.keywords = ["close", "board", "document", "tab"].iter().map(|k| k.to_string()).collect();
    s.params = vec![ParamSpec::optional_keep("board", ParamType::Text).doc("Board name or path to close; omit to close the active board.")];
    s.example = Some("board.close".into());
    s.menu = Some("File/Close".into());
    s.read_only = true;
    reg.register(
        s,
        Box::new(move |_, p| {
            let target = p.str("board").filter(|x| !x.is_empty());
            match docs_close.request_close(target) {
                Ok(true) => Reply::text("board close requested"),
                Ok(false) => Reply::text("board close: no document manager attached"),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let docs_switch = reg.documents();
    let mut s = spec("board.switch", "Switch Board", "Switch the active view to another open board.");
    s.keywords = ["switch", "board", "document", "tab"].iter().map(|k| k.to_string()).collect();
    s.params = vec![ParamSpec::required("board", ParamType::Text).doc("Open board name or path to switch to.")];
    s.example = Some("board.switch board=main".into());
    s.menu = Some("File/Switch board".into());
    s.read_only = true;
    reg.register(
        s,
        Box::new(move |_, p| {
            let target = p.str("board").unwrap_or_default();
            match docs_switch.request_switch(target) {
                Ok(true) => Reply::text(format!("board switch {}", target.trim())),
                Ok(false) => Reply::text(format!("board switch {}: no document manager attached", target.trim())),
                Err(e) => Reply::error(e),
            }
        }),
    )?;

    let mut s = spec("board.save_template", "Save Board as Template", "Write the current board without components, nets and routing as a template project named after the directory (outline, layers, title block, rules and mounting holes are kept).");
    s.keywords = ["template", "save", "board", "rules", "new"].iter().map(|k| k.to_string()).collect();
    s.params = vec![ParamSpec::required("path", ParamType::Text)];
    s.example = Some("board.save_template path=templates/mine".into());
    s.menu = Some("File/Save as template".into());
    reg.register(s,
        Box::new(|e: &mut Engine, p| {
            let dir = PathBuf::from(p.str("path").unwrap_or_default());
            let name = match dir.file_name().and_then(|n| n.to_str()) {
                Some(n) => n.to_owned(),
                None => return Reply::error(format!("{}: give a directory name", dir.display())),
            };
            reply(e.save_template(&dir, &name))
        }),
    )?;

    let mut s = spec(
        "board.outline",
        "Set Board Outline",
        "Set the board outline (Edge.Cuts) from a rectangle x0,y0,x1,y1 in mm with optional corner radius or from a polygon of points, replacing the old outline and clearing undo history.",
    );
    s.keywords = ["outline", "edge", "cuts", "shape", "board"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("File/Board outline".into());
    s.params = vec![
        ParamSpec::optional_keep("rect", ParamType::NumList).doc("Rectangle [x0, y0, x1, y1] in mm."),
        ParamSpec::optional("radius", ParamType::Num, Value::Num(0.0)).unit("mm").doc("Corner radius in mm for the rectangle."),
        ParamSpec::optional_keep("points", ParamType::PointList).doc("Or a polygon: [[x, y], ...] in mm."),
    ];
    s.mcp_name = Some("board_outline".into());
    s.tl_short = Some("outline".into());
    s.example = Some("board.outline rect=0,0,60,45 radius=2".into());
    reg.register(s,
        Box::new(|e: &mut Engine, p| {
            let (rect, points) = (p.str("rect").unwrap_or_default(), p.str("points").unwrap_or_default());
            let o = if !points.is_empty() {
                // "x,y x,y ..." (whitespace between points)
                let pts: Option<Vec<(f64, f64)>> =
                    points.split_whitespace().map(|q| nums(q, &[',']).filter(|v| v.len() == 2).map(|v| (v[0], v[1]))).collect();
                match pts {
                    Some(v) => Outline::Poly(v),
                    None => return Reply::error("points: expected 'x,y x,y ...' in mm"),
                }
            } else if !rect.is_empty() {
                match nums(rect, &[',']).filter(|v| v.len() == 4) {
                    Some(r) => Outline::Rect { x0: r[0], y0: r[1], x1: r[2], y1: r[3], r: p.num("radius").unwrap_or(0.0) },
                    None => return Reply::error("rect: expected x0,y0,x1,y1 in mm"),
                }
            } else {
                return Reply::error("give rect x0,y0,x1,y1 (with optional radius) or points x,y x,y ...");
            };
            reply(e.set_outline(o))
        }),
    )?;

    let mut s = spec(
        "netlist.import",
        "Import Netlist",
        "Update the board from a KiCad-format netlist (.net): adds footprints the board lacks (from `libs`, the board's folder and KiCad's libraries), sets every pad net, and checks netlist pins against footprint pads.",
    );
    s.keywords = ["netlist", "import", "schematic", "footprints", "nets"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("File/Import netlist".into());
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Path to the .net file."),
        ParamSpec::optional_keep("libs", ParamType::TextList).doc("Extra footprint folders (.pretty libraries, or folders holding them or .kicad_mod files)."),
    ];
    s.mcp_name = Some("netlist_import".into());
    s.tl_short = Some("netlist".into());
    s.example = Some("netlist.import path=board.net libs=lib1,lib2".into());
    let user = reg.user_libraries();
    let prefs = reg.prefs();
    reg.register(s,
        Box::new(move |e: &mut Engine, p| {
            let libs: Vec<PathBuf> = p.str("libs").unwrap_or_default().split(',').map(str::trim).filter(|x| !x.is_empty()).map(PathBuf::from).collect();
            let path = Path::new(p.str("path").unwrap_or_default());
            reply(noting_placed(&user, &prefs, e, |e| e.import_netlist_with(path, &libs)))
        }),
    )?;

    let mut s = spec("rules.reload", "Reload Rules", "Re-read the project rules (netclasses in .kicad_pro, custom rules in .kicad_dru).");
    s.keywords = ["rules", "reload", "netclass", "drc", "design"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("File/Reload rules".into());
    s.example = Some("rules.reload".into());
    reg.register(s, Box::new(|e: &mut Engine, _| reply(e.reload_rules())))?;

    let mut s = spec("rules.load_profile", "Load Capability Profile", "Load a capability profile (a TOML file of named track, space, drill, annular ring, mask web and aspect ratio limits) as ordinary design rules, in one undoable commit that replaces the profile's earlier rules.");
    s.keywords = ["rules", "profile", "limits", "fabricator", "capability", "drc"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Edit/Load capability profile".into());
    s.params = vec![ParamSpec::required("file", ParamType::Text)];
    s.example = Some("rules.load_profile profiles/generic-class2.toml".into());
    reg.register(s, Box::new(|e: &mut Engine, p| reply(e.load_profile(Path::new(p.str("file").unwrap_or_default())))))
}
