//! The project file commands `project.files` and `project.open_file` (REQ_UI_238, ARCH_UI_015).

use std::path::PathBuf;

use ticad_engine::{Engine, EngineError, Reply};
use ticad_project::{FileGroup, FileKind, Inventory, Project};

use super::board::open_board;
use crate::documents::DocumentsHandle;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::documents::OpenBoardEntry;

/// The open board, and the inventory of its project with the session's open and unsaved files
/// marked. Commands run on the engine's thread, so this reads the disk off the UI thread.
fn inventory(e: &Engine, docs: &DocumentsHandle) -> Result<(PathBuf, Inventory), EngineError> {
    let board = e.board_path().ok_or_else(|| EngineError("no board open with a file (use board_open)".into()))?;
    // A project file that does not parse is still listed.
    let project = Project::open_lenient(&board).map_err(|e| EngineError(e.to_string()))?;
    let mut inventory = project.inventory();
    let mut open: Vec<PathBuf> = docs.open_boards().into_iter().filter_map(|b: OpenBoardEntry| b.path).collect();
    open.push(board.clone());
    let unsaved = e.s().is_ok_and(|s| s.unsaved());
    inventory.mark(&open, if unsaved { std::slice::from_ref(&board) } else { &[] });
    Ok((board, inventory))
}

fn listing(inventory: &Inventory) -> String {
    let mut lines = Vec::new();
    for group in FileGroup::ALL {
        let mut entries = inventory.group(group).peekable();
        if entries.peek().is_none() {
            continue;
        }
        lines.push(format!("{}:", group.as_str()));
        for e in entries {
            let mut line = format!("  {}  {}", e.path, e.kind.as_str());
            if let Some(name) = &e.name {
                line.push_str(&format!("  {name}"));
            }
            for (set, flag) in [(e.open, "open"), (e.modified, "modified"), (e.missing, "missing")] {
                if set {
                    line.push_str(&format!("  [{flag}]"));
                }
            }
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// Register `project.files` and `project.open_file`.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    let docs = reg.documents();
    let net_colours = reg.net_colours();

    let mut s = CommandSpec::new("project.files", "List Project Files");
    s.description = "List the files of the open board's project, grouped as boards, rules, libraries, outputs and other files, with paths relative to the project folder.".into();
    s.keywords = ["project", "files", "list", "libraries", "outputs"].iter().map(|k| k.to_string()).collect();
    s.example = Some("project.files".into());
    s.mcp_name = Some("project_files".into());
    s.menu = Some("File/Project files".into());
    s.read_only = true;
    let docs_list = docs.clone();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, _| match inventory(e, &docs_list) {
            Ok((_, inventory)) => Reply::text(listing(&inventory)),
            Err(e) => Reply::error(e.0),
        }),
    )?;

    let mut s = CommandSpec::new("project.open_file", "Open Project File");
    s.description = "Open a board of the open board's project, named by its path as project.files lists it; other kinds of file are refused.".into();
    s.keywords = ["project", "open", "file", "board"].iter().map(|k| k.to_string()).collect();
    s.params = vec![ParamSpec::required("path", ParamType::Text).doc("Path relative to the project folder, from project.files.")];
    s.example = Some("project.open_file path=pic_programmer.kicad_pcb".into());
    s.mcp_name = Some("project_open_file".into());
    s.menu = Some("File/Open project file".into());
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let path = p.str("path").unwrap_or_default();
            let (board, inventory) = match inventory(e, &docs) {
                Ok(found) => found,
                Err(e) => return Reply::error(e.0),
            };
            match inventory.entries.iter().find(|f| f.path == path) {
                None => Reply::error(format!("project.open_file: the project has no file '{path}' (see project.files)")),
                Some(f) if f.kind != FileKind::Board => {
                    Reply::error(format!("project.open_file: '{path}' is a {}; only boards can be opened", f.kind.as_str()))
                }
                Some(_) => {
                    let file = board.parent().map_or_else(|| PathBuf::from(path), |d| d.join(path));
                    open_board(e, &docs, &net_colours, &file, path)
                }
            }
        }),
    )?;

    Ok(())
}
