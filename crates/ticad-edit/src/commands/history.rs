//! The history family: undo, redo and named checkpoints, over the engine's own methods.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Handler, Registry};
use ticad_core::Session;
use ticad_engine::command::Params;
use ticad_engine::{Engine, EngineError, R};

use super::reply;

/// One entry of the history list: newest first in [`rows`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    pub id: u64,
    pub title: String,
    pub user: u32,
    /// False once undone (the entry is then only redoable).
    pub applied: bool,
}

/// The history list, newest first, the newest `limit` entries (all when None). Undone entries
/// come first; the current position is right below the last of them.
pub fn rows(s: &Session, limit: Option<usize>) -> Vec<HistoryRow> {
    let mut v: Vec<HistoryRow> = s.entries().into_iter().rev().map(|e| HistoryRow { id: e.id, title: e.title, user: e.user, applied: e.applied }).collect();
    if let Some(n) = limit {
        v.truncate(n);
    }
    v
}

/// The list as text: one line per shown entry, and a line marking the current position. `position`
/// is where the marker goes in the full newest-first list (before entry `position`); it is
/// printed only when that falls among the shown rows, or right below the last of them.
fn list_text(shown: &[HistoryRow], position: usize) -> String {
    if shown.is_empty() {
        return "history is empty".into();
    }
    let mut out = Vec::new();
    for (i, r) in shown.iter().enumerate() {
        if i == position {
            out.push("---- current position ----".to_string());
        }
        let state = if r.applied { "" } else { " (undone)" };
        out.push(format!("{:>6}  {}  (user {}){state}", r.id, r.title, r.user));
    }
    if position == shown.len() {
        out.push("---- current position ----".to_string());
    }
    out.join("\n")
}

fn list(e: &mut Engine, p: &Params) -> R<String> {
    let limit = match p.int("limit") {
        Some(n) if n >= 1 => Some(n as usize),
        Some(_) => return Err(EngineError("history.list limit must be at least 1".into())),
        None => None,
    };
    // The marker is located in the full list, before the limit cuts it.
    let all = rows(e.s()?, None);
    let position = all.iter().position(|r| r.applied).unwrap_or(all.len());
    let shown = &all[..limit.map_or(all.len(), |n| n.min(all.len()))];
    Ok(list_text(shown, position))
}

fn jump(e: &mut Engine, p: &Params) -> R<String> {
    let id = match p.int("entry") {
        Some(n) if n >= 0 => n as u64,
        _ => return Err(EngineError("history.jump needs an entry ID from history.list".into())),
    };
    if e.jump_to(id)? {
        Ok(format!("jumped to entry {id}"))
    } else {
        Err(EngineError(format!("no history entry {id}")))
    }
}

fn depth(e: &mut Engine, p: &Params) -> R<String> {
    match p.int("n") {
        None => Ok(match e.undo_depth {
            usize::MAX => "unlimited".into(),
            n => n.to_string(),
        }),
        Some(n) if n >= 1 => {
            // The value is kept on the engine so it survives opening another board; the open
            // board (if any) is trimmed now.
            e.undo_depth = n as usize;
            if let Some(s) = e.session.as_mut() {
                s.set_depth(n as usize);
            }
            Ok(format!("history depth {n}"))
        }
        Some(_) => Err(EngineError("history depth must be at least 1".into())),
    }
}

fn spec(id: &str, title: &str, description: &str, aliases: &[&str], tl: &str, mcp: &str, named: bool) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.aliases = aliases.iter().map(|a| a.to_string()).collect();
    s.tl_short = Some(tl.into());
    s.mcp_name = Some(mcp.into());
    s.keywords = vec!["history".into()];
    if named {
        s.params = vec![ParamSpec::required("name", ParamType::Text).doc("Checkpoint name, e.g. \"c0\".")];
    }
    s
}

fn name(p: &Params) -> &str {
    p.str("name").unwrap_or_default()
}

/// Register `edit.undo`, `edit.redo`, `checkpoint.save`, `checkpoint.restore`, `checkpoint.diff`,
/// `history.list`, `history.jump` and `history.depth`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut undo = spec("edit.undo", "Undo", "Undo the last edit.", &["undo"], "undo", "undo", false);
    undo.menu = Some("Edit/Undo".into());
    undo.example = Some("edit.undo".into());
    undo.bindings = vec!["Ctrl+Z".into()];
    let mut redo = spec("edit.redo", "Redo", "Redo the last undone edit.", &["redo"], "redo", "redo", false);
    redo.menu = Some("Edit/Redo".into());
    redo.example = Some("edit.redo".into());
    redo.bindings = vec!["Ctrl+Shift+Z".into()];
    let items: Vec<(CommandSpec, Handler)> = vec![
        (undo, Box::new(|e: &mut Engine, _| reply(e.undo()))),
        (redo, Box::new(|e: &mut Engine, _| reply(e.redo()))),
        (
            {
                let mut s = spec("checkpoint.save", "Save Checkpoint", "Save a named checkpoint of the board (cheap; use to try alternatives).", &["ck", "checkpoint"], "ck", "checkpoint", true);
                s.menu = Some("Edit/Checkpoint/Save".into());
                s.example = Some("ck before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.checkpoint(name(p)))),
        ),
        (
            {
                let mut s = spec("checkpoint.restore", "Restore Checkpoint", "Restore a named checkpoint.", &["rs", "restore"], "rs", "restore", true);
                s.menu = Some("Edit/Checkpoint/Restore".into());
                s.example = Some("rs before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.restore(name(p)))),
        ),
        (
            {
                let mut s = spec("checkpoint.diff", "Diff Against Checkpoint", "Compare the current board against a checkpoint, or against a board file when the name is a .kicad_pcb path.", &["diff"], "diff", "diff", true);
                s.menu = Some("Edit/Checkpoint/Diff".into());
                s.example = Some("diff before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.diff(name(p)))),
        ),
    ];
    let mut more: Vec<(CommandSpec, Handler)> = Vec::new();
    {
        let mut s = spec("history.list", "List History", "List the undo history, newest first, with each entry's ID, title and user and a line marking the current position, and only the newest `limit` entries when given (undone entries included).", &["hist", "history_list"], "hist", "history_list", false);
        s.menu = Some("Edit/History/List".into());
        s.example = Some("hist 10".into());
        s.params = vec![ParamSpec::optional_keep("limit", ParamType::Int)];
        more.push((s, Box::new(|e: &mut Engine, p| reply(list(e, p)))));
    }
    {
        let mut s = spec("history.jump", "Jump in History", "Move the board to the state after the history entry with this ID (as listed by history.list), undoing or redoing as needed without making a new entry.", &["hjump", "history_jump"], "hjump", "history_jump", false);
        s.menu = Some("Edit/History/Jump".into());
        s.example = Some("hjump 12".into());
        s.params = vec![ParamSpec::required("entry", ParamType::Int)];
        more.push((s, Box::new(|e: &mut Engine, p| reply(jump(e, p)))));
    }
    {
        let mut s = spec("history.depth", "Set Undo Depth", "Show, or set with `n`, the number of undo steps kept, dropping the oldest entries beyond it (a raised depth applies to new commits only).", &["hdepth", "history_depth"], "hdepth", "history_depth", false);
        s.menu = Some("Edit/History/Depth".into());
        s.example = Some("hdepth 50".into());
        s.params = vec![ParamSpec::optional_keep("n", ParamType::Int)];
        more.push((s, Box::new(|e: &mut Engine, p| reply(depth(e, p)))));
    }
    for (s, h) in items.into_iter().chain(more) {
        r.register(s, h)?;
    }
    Ok(())
}
