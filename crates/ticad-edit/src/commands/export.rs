//! Board export commands: `export.altium` (T4.220, REQ_LIB_190, ARCH_IO_008), `export.pcad`
//! (T4.018, REQ_LIB_174), `export.dsn` (T4.017, REQ_RTE_151), `export.idf` (T4.025,
//! REQ_LIB_141, ARCH_MCAD_001), `export.ipc2581` (T4.037, REQ_OUT_034, REQ_OUT_035,
//! ARCH_OUT_004), `export.odb` (T4.038, REQ_OUT_033, ARCH_OUT_004) and `export.ipcd356` (T4.039,
//! REQ_OUT_039, ARCH_OUT_004).

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_engine::command::Params;
use ticad_engine::{Engine, EngineError};
use ticad_fab::framework::{Settings, Snapshot};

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

    let mut s = CommandSpec::new("export.ipc2581", "Export IPC-2581");
    s.description = "Export the open board as an IPC-2581 file, revision B or C.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "ipc2581", "ipc-2581", "xml", "fabrication", "assembly"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Destination path for the .xml file."),
        ParamSpec::optional_keep("revision", ParamType::Text).doc("C (the default) or B."),
        ParamSpec::optional_keep("units", ParamType::Text).doc("mm (the default), inch or micron."),
        ParamSpec::optional_keep("precision", ParamType::Int)
            .doc("Decimal places of lengths, 0 to 9; 6 by default."),
        ParamSpec::optional_keep("variant", ParamType::Text)
            .doc("Assembly variant; the active variant by default."),
    ];
    s.example = Some("export.ipc2581 board.xml revision=C units=mm precision=6".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p| reply(ipc2581(e, p))),
    )?;

    let mut s = CommandSpec::new("export.odb", "Export ODB++");
    s.description = "Export the open board as an ODB++ job: a directory, .tgz or .zip.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "odb", "odb++", "fabrication", "assembly"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text)
            .doc("Destination .tgz or .zip file, or the job directory."),
        ParamSpec::optional_keep("format", ParamType::Text)
            .doc("tgz, zip or dir; by default the file name decides."),
        ParamSpec::optional_keep("variant", ParamType::Text)
            .doc("Assembly variant; the active variant by default."),
    ];
    s.example = Some("export.odb board.tgz".into());

    reg.register(s, Box::new(|e: &mut Engine, p| reply(odb(e, p))))?;

    let mut s = CommandSpec::new("export.ipcd356", "Export IPC-D-356A");
    s.description = "Export the open board as an IPC-D-356A bare-board test netlist.".into();
    s.menu = Some("File/Export".into());
    s.keywords = ["export", "ipc-d-356", "d356", "test", "netlist", "bare-board"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.read_only = true;
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Destination path for the .d356 file."),
        ParamSpec::optional_keep("origin", ParamType::Text)
            .doc("aux (the default), absolute, drill or user."),
    ];
    s.example = Some("export.ipcd356 board.d356".into());

    reg.register(s, Box::new(|e: &mut Engine, p| reply(ipcd356(e, p))))?;

    Ok(())
}

fn ipc2581(e: &mut Engine, p: &Params) -> Result<String, EngineError> {
    let file = p.str("file").unwrap_or_default().trim();
    if file.is_empty() {
        return Err(EngineError("export file path must not be empty".into()));
    }
    let path = Path::new(file);
    let mut settings = Settings::new();
    for key in ["revision", "units", "variant"] {
        if let Some(v) = p.str(key).filter(|v| !v.is_empty()) {
            settings.set(key, toml::Value::String(v.into()));
        }
    }
    if let Some(v) = p.int("precision") {
        settings.set("precision", toml::Value::Integer(v));
    }
    let name = path.file_stem().map_or_else(|| "board".into(), |n| n.to_string_lossy().into_owned());
    let snapshot = Snapshot::new(e.snapshot()?.board.clone(), name);
    ticad_fab::ipc2581::export_file(&snapshot, &settings, path).map_err(EngineError)?;
    Ok(exported(e, path))
}

fn odb(e: &mut Engine, p: &Params) -> Result<String, EngineError> {
    let file = p.str("file").unwrap_or_default().trim();
    if file.is_empty() {
        return Err(EngineError("export file path must not be empty".into()));
    }
    let path = Path::new(file);
    let mut settings = Settings::new();
    for key in ["format", "variant"] {
        if let Some(v) = p.str(key).filter(|v| !v.is_empty()) {
            settings.set(key, toml::Value::String(v.into()));
        }
    }
    // The job is named after the file without its archive suffix.
    let mut name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    for suffix in [".tgz", ".tar.gz", ".zip"] {
        if name.to_ascii_lowercase().ends_with(suffix) {
            name.truncate(name.len() - suffix.len());
        }
    }
    let snapshot = Snapshot::new(e.snapshot()?.board.clone(), name);
    ticad_fab::odb::export_path(&snapshot, &settings, path).map_err(EngineError)?;
    Ok(exported(e, path))
}

fn ipcd356(e: &mut Engine, p: &Params) -> Result<String, EngineError> {
    let file = p.str("file").unwrap_or_default().trim();
    if file.is_empty() {
        return Err(EngineError("export file path must not be empty".into()));
    }
    let path = Path::new(file);
    let mut settings = Settings::new();
    if let Some(v) = p.str("origin").filter(|v| !v.is_empty()) {
        settings.set("origin", toml::Value::String(v.into()));
    }
    let name = path.file_stem().map_or_else(|| "board".into(), |n| n.to_string_lossy().into_owned());
    let snapshot = Snapshot::new(e.snapshot()?.board.clone(), name);
    ticad_fab::ipcd356::export_file(&snapshot, &settings, path).map_err(EngineError)?;
    // Zone fills are no part of this netlist, so there is no warning about old ones.
    Ok(format!("exported {}", path.display()))
}

/// Returns the reply of an export, with a warning about zone fills that are out of date.
fn exported(e: &mut Engine, path: &Path) -> String {
    let mut reply = format!("exported {}", path.display());
    // As for `fab.export`, unknown staleness gives no warning and does not stop the export.
    let stale = e.stale_zones().map_or(0, |zones| zones.len());
    if stale > 0 {
        reply.push_str(&format!(
            "\nwarning: {stale} zone fill(s) out of date; run zone.fill_stale and export again"
        ));
    }
    reply
}
