//! Board export commands (T4.220, REQ_LIB_190, ARCH_IO_008): `export.altium`.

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

    Ok(())
}
