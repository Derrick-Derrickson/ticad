//! Import commands: `import.board` (T4.016, REQ_LIB_170, ARCH_IO_003), `import.idf`
//! (T4.025, REQ_LIB_142, ARCH_MCAD_001) and `import.stack` (T4.070, REQ_LIB_177).

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_engine::command::Params;
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("import.board", "Import Board");
    s.description = "Import a foreign board file as a new board and return the translation report.".into();
    s.menu = Some("File/Import".into());
    s.keywords = ["import", "board", "translate", "foreign", "layer"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the foreign board file to import."),
        ParamSpec::optional_keep("format", ParamType::Text)
            .doc("Importer format ID; omit to auto-detect from file content."),
        ParamSpec::optional_keep("map", ParamType::Text)
            .doc("Comma-separated layer mapping overrides (FOREIGN=NATIVE, or FOREIGN=- to drop)."),
    ];
    s.example = Some("import.board board.tiny".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.import_board(
                Path::new(p.str("file").unwrap_or_default()),
                p.str("format").filter(|s| !s.is_empty()),
                p.str("map").filter(|s| !s.is_empty()),
            ))
        }),
    )?;

    let mut s = CommandSpec::new("import.idf", "Import IDF");
    s.description = "Update the board outline and component placements from an IDF 3.0 board file.".into();
    s.menu = Some("File/Import".into());
    s.keywords = ["import", "idf", "emn", "mcad", "mechanical", "outline", "placement"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.params = vec![ParamSpec::required("file", ParamType::Text).doc("Path to the IDF .emn file.")];
    s.example = Some("import.idf board.emn".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| reply(e.import_idf(Path::new(p.str("file").unwrap_or_default().trim())))),
    )?;

    let mut s = CommandSpec::new("import.stack", "Import Layer Stack");
    s.description = "Apply the layer stack of an IPC-2581 file to the open board in one commit and return the translation report.".into();
    s.menu = Some("Setup/Layer stack".into());
    s.keywords = ["import", "stack", "stackup", "ipc2581", "layer"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.params = vec![ParamSpec::required("file", ParamType::Text).doc("Path to the IPC-2581 file (revision B or C).")];
    s.example = Some("import.stack board.xml".into());
    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.import_stack(Path::new(p.str("file").unwrap_or_default())))
        }),
    )?;

    Ok(())
}
