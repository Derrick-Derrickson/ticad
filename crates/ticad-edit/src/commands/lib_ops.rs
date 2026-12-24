//! Library and footprint editing commands (T3.089, REQ_LIB_077): `lib.create`, `lib.rename`,
//! `lib.copy`, `lib.move`, `lib.save_as`, `lib.delete` and the `lib.footprint_*` commands. The
//! file operations are `ticad_lib::ops`; here a library is named by its nickname in the library
//! tables, and the rows are kept in step with the directories. They do not change the board, so
//! they make no history entry.
//!
//! A command asks for confirmation only where its effect cannot be undone (UIG-004): deletes go
//! to the desktop trash, `permanent=true` removes for good, and `overwrite=true` replaces an
//! existing footprint.

use super::lib_table::{scope_param, target};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::ops::{self, Disposal};
use ticad_lib::{EntryEdit, LibId, LibTable, PrettyLibrary, Resolver, TableEntry, TableError};

type R<T> = Result<T, String>;

fn text_of(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn reply(r: R<String>) -> Reply {
    match r {
        Ok(t) => Reply::text(t),
        Err(m) => Reply::error(m),
    }
}

fn arg<'a>(p: &'a Params, name: &str) -> &'a str {
    p.str(name).unwrap_or_default().trim()
}

fn flag(p: &Params, name: &str) -> bool {
    p.bool(name).unwrap_or(false)
}

fn board_dir(e: &Engine) -> Option<PathBuf> {
    let board = e.board_path()?;
    Some(board.parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf))
}

/// A library of the tables: its row, the table that holds it and its directory.
struct Row {
    entry: TableEntry,
    file: PathBuf,
    dir: PathBuf,
}

fn row(e: &Engine, nickname: &str) -> R<(Resolver, Row)> {
    let board = e.board_path();
    let (resolver, problems) = Resolver::for_board(board.as_deref());
    let found = resolver.entry(nickname).map(|(scope, entry)| (scope, entry.clone()));
    let Some((scope, entry)) = found else {
        let mut m = format!("unknown library `{nickname}`: see lib.table_list");
        for p in problems {
            m.push_str(&format!("; {p}"));
        }
        return Err(m);
    };
    let dir = resolver.library_dir(nickname).map_err(text_of)?;
    let file = scope.file(board.as_deref()).map_err(text_of)?;
    Ok((resolver, Row { entry, file, dir }))
}

fn library(e: &Engine, nickname: &str) -> R<PrettyLibrary> {
    Ok(PrettyLibrary::open(row(e, nickname)?.1.dir))
}

/// The library directory a `path` argument names, and the path to write in its table row. A
/// relative path is relative to the board's directory.
fn destination(e: &Engine, resolver: &Resolver, text: &str) -> R<(PathBuf, String)> {
    let text = text.trim_end_matches(['/', '\\']);
    if text.is_empty() {
        return Err("give the library's directory".to_owned());
    }
    let mut dir = resolver.expand(text).map_err(text_of)?;
    let mut written = text.to_owned();
    if !dir.is_absolute() {
        let base = board_dir(e).ok_or_else(|| format!("`{text}` is relative and no board is open: give an absolute path"))?;
        dir = base.join(dir);
        written = format!("${{KIPRJMOD}}/{text}");
    }
    let dir = ops::library_path(&dir);
    if !written.ends_with(".pretty") {
        written.push_str(".pretty");
    }
    Ok((dir, written))
}

fn stem(dir: &Path) -> String {
    dir.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Change a table file and then the files it names. The table is written first, so that a table
/// that cannot be written leaves the files alone, and is restored when the files cannot be changed.
fn with_table<T>(file: &Path, edit: impl FnOnce(&mut LibTable) -> Result<(), TableError>, files: impl FnOnce() -> R<T>) -> R<T> {
    let original = LibTable::read(file).map_err(text_of)?;
    let existed = file.exists();
    let mut table = original.clone();
    edit(&mut table).map_err(text_of)?;
    table.write(file).map_err(text_of)?;
    files().inspect_err(|_| {
        // Best effort: the failure reported is that of the files.
        if existed {
            let _ = original.write(file);
        } else {
            let _ = std::fs::remove_file(file);
        }
    })
}

fn create(e: &Engine, p: &Params) -> R<String> {
    let (scope, file) = target(e, p)?;
    let (resolver, _) = Resolver::for_board(e.board_path().as_deref());
    let (dir, path) = destination(e, &resolver, arg(p, "path"))?;
    let nickname = p.str("nickname").map_or_else(|| stem(&dir), str::to_owned);
    let mut entry = TableEntry::new(nickname.clone(), path);
    entry.description = p.str("description").unwrap_or_default().to_owned();
    with_table(&file, |t| t.add(entry), || ops::create_library(&dir).map_err(text_of))?;
    Ok(format!("created library `{nickname}` at {} in the {} library table", dir.display(), scope.as_str()))
}

fn copy(e: &Engine, p: &Params) -> R<String> {
    let (resolver, source) = row(e, arg(p, "library"))?;
    let (scope, file) = target(e, p)?;
    let (dir, path) = destination(e, &resolver, arg(p, "path"))?;
    let nickname = p.str("nickname").map_or_else(|| stem(&dir), str::to_owned);
    let mut entry = TableEntry::new(nickname.clone(), path);
    entry.description = source.entry.description.clone();
    entry.options = source.entry.options.clone();
    with_table(&file, |t| t.add(entry), || ops::copy_library(&source.dir, &dir).map_err(text_of))?;
    Ok(format!("copied library `{}` to `{nickname}` at {} in the {} library table", source.entry.nickname, dir.display(), scope.as_str()))
}

/// Point the row of a library at a new directory.
fn repoint(row: &Row, path: String, files: impl FnOnce() -> R<PathBuf>) -> R<PathBuf> {
    let edit = EntryEdit { path: Some(path), ..EntryEdit::default() };
    with_table(&row.file, |t| t.edit(&row.entry.nickname, &edit), files)
}

fn save_as(e: &Engine, p: &Params) -> R<String> {
    let (resolver, source) = row(e, arg(p, "library"))?;
    let (dir, path) = destination(e, &resolver, arg(p, "path"))?;
    repoint(&source, path, || ops::copy_library(&source.dir, &dir).map_err(text_of))?;
    Ok(format!("saved library `{}` as {}; {} is left as it was", source.entry.nickname, dir.display(), source.dir.display()))
}

fn move_to(e: &Engine, p: &Params) -> R<String> {
    let (resolver, source) = row(e, arg(p, "library"))?;
    let (dir, path) = destination(e, &resolver, arg(p, "path"))?;
    repoint(&source, path, || ops::move_library(&source.dir, &dir).map_err(text_of))?;
    Ok(format!("moved library `{}` to {}", source.entry.nickname, dir.display()))
}

fn rename(e: &Engine, p: &Params) -> R<String> {
    let (resolver, source) = row(e, arg(p, "library"))?;
    let (old, new) = (source.entry.nickname.as_str(), arg(p, "name"));
    ops::check_name(new).map_err(text_of)?;
    if new != old && resolver.entry(new).is_some() {
        return Err(TableError::Duplicate(new.to_owned()).to_string());
    }
    let dir = ops::library_path(&source.dir.with_file_name(new));
    // The row keeps its way of writing the path (`${VAR}/...`) with the new directory name.
    let written = &source.entry.path;
    let old_name = source.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let path = match written.strip_suffix(&old_name) {
        Some(prefix) if !old_name.is_empty() => format!("{prefix}{new}.pretty"),
        _ => dir.display().to_string(),
    };
    let edit = EntryEdit { path: Some(path), ..EntryEdit::default() };
    with_table(
        &source.file,
        |t| t.rename(old, new).and_then(|()| t.edit(new, &edit)),
        // A nickname that differed from the directory's name may only need the row changed.
        || if dir == source.dir { Ok(()) } else { ops::rename_library(&source.dir, new).map(drop).map_err(text_of) },
    )?;
    Ok(format!("renamed library `{old}` to `{new}` at {}; footprints already on boards still name `{old}`", dir.display()))
}

fn dispose(p: &Params) -> Disposal<'static> {
    if flag(p, "permanent") { Disposal::Permanent } else { Disposal::desktop() }
}

/// A delete that failed to reach the trash says how to delete for good.
fn delete_error(p: &Params, e: ticad_lib::LibError) -> String {
    match e {
        ticad_lib::LibError::Io(_) if !flag(p, "permanent") => format!("{e}; pass permanent=true to delete for good"),
        e => e.to_string(),
    }
}

fn gone(p: &Params) -> &'static str {
    if flag(p, "permanent") { "deleted for good" } else { "moved to the trash" }
}

fn delete(e: &Engine, p: &Params) -> R<String> {
    let (_, source) = row(e, arg(p, "library"))?;
    let nickname = &source.entry.nickname;
    with_table(
        &source.file,
        |t| t.remove(nickname).map(drop),
        || ops::delete_library(&source.dir, dispose(p)).map_err(|e| delete_error(p, e)),
    )?;
    Ok(format!("library `{nickname}` removed from its table, {} {}", source.dir.display(), gone(p)))
}

/// A `library:name` argument.
fn footprint_id(text: &str) -> R<LibId> {
    match LibId::parse(text) {
        Ok(id) if !id.nickname.is_empty() => Ok(id),
        _ => Err(format!("give the footprint as library:name, not `{text}`")),
    }
}

/// The `footprint` argument with its library.
fn footprint(e: &Engine, p: &Params) -> R<(LibId, PrettyLibrary)> {
    let id = footprint_id(arg(p, "footprint"))?;
    let lib = library(e, &id.nickname)?;
    Ok((id, lib))
}

/// The `to` argument, `library` or `library:name`; the name stays `name` when it gives none.
fn to(e: &Engine, p: &Params, name: &str) -> R<(LibId, PrettyLibrary)> {
    let text = arg(p, "to");
    let id = if text.contains(':') { footprint_id(text)? } else { LibId::new(text, name) };
    let lib = library(e, &id.nickname)?;
    Ok((id, lib))
}

fn footprint_create(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    ops::create_footprint(&lib, &id.name).map_err(text_of)?;
    Ok(format!("created footprint {id}"))
}

fn footprint_rename(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    let name = arg(p, "name");
    ops::rename_footprint(&lib, &id.name, name).map_err(text_of)?;
    Ok(format!("renamed footprint {id} to {name}"))
}

fn footprint_save_as(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    let (new, into) = to(e, p, &id.name)?;
    ops::save_footprint_as(&lib, &id.name, &into, &new.name, flag(p, "overwrite")).map_err(text_of)?;
    Ok(format!("saved footprint {id} as {new}"))
}

fn footprint_move(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    let (new, into) = to(e, p, &id.name)?;
    ops::move_footprint(&lib, &id.name, &into, &new.name, flag(p, "overwrite")).map_err(text_of)?;
    Ok(format!("moved footprint {id} to {new}"))
}

fn footprint_delete(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    ops::delete_footprint(&lib, &id.name, dispose(p)).map_err(|e| delete_error(p, e))?;
    Ok(format!("footprint {id} {}", gone(p)))
}

fn footprint_copy(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    ops::copy_footprint(&lib, &id.name).map_err(text_of)
}

fn footprint_cut(e: &Engine, p: &Params) -> R<String> {
    let (id, lib) = footprint(e, p)?;
    ops::cut_footprint(&lib, &id.name, dispose(p)).map_err(|e| delete_error(p, e))
}

fn footprint_paste(e: &Engine, p: &Params) -> R<String> {
    let lib = library(e, arg(p, "library"))?;
    let name = p.str("name").map(str::trim).filter(|n| !n.is_empty());
    let names = ops::paste_footprints(&lib, arg(p, "text"), name, flag(p, "overwrite")).map_err(text_of)?;
    let ids: Vec<String> = names.iter().map(|n| LibId::new(arg(p, "library"), n).to_string()).collect();
    Ok(format!("pasted {}", ids.join(", ")))
}

struct Command {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    menu: &'static str,
    params: Vec<ParamSpec>,
    example: &'static str,
    run: fn(&Engine, &Params) -> R<String>,
}

fn library_param() -> ParamSpec {
    ParamSpec::required("library", ParamType::Text).doc("The library's nickname in the library tables (see lib.table_list).")
}

fn path_param() -> ParamSpec {
    ParamSpec::required("path", ParamType::Text)
        .doc("The library's directory: `.pretty` is added when missing, `${VAR}` expands as in a library table, and a relative path is relative to the board.")
}

fn nickname_param() -> ParamSpec {
    ParamSpec::optional_keep("nickname", ParamType::Text).doc("Nickname of the new library (default: the directory's name).")
}

fn footprint_param() -> ParamSpec {
    ParamSpec::required("footprint", ParamType::Text).doc("The footprint as library:name.")
}

fn to_param() -> ParamSpec {
    ParamSpec::required("to", ParamType::Text).doc("The destination: a library nickname (the footprint keeps its name) or library:name.")
}

fn overwrite_param() -> ParamSpec {
    ParamSpec::optional("overwrite", ParamType::Bool, Value::Bool(false)).doc("Replace an existing footprint of that name, which cannot be undone (default false).")
}

fn permanent_param() -> ParamSpec {
    ParamSpec::optional("permanent", ParamType::Bool, Value::Bool(false))
        .doc("Delete for good instead of moving to the desktop trash, which cannot be undone (default false).")
}

const LIBRARIES: &str = "File/Libraries";
const FOOTPRINTS: &str = "File/Library footprints";

fn commands() -> Vec<Command> {
    vec![
        Command {
            id: "lib.create",
            title: "New Footprint Library",
            description: "Create an empty footprint library and add it to the project or global library table.",
            menu: LIBRARIES,
            params: vec![path_param(), nickname_param(), ParamSpec::optional_keep("description", ParamType::Text).doc("Free-text description."), scope_param()],
            example: "lib.create ${KIPRJMOD}/Mine.pretty",
            run: create,
        },
        Command {
            id: "lib.rename",
            title: "Rename Library",
            description: "Rename a library: its directory and its nickname in the library table.",
            menu: LIBRARIES,
            params: vec![library_param(), ParamSpec::required("name", ParamType::Text).doc("The new name.")],
            example: "lib.rename Mine Ours",
            run: rename,
        },
        Command {
            id: "lib.copy",
            title: "Copy Library",
            description: "Copy a library to a new directory and add the copy to a library table under its own nickname.",
            menu: LIBRARIES,
            params: vec![library_param(), path_param(), nickname_param(), scope_param()],
            example: "lib.copy Mine ${KIPRJMOD}/backup.pretty",
            run: copy,
        },
        Command {
            id: "lib.move",
            title: "Move Library",
            description: "Move a library to a new directory and point its library table entry there.",
            menu: LIBRARIES,
            params: vec![library_param(), path_param()],
            example: "lib.move Mine ${KIPRJMOD}/parts/mine.pretty",
            run: move_to,
        },
        Command {
            id: "lib.save_as",
            title: "Save Library As",
            description: "Save a library, also a read-only one, as a new directory that its nickname then refers to, leaving the original as it was.",
            menu: LIBRARIES,
            params: vec![library_param(), path_param()],
            example: "lib.save_as Mine ${KIPRJMOD}/mine2.pretty",
            run: save_as,
        },
        Command {
            id: "lib.delete",
            title: "Delete Library",
            description: "Delete a library and its footprints to the desktop trash and remove its library table entry.",
            menu: LIBRARIES,
            params: vec![library_param(), permanent_param()],
            example: "lib.delete Mine",
            run: delete,
        },
        Command {
            id: "lib.footprint_create",
            title: "New Library Footprint",
            description: "Create an empty footprint in a library.",
            menu: FOOTPRINTS,
            params: vec![footprint_param()],
            example: "lib.footprint_create Mine:NewPart",
            run: footprint_create,
        },
        Command {
            id: "lib.footprint_rename",
            title: "Rename Library Footprint",
            description: "Rename a footprint within its library.",
            menu: FOOTPRINTS,
            params: vec![footprint_param(), ParamSpec::required("name", ParamType::Text).doc("The new name.")],
            example: "lib.footprint_rename Mine:NewPart OtherPart",
            run: footprint_rename,
        },
        Command {
            id: "lib.footprint_save_as",
            title: "Save Library Footprint As",
            description: "Copy a footprint to another library or under another name.",
            menu: FOOTPRINTS,
            params: vec![footprint_param(), to_param(), overwrite_param()],
            example: "lib.footprint_save_as Mine:NewPart Mine:PartCopy",
            run: footprint_save_as,
        },
        Command {
            id: "lib.footprint_move",
            title: "Move Library Footprint",
            description: "Move a footprint to another library.",
            menu: FOOTPRINTS,
            params: vec![footprint_param(), to_param(), overwrite_param()],
            example: "lib.footprint_move Mine:NewPart Other",
            run: footprint_move,
        },
        Command {
            id: "lib.footprint_delete",
            title: "Delete Library Footprint",
            description: "Delete a footprint from its library to the desktop trash.",
            menu: FOOTPRINTS,
            params: vec![footprint_param(), permanent_param()],
            example: "lib.footprint_delete Mine:NewPart",
            run: footprint_delete,
        },
        Command {
            id: "lib.footprint_copy",
            title: "Copy Library Footprint",
            description: "Return a library footprint as clipboard text, to paste into another library or onto a board.",
            menu: FOOTPRINTS,
            params: vec![footprint_param()],
            example: "lib.footprint_copy Mine:NewPart",
            run: footprint_copy,
        },
        Command {
            id: "lib.footprint_cut",
            title: "Cut Library Footprint",
            description: "Return a library footprint as clipboard text and delete it to the desktop trash.",
            menu: FOOTPRINTS,
            params: vec![footprint_param(), permanent_param()],
            example: "lib.footprint_cut Mine:NewPart",
            run: footprint_cut,
        },
        Command {
            id: "lib.footprint_paste",
            title: "Paste Library Footprint",
            description: "Paste the footprints of clipboard text into a library.",
            menu: FOOTPRINTS,
            params: vec![
                library_param(),
                ParamSpec::required("text", ParamType::Text).doc("Clipboard text: what lib.footprint_copy or lib.footprint_cut returned, or one footprint as KiCad copies it."),
                ParamSpec::optional_keep("name", ParamType::Text).doc("Another name for the one pasted footprint."),
                overwrite_param(),
            ],
            example: "lib.footprint_paste Mine \"(footprint Pasted (layer F.Cu))\"",
            run: footprint_paste,
        },
    ]
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    for c in commands() {
        let mut s = CommandSpec::new(c.id, c.title);
        s.description = c.description.into();
        s.menu = Some(c.menu.into());
        s.keywords = c.id.split(['.', '_']).chain(c.title.split_whitespace()).chain(["library", "footprint"]).map(str::to_lowercase).collect();
        s.params = c.params;
        s.example = Some(c.example.into());
        // Copying only reads the library.
        s.read_only = c.id == "lib.footprint_copy";
        let run = c.run;
        reg.register(s, Box::new(move |e: &mut Engine, p: &Params| reply(run(e, p))))?;
    }
    Ok(())
}
