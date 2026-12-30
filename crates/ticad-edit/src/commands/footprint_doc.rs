//! `footprint.open` (T3.093, REQ_LIB_044, ARCH_LIB_002): open a library footprint as a document.
//! The document is `ticad_lib::FootprintDoc`, opened and saved by the engine like a board.

use super::board::open_board;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::PathBuf;
use ticad_engine::{Engine, Reply};
use ticad_lib::{LibId, Resolver};

/// The file of the footprint `id`, found through the library tables.
fn file_of(e: &Engine, id: &str) -> Result<PathBuf, String> {
    let (nickname, name) = LibId::split(id.trim());
    let usage = || format!("`{id}`: give the footprint as library:name");
    if nickname.is_empty() || name.is_empty() || name.contains(['/', '\\']) {
        return Err(usage());
    }
    let (resolver, problems) = Resolver::for_board(e.board_path().as_deref());
    let dir = resolver.library_dir(nickname).map_err(|m| {
        let mut m = m.to_string();
        for p in problems {
            m.push_str(&format!("; {p}"));
        }
        m
    })?;
    let file = dir.join(format!("{name}.{}", ticad_lib::fpdoc::FOOTPRINT_FILE_EXT));
    if file.is_file() { Ok(file) } else { Err(format!("`{nickname}` has no footprint `{name}`")) }
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let docs = reg.documents();
    let net_colours = reg.net_colours();
    let mut s = CommandSpec::new("footprint.open", "Open Footprint");
    s.description = "Open a library footprint as a footprint document, edited with the board editor's tools and saved back to its library with board.save; when a GUI is attached, the document tab opens on the next UI poll.".into();
    s.keywords = ["footprint", "open", "edit", "library", "editor"].map(str::to_owned).to_vec();
    s.params = vec![ParamSpec::required("footprint", ParamType::Text).doc("The footprint as library:name.")];
    s.menu = Some("File/Libraries".into());
    s.mcp_name = Some("footprint_open".into());
    s.example = Some("footprint.open footprint=Resistor_SMD:R_0603_1608Metric".into());
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| match file_of(e, p.str("footprint").unwrap_or_default()) {
            Ok(path) => {
                let shown = path.display().to_string();
                open_board(e, &docs, &net_colours, &path, &shown)
            }
            Err(m) => Reply::error(m),
        }),
    )
}
