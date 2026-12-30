//! Library and footprint editing commands (T3.089, REQ_LIB_077): `lib.create`, `lib.rename`,
//! `lib.copy`, `lib.move`, `lib.save_as`, `lib.delete` and the `lib.footprint_*` commands. The
//! file operations are `ticad_lib::ops`; here a library is named by its nickname in the library
//! tables, and the rows are kept in step with the directories. They do not change the board, so
//! they make no history entry.
//!
//! A command asks for confirmation only where its effect cannot be undone (UIG-004): deletes go
//! to the desktop trash, `permanent=true` removes for good, and `overwrite=true` replaces an
//! existing footprint.
//!
//! `lib.from_board` (T3.090, REQ_LIB_078) writes the board's footprints into a library; the export
//! is `ticad_lib::harvest`.
//!
//! `lib.import` (T3.158, REQ_LIB_084, REQ_LIB_085) imports another tool's footprint library into
//! a native one; the import is `ticad_interop::lib_migrate`.

use super::lib_table::{scope_param, target};
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use ticad_core::jobs::JobClass;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_interop::lib_migrate::{MigrateOptions, SourceFormat, migrate_with};
use ticad_lib::harvest::{self, ClashPolicy, HarvestReport};
use ticad_lib::ops::{self, Disposal};
use ticad_lib::{EntryEdit, LibId, LibTable, PrettyLibrary, Resolver, TableEntry, TableError, TableScope};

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
pub(super) fn to(e: &Engine, p: &Params, name: &str) -> R<(LibId, PrettyLibrary)> {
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

/// Whether a library argument is a directory rather than a nickname.
fn is_path(text: &str) -> bool {
    text.contains(['/', '\\']) || text.ends_with(".pretty") || text.starts_with("${")
}

/// The library `lib.from_board` writes into: the one a nickname names, or a directory, which is
/// created and added to the project library table when it is new.
fn export_target(e: &Engine, text: &str) -> R<PrettyLibrary> {
    if !is_path(text) {
        return library(e, text).map_err(|m| format!("{m}; or give a directory, such as ${{KIPRJMOD}}/parts.pretty, to make a new library"));
    }
    let board = e.board_path();
    let (resolver, _) = Resolver::for_board(board.as_deref());
    let (dir, path) = destination(e, &resolver, text)?;
    if !dir.is_dir() {
        let nickname = stem(&dir);
        let create = || ops::create_library(&dir).map_err(text_of);
        if resolver.entry(&nickname).is_none() {
            let file = TableScope::Project.file(board.as_deref()).map_err(text_of)?;
            with_table(&file, |t| t.add(TableEntry::new(nickname, path)), create)?;
        } else {
            create()?;
        }
    }
    Ok(PrettyLibrary::open(dir))
}

fn export_summary(dir: &Path, r: &HarvestReport) -> String {
    let mut out = format!("{} footprint(s) on the board are in {}", r.placed.len(), dir.display());
    let mut list = |what: &str, names: &[String]| {
        if !names.is_empty() {
            out.push_str(&format!("\n{what} {}: {}", names.len(), names.join(", ")));
        }
    };
    list("written", &r.written);
    list("already there", &r.unchanged);
    list("skipped (the library has another footprint of that name)", &r.skipped);
    for n in &r.renamed {
        out.push_str(&format!("\nrenamed: {} of {} is {}", n.references.join(", "), n.from, n.to));
    }
    for (reference, why) in &r.failed {
        out.push_str(&format!("\nnot exported: {reference}: {why}"));
    }
    out
}

fn from_board(e: &Engine, p: &Params, selection: &SelectionHandle) -> R<String> {
    let session = e.s().map_err(text_of)?;
    let only = match arg(p, "scope") {
        "" | "all" => None,
        "selection" => {
            let selected: BTreeSet<String> = selection.items().into_iter().collect();
            let chosen: BTreeSet<String> = session.board.footprints.iter().map(|f| f.uuid.clone()).filter(|u| selected.contains(u)).collect();
            if chosen.is_empty() {
                return Err("no footprint is selected; select footprints or use scope=all".to_owned());
            }
            Some(chosen)
        }
        other => return Err(format!("unknown scope `{other}`: use all or selection")),
    };
    if session.board.footprints.is_empty() {
        return Err("the board has no footprints".to_owned());
    }
    let clash = ClashPolicy::parse(arg(p, "clash")).ok_or("use clash=skip, overwrite or rename")?;
    let target = arg(p, "target");
    if target.is_empty() {
        return Err("give a library nickname or directory".to_owned());
    }
    let lib = export_target(e, target)?;
    let report = harvest::harvest(session, only.as_ref(), &lib, clash).map_err(text_of)?;
    let summary = export_summary(lib.dir(), &report);
    if report.placed.is_empty() && !report.failed.is_empty() { Err(summary) } else { Ok(summary) }
}

fn register_from_board(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("lib.from_board", "Export Footprints to Library");
    s.description = "Write each distinct footprint of the board, or of the selected footprints, into a new or existing library, leaving the board as it is.".into();
    s.menu = Some(LIBRARIES.into());
    s.keywords = ["lib", "library", "footprint", "export", "board", "make"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::required("target", ParamType::Text)
            .doc("A library's nickname (see lib.table_list), or a directory: a new one is created and added to the project library table."),
        ParamSpec::optional("scope", ParamType::Text, Value::Text("all".into())).doc("Which footprints (default all).").choices(["all", "selection"]),
        ParamSpec::optional("clash", ParamType::Text, Value::Text("rename".into()))
            .doc("When the library has another footprint of that name: skip it, overwrite it (which cannot be undone) or write under name_2 (default rename).")
            .choices(["skip", "overwrite", "rename"]),
    ];
    s.example = Some("lib.from_board ${KIPRJMOD}/FromBoard.pretty".into());
    let selection = reg.selection();
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| reply(from_board(e, p, &selection))))
}

/// Where `lib.import` writes and what the library tables need once it is written.
struct ImportTarget {
    dir: PathBuf,
    /// For a directory the library tables do not have, the project table row to add.
    add: Option<(PathBuf, TableEntry)>,
    /// What to tell the user when the directory gets no row because its nickname is taken.
    note: Option<String>,
}

/// The target of `lib.import`. Nothing is made here.
fn import_target(e: &Engine, text: &str) -> R<ImportTarget> {
    if !is_path(text) {
        let (_, found) = row(e, text).map_err(|m| format!("{m}; or give a directory, such as ${{KIPRJMOD}}/parts.pretty, to make a new library"))?;
        if !found.entry.format.eq_ignore_ascii_case("kicad") {
            return Err(format!("library `{text}` is not a native library: give one to import into"));
        }
        return Ok(ImportTarget { dir: found.dir, add: None, note: None });
    }
    let board = e.board_path();
    let (resolver, _) = Resolver::for_board(board.as_deref());
    let (dir, path) = destination(e, &resolver, text)?;
    let nickname = stem(&dir);
    if let Some((_, entry)) = resolver.entry(&nickname) {
        let real = |d: &Path| std::fs::canonicalize(d).unwrap_or_else(|_| d.to_path_buf());
        let same = resolver.expand(&entry.path).is_ok_and(|d| real(&ops::library_path(&d)) == real(&dir));
        let note = (!same).then(|| {
            format!("the nickname `{nickname}` already names another library ({}), so this directory has no table row: add it under another nickname with lib.table_add", entry.path)
        });
        return Ok(ImportTarget { dir, add: None, note });
    }
    // Without a board there is no project table; the library is still written.
    let add = TableScope::Project.file(board.as_deref()).ok().map(|file| (file, TableEntry::new(nickname, path)));
    Ok(ImportTarget { dir, add, note: None })
}

fn import(e: &Engine, p: &Params) -> R<String> {
    let (resolver, _) = Resolver::for_board(e.board_path().as_deref());
    let written = arg(p, "source");
    if written.is_empty() {
        return Err("give the library file to import".to_owned());
    }
    let mut source = resolver.expand(written).map_err(text_of)?;
    if let Some(base) = board_dir(e).filter(|_| source.is_relative()) {
        source = base.join(source);
    }
    let format = match arg(p, "format") {
        "" | "auto" => None,
        name => Some(SourceFormat::parse(name).ok_or_else(|| format!("unknown format `{name}`: use auto, {}", SourceFormat::NAMES.join(", ")))?),
    };
    let target = arg(p, "to");
    if target.is_empty() {
        return Err("give a library nickname or directory".to_owned());
    }
    let ImportTarget { dir, add, note } = import_target(e, target)?;
    let options = MigrateOptions { format, overwrite: flag(p, "overwrite") };
    let (from, into) = (source.clone(), dir.clone());
    let handle = e.jobs().spawn(JobClass::Background, "lib.import", move |ctx| migrate_with(&from, &into, &options, &ctx.tasks()).map_err(text_of));
    let Some(Ok(done)) = handle.recv() else { return Err("library import job did not finish".to_owned()) };
    let done = done?;
    if let Some((file, entry)) = add.filter(|_| !done.imported.is_empty()) {
        with_table(&file, |t| t.add(entry), || Ok(()))?;
    }
    let mut out = format!("imported {} footprint(s) from {} ({}) into {}", done.imported.len(), source.display(), done.format.as_str(), dir.display());
    if let Some(note) = note.filter(|_| !done.imported.is_empty()) {
        out.push_str(&format!("\nnote: {note}"));
    }
    if done.log.is_empty() {
        out.push_str(&format!("\nnothing was lost; the empty loss log is {}", done.log_file.display()));
    } else {
        out.push_str(&format!("\nloss log of {} item(s), also in {}:\n{}", done.log.len(), done.log_file.display(), done.log.to_text().trim_end()));
    }
    if done.imported.is_empty() { Err(out) } else { Ok(out) }
}

fn register_import(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("lib.import", "Import Footprint Library");
    s.description = "Import every footprint of another tool's library (Altium PcbLib or IntLib, Eagle lbr, PADS decals or Allegro ASCII export) into a native library, and write a log of what could not be carried over beside it.".into();
    s.menu = Some(LIBRARIES.into());
    s.keywords = ["lib", "library", "footprint", "import", "convert", "migrate", "altium", "eagle", "pads", "allegro"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::required("source", ParamType::Text).doc("The library file, or a directory of Allegro exports; `${VAR}` expands, and a relative path is relative to the board."),
        ParamSpec::required("to", ParamType::Text)
            .doc("A native library's nickname (see lib.table_list), or a directory: a new one is created and added to the project library table."),
        ParamSpec::optional("format", ParamType::Text, Value::Text("auto".into()))
            .doc("The source format (default: told from the file).")
            .choices(["auto"].into_iter().chain(SourceFormat::NAMES)),
        overwrite_param(),
    ];
    s.example = Some("lib.import vendor.lbr to=${KIPRJMOD}/Vendor.pretty".into());
    reg.register(s, Box::new(|e: &mut Engine, p: &Params| reply(import(e, p))))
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
    register_from_board(reg)?;
    register_import(reg)
}
