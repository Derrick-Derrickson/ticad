//! Design checks and fabrication outputs, over the engine's DRC and export methods.

use crate::commands::reply;
use crate::prefs::{PrefValue, Schema as PrefSchema, SettingDef};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::repair::{repair, MissingLayer};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::integrity::{check_integrity, Finding, Kind};
use ticad_model::{LayerId, Point, Rect};

/// Preference key controlling whether GUI DRC automatically refills out-of-date zones without prompting (REQ_RUL_102).
pub const PREF_DRC_ALWAYS_REFILL: &str = "drc.always_refill_zones";

/// Register DRC preferences into a preference [`PrefSchema`].
pub fn register_drc_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_DRC_ALWAYS_REFILL).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_DRC_ALWAYS_REFILL,
            "Editor",
            "Always refill zones before DRC",
            "Automatically refill out-of-date copper zones before running DRC from the GUI without prompting.",
            PrefValue::Bool(false),
        ));
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    register_with_plugins(r, crate::commands::script::PluginState::new(Vec::new()))
}

pub fn register_with_plugins(
    r: &mut Registry,
    plugins: std::sync::Arc<crate::commands::script::PluginState>,
) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_drc_prefs);
    let mut s = CommandSpec::new("check.drc", "Run DRC");
    s.description = "Run DRC (clearance, shorts, edge clearance, sizes, hole-to-hole, unconnected), optionally on a `region` X0,Y0,X1,Y1 in mm, listing at most `limit` violations.".into();
    s.keywords = vec!["design rules".into(), "check".into()];
    s.menu = Some("Tools/Run DRC".into());
    // The default limit is MCP's 30; the retired tl short form `drc` listed 20, so tl output grows
    // by up to ten violations (`drc 90,90,120,120` still takes the region positionally).
    s.aliases = vec!["drc".into()];
    s.tl_short = Some("drc".into());
    s.mcp_name = Some("drc".into());
    s.long = true;
    s.params = vec![
        ParamSpec::optional_keep("region", ParamType::NumList).doc("Optional region [x0, y0, x1, y1] in mm."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(30)).doc("Most violations listed (default 30)."),
        ParamSpec::optional("report", ParamType::Text, Value::Text("all".into())).doc("Report mode: `first` (first violation of a check per object) or `all` (default)."),
        ParamSpec::optional("refill", ParamType::Bool, Value::Bool(false)).doc("Refill out-of-date zones before running DRC (default false)."),
    ];
    s.example = Some("drc".into());
    r.register(
        s,
        Box::new(|e, p| {
            let region = match p.str("region").unwrap_or("").trim() {
                "" => None,
                s => {
                    let v: Option<Vec<f64>> = s.split(',').map(|x| x.trim().parse().ok()).collect();
                    let Some(v) = v.filter(|v| v.len() == 4) else {
                        return Reply::error("region: expected X0,Y0,X1,Y1 in mm");
                    };
                    Some(Rect::from_points(Point::mm(v[0], v[1]), Point::mm(v[2], v[3])))
                }
            };
            let report = match ticad_drc::parse_report_mode(p.str("report").unwrap_or("all")) {
                Some(m) => m,
                None => return Reply::error("report: expected first or all"),
            };
            if p.bool("refill").unwrap_or(false)
                && let Err(err) = e.fill_stale_zones()
            {
                return Reply::error(err.0);
            }
            // The report text is frozen; the stale-fill warning travels beside it (drc_reply).
            e.drc_reply_with(region, p.int("limit").unwrap_or(30).max(0) as usize, report)
        }),
    )?;

    let mut s = CommandSpec::new("fab.export", "Export fabrication outputs");
    s.description = "Export fabrication outputs into a directory: Gerber X2 per layer, Excellon drill files, the position file, and any BOM or placement outputs defined by [[output]] templates in ticad.toml next to the board.".into();
    s.keywords = vec!["gerber".into(), "drill".into(), "manufacturing".into()];
    s.menu = Some("File/Export fabrication outputs".into());
    s.aliases = vec!["fab_export".into()];
    s.mcp_name = Some("fab_export".into());
    s.long = true;
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Directory to write the fabrication outputs into (created if missing)."),
        ParamSpec::optional("refill", ParamType::Bool, Value::Bool(true)).doc("Refill out-of-date zones before generating outputs (default true)."),
    ];
    s.example = Some("fab.export out".into());
    let export_plugins = std::sync::Arc::clone(&plugins);
    r.register(
        s,
        Box::new(move |e, p| {
            let dir = std::path::PathBuf::from(p.str("path").unwrap_or(""));
            let refill = p.bool("refill").unwrap_or(true);
            e.fab_export_reply_with(dir, refill, export_plugins.exporter_generators())
        }),
    )?;

    let mut s = CommandSpec::new("fab.exporters", "List fabrication exporters");
    s.description = "List user-installed fabrication exporters from plugins and ticad.toml.".into();
    s.keywords = vec!["exporter".into(), "plugin".into(), "fabrication".into(), "list".into()];
    s.menu = Some("File/Export fabrication outputs".into());
    s.read_only = true;
    s.example = Some("fab.exporters".into());
    let list_plugins = std::sync::Arc::clone(&plugins);
    r.register(
        s,
        Box::new(move |e, _| reply(e.fab_exporters(&list_plugins.exporter_infos()))),
    )?;

    let mut s = CommandSpec::new("check.integrity", "Check board integrity");
    s.description = "List the board's integrity findings (duplicate uuids, items on layers the board does not define, orphaned nets, variant entries and net groups that name missing things), numbered for `check.repair`.".into();
    s.keywords = vec!["integrity".into(), "check".into(), "orphan".into(), "duplicate".into()];
    s.menu = Some("Tools/Check integrity".into());
    s.mcp_name = Some("integrity".into());
    s.example = Some("check.integrity".into());
    r.register(s, Box::new(|e, _| reply(integrity_list(e))))?;

    let mut s = CommandSpec::new("check.repair", "Repair integrity findings");
    s.description = "Repair the integrity findings numbered by `check.integrity` (all when `findings` is empty) as one commit that one undo reverses, with `layer=<name>` moving items on a missing layer there or `layer=remove` deleting them, and report every change and any finding left unrepaired.".into();
    s.keywords = vec!["integrity".into(), "repair".into(), "fix".into()];
    s.menu = Some("Tools/Repair integrity".into());
    s.mcp_name = Some("repair_integrity".into());
    s.long = true;
    s.params = vec![ParamSpec::optional("findings", ParamType::Text, Value::Text(String::new())), ParamSpec::optional("layer", ParamType::Text, Value::Text(String::new()))];
    s.example = Some("check.repair 1,2".into());
    r.register(s, Box::new(|e, p| reply(integrity_repair(e, p.str("findings").unwrap_or(""), p.str("layer").unwrap_or("")))))
}

/// The integrity findings of the open board, in the order `check.integrity` numbers them.
fn integrity_list(e: &mut Engine) -> Result<String, EngineError> {
    let all = check_integrity(e.board()?);
    if all.is_empty() {
        return Ok("no integrity findings\n".into());
    }
    Ok(all.iter().enumerate().map(|(i, f)| format!("{}. {:?} {}: {}\n", i + 1, f.kind, f.object, f.message)).collect())
}

/// Repair the chosen findings (`pick`: numbers from `check.integrity`, empty for all) as one
/// named commit. `layer` says what happens to items on a missing layer.
fn integrity_repair(e: &mut Engine, pick: &str, layer: &str) -> Result<String, EngineError> {
    let all = check_integrity(e.board()?);
    let picked: Vec<Finding> = if pick.trim().is_empty() || pick.trim() == "all" {
        all
    } else {
        let mut v = Vec::new();
        for tok in pick.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()) {
            let n = tok.parse::<usize>().ok().filter(|n| (1..=all.len()).contains(n)).ok_or_else(|| EngineError(format!("finding {tok}: no such finding (check.integrity lists 1 to {})", all.len())))?;
            v.push(all[n - 1].clone());
        }
        v
    };
    if picked.is_empty() {
        return Ok("no integrity findings to repair\n".into());
    }
    let missing = match layer.trim() {
        "" if picked.iter().any(|f| f.kind == Kind::ItemLayerMissing) => {
            return Err(EngineError("an item is on a layer the board does not define: give layer=<name> to move it there, or layer=remove to delete it".into()));
        }
        "" | "remove" => MissingLayer::Remove,
        name => {
            let board = e.board()?;
            let l = LayerId::from_name(name).filter(|l| board.layers.iter().any(|d| d.id == *l)).ok_or_else(|| EngineError(format!("layer {name} is not on the board")))?;
            MissingLayer::Move(l)
        }
    };
    let rep = repair(e.board()?, &picked, missing);
    let mut out = String::new();
    for a in &rep.actions {
        out.push_str(a);
        out.push('\n');
    }
    for f in &rep.skipped {
        out.push_str(&format!("not repaired ({:?} {}): no automatic repair\n", f.kind, f.object));
    }
    if rep.ops.is_empty() {
        return Ok(out + "nothing repaired\n");
    }
    e.s_mut()?.apply_named("repair integrity", rep.ops).map_err(|x| EngineError(x.0))?;
    out.push_str(&format!("{} change(s) made as one commit; one undo reverses them\n", rep.actions.len()));
    Ok(out)
}
