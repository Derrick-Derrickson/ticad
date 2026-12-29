//! `inspect.footprint_associations` (T3.157, `REQ_LIB_111`, `REQ_RUL_187`): how each placed
//! footprint is associated with its library source and its netlist symbol. The report is
//! `ticad_lib::assoc`; it changes nothing.

use std::path::Path;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::jobs::JobCtx;
use ticad_engine::command::{Params, Value};
use ticad_engine::library_compare::differences;
use ticad_engine::structure::{parse_netlist, FootprintLibs};
use ticad_engine::{Engine, Reply};
use ticad_fab::report::{csv_table, ReportFormat};
use ticad_lib::assoc::{associations, report, Association, NetlistComponent, NetlistSource, COLUMNS};
use ticad_lib::compare::Tolerance;
use ticad_model::Board;
use ticad_project::Project;

const ID: &str = "inspect.footprint_associations";
const DEFAULT_LIMIT: i64 = 200;

/// The components of the netlist stored with the project: `None` when there is none, an error
/// when there is one that cannot be read.
fn stored_netlist(board_path: Option<&Path>) -> Result<Option<Vec<NetlistComponent>>, String> {
    let Some(project) = board_path.and_then(|p| Project::open_lenient(p).ok()) else {
        return Ok(None);
    };
    let Some(text) = project.last_netlist().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let netlist = parse_netlist(&text).map_err(|e| e.to_string())?;
    Ok(Some(
        netlist
            .comps
            .into_iter()
            .map(|c| NetlistComponent { reference: c.reference, symbol_path: c.symbol_path, footprint: c.footprint })
            .collect(),
    ))
}

/// The rows, and what the reader of them should also know. `None` if the job was cancelled.
fn collect(ctx: &JobCtx, board: &Board, board_path: Option<&Path>) -> Option<(Vec<Association>, Vec<String>)> {
    let libs = FootprintLibs::new(&[], board_path);
    let total = board.footprints.len();
    let statuses = differences(board, &libs, &Tolerance::default(), |i| {
        ctx.progress(i, total);
        !ctx.cancelled()
    });
    if ctx.cancelled() {
        return None;
    }
    let mut notes = Vec::new();
    let netlist = stored_netlist(board_path);
    let source = match &netlist {
        Ok(Some(components)) => NetlistSource::Read(components),
        Ok(None) => NetlistSource::None,
        Err(why) => {
            notes.push(format!("the stored netlist cannot be read: {why}"));
            NetlistSource::Unreadable
        }
    };
    Some((associations(board, &statuses, source), notes))
}

fn run(e: &mut Engine, p: &Params) -> Result<Reply, String> {
    let file = p.str("file").unwrap_or_default().trim().to_owned();
    let format = match p.str("format").unwrap_or("auto").trim() {
        "" | "auto" if Path::new(&file).extension().is_some_and(|x| x.eq_ignore_ascii_case("csv")) => ReportFormat::Csv,
        "" | "auto" => ReportFormat::Text,
        "text" => ReportFormat::Text,
        "csv" => ReportFormat::Csv,
        other => return Err(format!("unknown format `{other}` (expected text, csv, or auto)")),
    };
    let limit = usize::try_from(p.int("limit").unwrap_or(DEFAULT_LIMIT)).map_err(|_| "`limit` cannot be negative")?;
    let snapshot = e.snapshot().map_err(|e| e.to_string())?;
    let board_path = e.board_path();
    Ok(e.run_job(
        ID,
        "Footprint associations",
        move |ctx| collect(ctx, &snapshot.board, board_path.as_deref()),
        move |_, out| {
            let (rows, notes) = match out {
                Ok(Some(found)) => found,
                Ok(None) => return Reply::error(format!("{ID}: cancelled")),
                Err(why) => return Reply::error(format!("{ID}: {why}")),
            };
            // A file holds the whole table; `limit` only cuts the reply.
            let body = match format {
                ReportFormat::Csv => csv_table(&COLUMNS, &rows.iter().map(Association::cells).collect::<Vec<_>>()),
                _ => report(&rows, &notes, if file.is_empty() { limit } else { usize::MAX }),
            };
            if file.is_empty() {
                return Reply::text(body);
            }
            match std::fs::write(&file, body) {
                Ok(()) => {
                    let mut lines = vec![format!("{ID}: wrote {} rows to {file}", rows.len())];
                    lines.extend(notes);
                    Reply::text(lines.join("\n"))
                }
                Err(why) => Reply::error(format!("{ID}: {file}: {why}")),
            }
        },
    ))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new(ID, "Footprint Associations");
    s.description = "List every placed footprint with its library source and whether that resolves and matches, its schematic symbol link and whether the netlist's footprint agrees, as a table or CSV.".into();
    s.keywords = ["footprint", "association", "library", "netlist", "symbol", "link", "report", "csv"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::optional("format", ParamType::Text, Value::Text("auto".into()))
            .doc("Format: text, csv, or auto (from the file extension, default text)."),
        ParamSpec::optional("file", ParamType::Text, Value::Text(String::new())).doc("File to write; omit to get the table as the reply."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(DEFAULT_LIMIT)).doc("The most footprints a text reply lists."),
    ];
    s.menu = Some("Tools/Query".into());
    s.example = Some("inspect.footprint_associations format=csv".into());
    s.read_only = true;
    s.long = true;
    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| match run(e, p) {
            Ok(reply) => reply,
            Err(message) => Reply::error(format!("{ID}: {message}")),
        }),
    )
}
