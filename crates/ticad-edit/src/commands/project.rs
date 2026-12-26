//! Project data commands: `project.set_revision` and `project.add_revision_entry` (T4.006,
//! REQ_OUT_175). Each is one undoable commit; the project file is written when the board is saved.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, EngineError};
use ticad_model::reflect::Value as Reflect;
use ticad_model::{RevisionEntry, RevisionInfo};

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Setup/Design".into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

/// Apply `change` to the board's revision information as one commit, if it changes anything.
fn update(e: &mut Engine, change: impl FnOnce(&mut RevisionInfo)) -> Result<(), EngineError> {
    let old = &e.board()?.project_revision;
    let mut new = old.clone();
    change(&mut new);
    if new != *old {
        let value = Reflect::Str(new.to_json().to_string());
        e.apply(vec![Op::SetSetting { path: "project.revision".into(), value }])?;
    }
    Ok(())
}

fn word(p: &Params, name: &str) -> String {
    p.str(name).unwrap_or_default().trim().to_owned()
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "project.set_revision",
            "Set Project Revision",
            "Set the project revision identifier, shown by ${REVISION}; an empty value clears it.",
            vec![ParamSpec::required("revision", ParamType::Text).rest().doc("Revision identifier, free text (e.g. B2).")],
            "project.set_revision B2",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let revision = word(p, "revision");
            let message = if revision.is_empty() {
                "project revision cleared".to_owned()
            } else {
                format!("project revision is {revision}")
            };
            reply(update(e, |info| info.revision = revision).map(|()| message))
        }),
    )?;

    reg.register(
        spec(
            "project.add_revision_entry",
            "Add Revision History Entry",
            "Add an entry to the project revision history: revision, date, author and description.",
            vec![
                ParamSpec::required("revision", ParamType::Text).doc("Revision the entry describes (e.g. B2)."),
                ParamSpec::required("date", ParamType::Text).doc("Date of the revision, as it is to be shown (e.g. 2026-03-09)."),
                ParamSpec::required("author", ParamType::Text).doc("Who made the revision."),
                ParamSpec::optional("description", ParamType::Text, Value::Text(String::new())).rest().doc("What changed."),
            ],
            "project.add_revision_entry B2 2026-03-09 designer Moved the connector",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let entry = RevisionEntry {
                revision: word(p, "revision"),
                date: word(p, "date"),
                author: word(p, "author"),
                description: word(p, "description"),
            };
            if entry.revision.is_empty() {
                return reply(Err(EngineError("a revision history entry needs a revision".into())));
            }
            let message = format!("added revision history entry {}", entry.revision);
            reply(update(e, |info| info.history.push(entry)).map(|()| message))
        }),
    )?;

    Ok(())
}
