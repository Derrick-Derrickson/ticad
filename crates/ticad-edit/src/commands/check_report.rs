//! DRC report command: `check.report FILE [format]` (T2.557, REQ_RUL_166).

use std::path::PathBuf;

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_drc::{parse_report_format, ReportFormat};
use ticad_engine::command::Value;
use ticad_engine::EngineError;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.report", "Write DRC Report");
    s.description = "Run DRC and write a report in text, HTML, or JSON format to a file.".into();
    s.keywords = vec!["drc".into(), "report".into(), "html".into(), "json".into()];
    s.menu = Some("Tools/Export DRC Report".into());
    s.mcp_name = Some("check_report".into());
    s.example = Some("check.report drc_report.json json".into());
    s.read_only = true;
    s.long = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Output file path for the DRC report."),
        ParamSpec::optional("format", ParamType::Text, Value::Text("auto".into()))
            .doc("Report format: text, html, json, or auto (inferred from file extension, default text)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let file = p.str("file").unwrap_or("").trim();
            if file.is_empty() {
                return reply(Err(EngineError("check.report: file path must not be empty".into())));
            }
            let path = PathBuf::from(file);
            let fmt_raw = p.str("format").unwrap_or("auto").trim();
            let format = if fmt_raw.is_empty() || fmt_raw.eq_ignore_ascii_case("auto") {
                ReportFormat::from_path(&path).unwrap_or(ReportFormat::Text)
            } else {
                match parse_report_format(fmt_raw) {
                    Some(f) => f,
                    None => {
                        return reply(Err(EngineError(format!(
                            "check.report: unknown format '{fmt_raw}' (expected text, html, json, or auto)"
                        ))));
                    }
                }
            };
            reply(e.write_drc_report(&path, format))
        }),
    )?;

    Ok(())
}
