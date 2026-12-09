//! DFM findings import and export commands: `check.import_findings` and `check.export_findings`
//! (T2.528, REQ_OUT_188, REQ_OUT_189).

use std::path::PathBuf;

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::EngineError;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut imp = CommandSpec::new("check.import_findings", "Import DFM findings");
    imp.description = "Import external manufacturability findings from a JSON file as navigable external markers.".into();
    imp.keywords = vec!["dfm".into(), "findings".into(), "import".into(), "markers".into(), "external".into()];
    imp.menu = Some("Tools/Import DFM Findings".into());
    imp.mcp_name = Some("check_import_findings".into());
    imp.example = Some("check.import_findings findings.json".into());
    imp.read_only = true;
    imp.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the JSON findings file to import."),
    ];
    r.register(
        imp,
        Box::new(|e, p| {
            let file = p.str("file").unwrap_or("").trim();
            if file.is_empty() {
                return reply(Err(EngineError("findings file path must not be empty".into())));
            }
            reply(e.import_findings(&PathBuf::from(file)))
        }),
    )?;

    let mut exp = CommandSpec::new("check.export_findings", "Export DFM findings");
    exp.description = "Export ticad's own DRC violations to a vendor-neutral JSON findings file.".into();
    exp.keywords = vec!["dfm".into(), "findings".into(), "export".into(), "drc".into(), "json".into()];
    exp.menu = Some("Tools/Export DFM Findings".into());
    exp.mcp_name = Some("check_export_findings".into());
    exp.example = Some("check.export_findings findings.json".into());
    exp.read_only = true;
    exp.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to write the JSON findings file."),
    ];
    r.register(
        exp,
        Box::new(|e, p| {
            let file = p.str("file").unwrap_or("").trim();
            if file.is_empty() {
                return reply(Err(EngineError("findings file path must not be empty".into())));
            }
            reply(e.export_findings(&PathBuf::from(file)))
        }),
    )?;

    Ok(())
}
