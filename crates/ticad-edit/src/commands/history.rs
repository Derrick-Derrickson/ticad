//! The history family: undo, redo and named checkpoints, over the engine's own methods.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Handler, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;

use super::reply;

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

/// Register `edit.undo`, `edit.redo`, `checkpoint.save`, `checkpoint.restore`, `checkpoint.diff`.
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
                let mut s = spec("checkpoint.save", "Save checkpoint", "Save a named checkpoint of the board (cheap; use to try alternatives).", &["ck", "checkpoint"], "ck", "checkpoint", true);
                s.menu = Some("Edit/Checkpoint/Save".into());
                s.example = Some("ck before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.checkpoint(name(p)))),
        ),
        (
            {
                let mut s = spec("checkpoint.restore", "Restore checkpoint", "Restore a named checkpoint.", &["rs", "restore"], "rs", "restore", true);
                s.menu = Some("Edit/Checkpoint/Restore".into());
                s.example = Some("rs before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.restore(name(p)))),
        ),
        (
            {
                let mut s = spec("checkpoint.diff", "Diff against checkpoint", "Compare the current board against a checkpoint.", &["diff"], "diff", "diff", true);
                s.menu = Some("Edit/Checkpoint/Diff".into());
                s.example = Some("diff before_swap".into());
                s
            },
            Box::new(|e: &mut Engine, p| reply(e.diff(name(p)))),
        ),
    ];
    for (s, h) in items {
        r.register(s, h)?;
    }
    Ok(())
}
