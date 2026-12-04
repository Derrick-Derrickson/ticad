//! File revert and local version history commands (`file.revert`, `file.history_list`,
//! `file.history_restore`) (REQ_UI_185, REQ_UI_186, ARCH_IO_006).

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};

use super::reply;

fn spec(id: &str, title: &str, description: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s
}

fn format_history_entries(entries: &[ticad_project::HistoryEntry]) -> String {
    if entries.is_empty() {
        return "no local history versions".into();
    }
    entries
        .iter()
        .map(|e| format!("{}  {}  {}  {}B", e.id, e.kind.as_str(), e.timestamp_ms, e.uncompressed_bytes))
        .collect::<Vec<_>>()
        .join("\n")
}

fn revert_cmd(e: &mut Engine, sel: &SelectionHandle) -> Result<String, EngineError> {
    let msg = e.revert_to_saved()?;
    if let Ok(b) = e.board() {
        sel.retain_board(b);
    }
    Ok(msg)
}

fn history_list_cmd(e: &Engine, limit: Option<i64>) -> Result<String, EngineError> {
    let limit = match limit {
        Some(n) if n > 0 => Some(n as usize),
        Some(0) | None => None,
        Some(_) => return Err(EngineError("file.history_list limit must be at least 0".into())),
    };
    let entries = e.history_list(limit)?;
    Ok(format_history_entries(&entries))
}

fn history_restore_cmd(e: &mut Engine, id: &str, sel: &SelectionHandle) -> Result<String, EngineError> {
    let msg = e.history_restore(id)?;
    if let Ok(b) = e.board() {
        sel.retain_board(b);
    }
    Ok(msg)
}

/// Register `file.revert`, `file.history_list`, and `file.history_restore`.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    let sel = reg.selection();

    let mut s = spec(
        "file.revert",
        "Revert to saved",
        "Discard unsaved changes and reload the last saved board file as one undoable step.",
    );
    s.keywords = ["revert", "reload", "discard", "saved", "file"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.example = Some("file.revert".into());
    s.mcp_name = Some("file_revert".into());
    s.menu = Some("File/Revert".into());
    let sel_revert = sel.clone();
    reg.register(s, Box::new(move |e: &mut Engine, _| reply(revert_cmd(e, &sel_revert))))?;

    let mut s = spec(
        "file.history_list",
        "List local history",
        "List timestamped local history versions saved for the open board, newest first.",
    );
    s.keywords = ["history", "version", "list", "backup", "file"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.params = vec![
        ParamSpec::optional("limit", ParamType::Int, Value::Int(0))
            .doc("Maximum number of entries to show (0 for all)."),
    ];
    s.example = Some("file.history_list".into());
    s.mcp_name = Some("file_history_list".into());
    s.menu = Some("File/Local history".into());
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, p| reply(history_list_cmd(e, p.int("limit")))))?;

    let mut s = spec(
        "file.history_restore",
        "Restore from history",
        "Replace the open board with a chosen version from local history as one undoable step.",
    );
    s.keywords = ["history", "restore", "version", "recover", "file"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    s.params = vec![
        ParamSpec::required("id", ParamType::Text)
            .doc("History version ID from file.history_list, or \"latest\"."),
    ];
    s.example = Some("file.history_restore id=latest".into());
    s.mcp_name = Some("file_history_restore".into());
    s.menu = Some("File/Restore from history".into());
    let sel_restore = sel;
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let id = p.str("id").unwrap_or_default();
            reply(history_restore_cmd(e, id, &sel_restore))
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::commands::registry;
    use std::path::{Path, PathBuf};
    use ticad_engine::command::Params;
    use ticad_engine::Engine;

    struct TmpDir(PathBuf);
    impl Drop for TmpDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn open_copy(tag: &str) -> (TmpDir, PathBuf, Engine) {
        let root = std::env::var_os("TICAD_CORPUS")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
        let dir = TmpDir(std::env::temp_dir().join(format!("ticad-edit-file-hist-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        let board = dir.0.join("pic_programmer.kicad_pcb");
        std::fs::copy(root.join("boards/pic_programmer/pic_programmer.kicad_pcb"), &board).unwrap();
        let mut engine = Engine::new();
        engine.open(&board).unwrap();
        (dir, board, engine)
    }

    #[test]
    fn revert_and_history_restore_preserve_surviving_selection_and_view() {
        let (_dir, _board, mut engine) = open_copy("sel_view");
        let reg = registry();

        // Save a baseline version.
        let r = reg.invoke(&mut engine, "board.save", Params::new());
        assert!(!r.is_error, "{}", r.text);

        // Record a custom view and a selection with one surviving UUID and one non-existent UUID.
        let mut view_before = reg.view().state();
        view_before.center = ticad_model::Point { x: 42_000_000, y: -17_000_000 };
        reg.view().set_state(view_before.clone());
        let u3_uuid = engine.board().unwrap().footprint("U3").unwrap().uuid.clone();
        reg.selection().replace([u3_uuid.clone(), "nonexistent-uuid-123".to_owned()]);

        // Make an unsaved edit and revert via registry.
        let r = reg.invoke(&mut engine, "place.move", Params::new().text("reference", "U3").text("x", "140").text("y", "60"));
        assert!(!r.is_error, "{}", r.text);

        let r = reg.invoke(&mut engine, "file.revert", Params::new());
        assert!(!r.is_error, "{}", r.text);
        assert_eq!(reg.selection().items(), vec![u3_uuid.clone()]);
        assert_eq!(reg.view().state().center, view_before.center);

        // List history and restore latest via registry.
        let list_r = reg.invoke(&mut engine, "file.history_list", Params::new());
        assert!(!list_r.is_error, "{}", list_r.text);
        assert!(list_r.text.contains("save"), "{}", list_r.text);

        reg.selection().replace([u3_uuid.clone(), "nonexistent-uuid-456".to_owned()]);
        let rest_r = reg.invoke(&mut engine, "file.history_restore", Params::new().text("id", "latest"));
        assert!(!rest_r.is_error, "{}", rest_r.text);
        assert_eq!(reg.selection().items(), vec![u3_uuid]);
        assert_eq!(reg.view().state().center, view_before.center);
    }
}
