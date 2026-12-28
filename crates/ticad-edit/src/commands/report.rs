//! Report command: `report.run KIND [format=] [file=] [scope=]` (REQ_RUL_181, REQ_RUL_182).

use std::path::Path;

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_fab::report::{ReportFormat, ReportKind};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("report.run", "Run Report");
    s.description = "Report board statistics, board info, footprints or unrouted connections as text, CSV or JSON, in the reply or in a file.".into();
    s.keywords = vec!["report".into(), "statistics".into(), "csv".into(), "export".into()];
    s.menu = Some("Tools/Query".into());
    s.mcp_name = Some("report".into());
    s.example = Some("report.run statistics format=csv file=statistics.csv".into());
    s.read_only = true;
    s.long = true;
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("Report: statistics, info, footprints, or unrouted."),
        ParamSpec::optional("format", ParamType::Text, Value::Text("auto".into()))
            .doc("Format: text, csv, json, or auto (from the file extension, default text)."),
        ParamSpec::optional("file", ParamType::Text, Value::Text(String::new())).doc("File to write; omit to get the report as the reply."),
        ParamSpec::optional("scope", ParamType::Text, Value::Text("board".into()))
            .doc("board (default) or selection (statistics of the selected objects)."),
    ];
    let selection = r.selection();
    r.register(s, Box::new(move |e, p| reply(run(e, p, &selection))))
}

fn run(e: &mut Engine, p: &Params, selection: &SelectionHandle) -> Result<String, EngineError> {
    let bad = |m: String| EngineError(format!("report.run: {m}"));
    let kind = ReportKind::parse(p.str("kind").unwrap_or("").trim()).map_err(bad)?;
    let file = p.str("file").unwrap_or("").trim();
    let format = match p.str("format").unwrap_or("auto").trim() {
        "" | "auto" => Path::new(file)
            .extension()
            .and_then(|x| ReportFormat::parse(&x.to_string_lossy().to_ascii_lowercase()).ok())
            .unwrap_or(ReportFormat::Text),
        f => ReportFormat::parse(f).map_err(bad)?,
    };
    let selected = match p.str("scope").unwrap_or("board").trim() {
        "" | "board" => None,
        "selection" => {
            let items = selection.items();
            if items.is_empty() {
                return Err(bad("nothing is selected".into()));
            }
            Some(items)
        }
        other => return Err(bad(format!("unknown scope `{other}` (expected board or selection)"))),
    };
    let report = e.report(kind, selected.as_deref())?;
    let body = report.render(format);
    if file.is_empty() {
        return Ok(body);
    }
    std::fs::write(file, body).map_err(|x| bad(format!("{file}: {x}")))?;
    Ok(format!("wrote {} report ({} rows) to {file}", kind.name(), report.rows.len()))
}
