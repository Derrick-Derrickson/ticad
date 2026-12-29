//! Board export commands: `export.altium` (T4.220, REQ_LIB_190, ARCH_IO_008), `export.pcad`
//! (T4.018, REQ_LIB_174), `export.dsn` (T4.017, REQ_RTE_151) and `export.idf` (T4.025,
//! REQ_LIB_141, ARCH_MCAD_001).

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("export.altium", "Export Altium ASCII PcbDoc");
    s.description = "Export the open board as an Altium Designer ASCII PcbDoc file.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "altium", "pcbdoc", "ascii", "board"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text)
            .doc("Destination path for the Altium ASCII .PcbDoc file."),
    ];
    s.example = Some("export.altium board.PcbDoc".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.export_altium(Path::new(p.str("file").unwrap_or_default().trim())))
        }),
    )?;

    let mut s = CommandSpec::new("export.pcad", "Export P-CAD ASCII PCB");
    s.description = "Export the open board as a P-CAD ASCII PCB file.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "pcad", "p-cad", "accel", "ascii", "board"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text)
            .doc("Destination path for the P-CAD ASCII .pcb file."),
    ];
    s.example = Some("export.pcad board.pcb".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.export_pcad(Path::new(p.str("file").unwrap_or_default().trim())))
        }),
    )?;

    let mut s = CommandSpec::new("export.dsn", "Export SPECCTRA DSN");
    s.description = "Export the open board as a SPECCTRA DSN design for an external autorouter.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "specctra", "dsn", "autorouter", "freerouting"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Destination path for the .dsn file."),
    ];
    s.example = Some("export.dsn board.dsn".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            reply(e.export_dsn(Path::new(p.str("file").unwrap_or_default().trim())))
        }),
    )?;

    let mut s = CommandSpec::new("export.idf", "Export IDF 3.0");
    s.description = "Export the open board as IDF 3.0 board (.emn) and library (.emp) files.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "idf", "emn", "emp", "mcad", "mechanical"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text)
            .doc("Destination .emn path; the .emp is written beside it."),
        ParamSpec::optional_keep("units", ParamType::Text).doc("mm (the default) or thou."),
    ];
    s.example = Some("export.idf board.emn".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p| {
            let units = p.str("units").filter(|s| !s.is_empty()).unwrap_or("mm");
            reply(e.export_idf(Path::new(p.str("file").unwrap_or_default().trim()), units))
        }),
    )?;

    Ok(())
}
