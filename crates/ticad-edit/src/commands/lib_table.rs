//! Library table commands (T3.086, REQ_LIB_069, REQ_LIB_070): `lib.table_add`, `lib.table_edit`,
//! `lib.table_remove` and `lib.table_list`. They read and write KiCad's `fp-lib-table` files, the
//! project one beside the open board and the global one in the user's configuration directory.
//! They do not change the board, so they make no history entry.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::PathBuf;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_lib::{EntryEdit, LibTable, Resolver, TableEntry, TableError, TableScope};

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Library tables".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["library", "footprint", "fp-lib-table", "nickname"])
        .map(str::to_lowercase)
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub(super) fn scope_param() -> ParamSpec {
    ParamSpec::optional_keep("scope", ParamType::Text)
        .doc("The table: project (beside the open board; the default when a board is open) or global (the user's).")
        .choices(["project", "global"])
}

fn fields() -> Vec<ParamSpec> {
    vec![
        ParamSpec::optional_keep("format", ParamType::Text).doc("Library format (KiCad's type). Default KiCad, the .pretty directory."),
        ParamSpec::optional_keep("options", ParamType::Text).doc("Format-specific options text, kept as written."),
        ParamSpec::optional_keep("description", ParamType::Text).doc("Free-text description."),
        ParamSpec::optional_keep("enabled", ParamType::Bool).doc("False disables the entry: it is kept in the file but not resolved. Default true."),
        ParamSpec::optional_keep("visible", ParamType::Bool).doc("False hides the entry from library lists. Default true."),
        scope_param(),
    ]
}

fn fail(e: impl std::fmt::Display) -> Reply {
    Reply::error(e.to_string())
}

/// The scope a call names, and its table file.
pub(super) fn target(e: &Engine, p: &Params) -> Result<(TableScope, PathBuf), String> {
    let board = e.board_path();
    let scope = match p.str("scope").map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => TableScope::parse(s).ok_or_else(|| format!("unknown scope `{s}`: use project or global"))?,
        None if board.is_some() => TableScope::Project,
        None => TableScope::Global,
    };
    let file = scope.file(board.as_deref()).map_err(|e| e.to_string())?;
    Ok((scope, file))
}

fn text(p: &Params, name: &str) -> Option<String> {
    p.str(name).map(str::to_owned)
}

/// Read the table a call names, change it, and write it back.
fn change(e: &Engine, p: &Params, f: impl FnOnce(&mut LibTable) -> Result<String, TableError>) -> Reply {
    let (scope, file) = match target(e, p) {
        Ok(t) => t,
        Err(m) => return Reply::error(m),
    };
    let mut table = match LibTable::read(&file) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let done = match f(&mut table) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    match table.write(&file) {
        Ok(()) => Reply::text(format!("{done} in the {} library table {}", scope.as_str(), file.display())),
        Err(e) => fail(e),
    }
}

fn list(e: &Engine, p: &Params) -> Reply {
    let (resolver, problems) = Resolver::for_board(e.board_path().as_deref());
    let only = match p.str("scope").map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => match TableScope::parse(s) {
            Some(s) => Some(s),
            None => return Reply::error(format!("unknown scope `{s}`: use project or global")),
        },
        None => None,
    };
    let mut lines: Vec<String> = problems.iter().map(|p| format!("warning: {p}")).collect();
    for r in resolver.entries().iter().filter(|r| only.is_none_or(|s| s == r.scope)) {
        let en = &r.entry;
        let mut line = format!("{}\t{}\t{}\t{}", en.nickname, r.scope.as_str(), en.format, en.path);
        if !en.enabled {
            line.push_str("\tdisabled");
        }
        if !en.visible {
            line.push_str("\thidden");
        }
        match &r.location {
            Ok(dir) if dir.as_os_str() != en.path.as_str() => line.push_str(&format!("\t-> {}", dir.display())),
            Ok(_) => {}
            Err(err) => line.push_str(&format!("\t{err}")),
        }
        lines.push(line);
    }
    if lines.is_empty() {
        Reply::text("no library table entries")
    } else {
        Reply::text(lines.join("\n"))
    }
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut add_params = vec![
        ParamSpec::required("nickname", ParamType::Text).doc("The library's nickname: the part of `nickname:name` before the colon."),
        ParamSpec::required("path", ParamType::Text).doc("The library's path; `${VAR}` expands from the project, the user and the environment (`${KIPRJMOD}` is the project directory)."),
    ];
    add_params.extend(fields());
    reg.register(
        spec("lib.table_add", "Add Library Table Entry", "Add a footprint library to the project or global library table (fp-lib-table).", add_params, "lib.table_add Mine ${KIPRJMOD}/mine.pretty"),
        Box::new(|e: &mut Engine, p: &Params| {
            let mut entry = TableEntry::new(p.str("nickname").unwrap_or_default(), p.str("path").unwrap_or_default());
            if let Some(v) = text(p, "format") {
                entry.format = v;
            }
            entry.options = text(p, "options").unwrap_or_default();
            entry.description = text(p, "description").unwrap_or_default();
            entry.enabled = p.bool("enabled").unwrap_or(true);
            entry.visible = p.bool("visible").unwrap_or(true);
            let nick = entry.nickname.clone();
            change(e, p, move |t| t.add(entry).map(|()| format!("added library `{nick}`")))
        }),
    )?;

    let mut edit_params = vec![
        ParamSpec::required("nickname", ParamType::Text).doc("The entry to change."),
        ParamSpec::optional_keep("path", ParamType::Text).doc("The new path; `${VAR}` expands as for lib.table_add."),
    ];
    edit_params.extend(fields());
    reg.register(
        spec("lib.table_edit", "Edit Library Table Entry", "Change fields of a library table entry; fields not given keep their value.", edit_params, "lib.table_edit Mine enabled=false"),
        Box::new(|e: &mut Engine, p: &Params| {
            let nick = p.str("nickname").unwrap_or_default().to_owned();
            let edit = EntryEdit {
                path: text(p, "path"),
                format: text(p, "format"),
                options: text(p, "options"),
                description: text(p, "description"),
                enabled: p.bool("enabled"),
                visible: p.bool("visible"),
            };
            change(e, p, move |t| t.edit(&nick, &edit).map(|()| format!("changed library `{nick}`")))
        }),
    )?;

    reg.register(
        spec(
            "lib.table_remove",
            "Remove Library Table Entry",
            "Remove a library from the project or global library table, leaving its files in place.",
            vec![ParamSpec::required("nickname", ParamType::Text).doc("The entry to remove."), scope_param()],
            "lib.table_remove Mine",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            let nick = p.str("nickname").unwrap_or_default().to_owned();
            change(e, p, move |t| t.remove(&nick).map(|_| format!("removed library `{nick}`")))
        }),
    )?;

    let mut l = spec(
        "lib.table_list",
        "List Library Table Entries",
        "List the library table entries of the project and the global table, project entries first, with the directory each path expands to.",
        vec![scope_param()],
        "lib.table_list",
    );
    l.read_only = true;
    reg.register(l, Box::new(|e: &mut Engine, p: &Params| list(e, p)))?;
    Ok(())
}
