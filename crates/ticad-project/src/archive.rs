//! The project archive (T4.066, REQ_OUT_177, ARCH_IO_002, ARCH_OUT_009): a project folder, with
//! everything its boards use, in one zip file that opens on another machine.
//!
//! The archive holds the files that make up a design (boards, project and rule files, drawing
//! sheets, drawings, panels, jobs, review records, libraries with their tables, the project
//! padstacks and design blocks), chosen by kind, so that local preferences, credentials and
//! outputs are never taken. Plugins are code and are not taken; the report says so. The board of
//! a design block is resolved like the board it is placed on: what it uses is collected beside
//! the board that owns the block's library. Each footprint a board uses that is not in
//! a library inside the project is collected into `libraries/<nickname>.pretty` beside the board
//! and named in the board's `fp-lib-table`; a 3D model, drawing sheet or panel board from outside
//! the project is copied in, and the path to it rewritten. A library table row or `[paths]` value
//! that leads into the project by an absolute path or a variable is written below `${KIPRJMOD}`;
//! an absolute `[paths]` folder elsewhere is reported. The project itself is not changed.
//!
//! The same project gives the same bytes: entries are sorted, their timestamp is fixed and no
//! path of this machine is added. Unpacking refuses a whole archive that has an entry leaving the
//! target directory, and never replaces a file that differs.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde_json::Value as Json;
use ticad_sexpr::{FormatMode, Sexpr, to_kicad_string};

use crate::inventory::ignored;
use crate::job::{JOB_EXT, Job};
use crate::job_template::{absolute_in, path_from};
use crate::pathvars::{PathVars, read_user_vars, vars_from_table};
use crate::project::write_atomic_bytes;

/// The archive's own entry, which says that it is one and which board to open.
const MANIFEST: &str = "ticad-archive.toml";
const VERSION: i64 = 1;
/// How many folder levels below the project folder are archived.
const MAX_DEPTH: usize = 8;
const MAX_ENTRY_BYTES: u64 = 1 << 30;
const MAX_TOTAL_BYTES: u64 = 3 << 30;
/// 1980-01-01, the first date a zip file can hold.
const ZIP_DATE: u16 = 0x21;
/// The notes a report shows.
const SHOWN_NOTES: usize = 40;
const TABLE: &str = "fp-lib-table";
const SYM_TABLE: &str = "sym-lib-table";
/// The project settings file.
const CONFIG: &str = "ticad.toml";
const PROJECT_DIR: &str = "${KIPRJMOD}";
// The names ticad-lib, which depends on this crate, gives a project's design block libraries
// (`blocks`) and its padstack library (`padstack_lib`).
const BLOCK_LIB_TABLE: &str = "design-block-lib-table";
const BLOCK_EXT: &str = "kicad_block";
const PADSTACK_DIR: &str = "padstacks";
const PADSTACK_EXT: &str = "tpadstack";
/// The folder beside a board that holds its script plugins.
const PLUGINS: &str = "plugins";

#[derive(Debug)]
pub enum ArchiveError {
    Io(PathBuf, std::io::Error),
    Bad(String),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ArchiveError::Bad(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for ArchiveError {}

fn bad(message: impl Into<String>) -> ArchiveError {
    ArchiveError::Bad(message.into())
}

fn io(path: &Path) -> impl Fn(std::io::Error) -> ArchiveError {
    |e| ArchiveError::Io(path.to_owned(), e)
}

/// Where this machine keeps what a board names. `board` is the board file the name is on.
pub trait ArchiveLibraries {
    /// The directory of the footprint library `nickname`.
    fn library_dir(&self, board: &Path, nickname: &str) -> Option<PathBuf>;
    /// The library file of the footprint `lib_id`.
    fn footprint(&self, board: &Path, lib_id: &str) -> Option<PathBuf>;
    /// Library files made from the board's own copies of the footprints `lib_ids`, which share a
    /// nickname: `(lib_id, text)` for each that could be made.
    fn board_copies(&self, board: &Path, lib_ids: &[String]) -> Result<Vec<(String, String)>, String>;
    /// The file a model reference of the footprint `lib_id` names.
    fn model(&self, board: &Path, lib_id: &str, path: &str) -> Result<PathBuf, String>;
}

/// What an archive holds. Its text is the reply to the user.
#[derive(Clone, Debug)]
pub struct ArchiveReport {
    pub path: PathBuf,
    pub files: usize,
    pub boards: usize,
    pub footprints: usize,
    pub models: usize,
    /// What could not be found or had to be taken from elsewhere.
    pub notes: Vec<String>,
}

impl std::fmt::Display for ArchiveReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "archived {} files to {} (boards: {}, footprints: {}, 3D models: {})",
            self.files,
            self.path.display(),
            self.boards,
            self.footprints,
            self.models
        )?;
        for note in self.notes.iter().take(SHOWN_NOTES) {
            write!(f, "\n{note}")?;
        }
        if self.notes.len() > SHOWN_NOTES {
            write!(f, "\nand {} more notes", self.notes.len() - SHOWN_NOTES)?;
        }
        Ok(())
    }
}

/// An unpacked archive.
#[derive(Clone, Debug)]
pub struct Unarchived {
    /// The board that was open when the archive was made, in the target directory.
    pub board: PathBuf,
    pub files: usize,
}

/// `template` with each `${NAME}` replaced by what `value` gives for it, made usable in a file
/// name.
pub fn archive_file_name(template: &str, value: &dyn Fn(&str) -> Option<String>) -> Result<String, ArchiveError> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').ok_or_else(|| bad(format!("`{template}`: `${{` without `}}`")))?;
        let name = &rest[i + 2..i + end];
        let found = value(name)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| bad(format!("`{template}`: ${{{name}}} has no value; set it (project.set_revision) or take it out of the name")))?;
        out.extend(found.trim().chars().map(|c| if unsafe_char(c) { '_' } else { c }));
        rest = &rest[i + end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn unsafe_char(c: char) -> bool {
    c.is_control() || "/\\:*?\"<>|".contains(c)
}

/// Whether `name` is one path component that every system takes.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.trim() == name && !name.chars().any(unsafe_char)
}

/// `name` as such a component.
fn made_plain(name: &str) -> String {
    let mut out: String = name.trim().chars().map(|c| if unsafe_char(c) { '_' } else { c }).collect();
    if out.is_empty() || out.starts_with('.') {
        out.insert(0, '_');
    }
    out
}

/// Whether an entry of this name stays inside the directory it is unpacked into and is not
/// hidden there.
fn safe_entry(name: &str) -> bool {
    !name.chars().any(|c| c.is_control() || c == '\\' || c == ':') && name.split('/').all(|c| !c.is_empty() && !c.starts_with('.'))
}

/// The archive path `name` below the archive folder `dir` ("" is the top).
fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else if name.is_empty() {
        dir.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The archive path `to` as seen from the archive folder `from`.
fn relative(from: &str, to: &str) -> String {
    let parts = |s: &'_ str| s.split('/').filter(|c| !c.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (from, to) = (parts(from), parts(to));
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = vec!["..".to_owned(); from.len() - common];
    out.extend_from_slice(&to[common..]);
    out.join("/")
}

/// The path that names the archive path `to` in a design file of the folder `from`.
fn project_path(from: &str, to: &str) -> String {
    let rel = relative(from, to);
    if rel.is_empty() { PROJECT_DIR.to_owned() } else { format!("{PROJECT_DIR}/{rel}") }
}

/// Whether a written path means the same on every machine: relative, or below `${KIPRJMOD}`.
fn portable(written: &str) -> bool {
    written.starts_with(PROJECT_DIR) || !(written.contains("${") || written.contains("$(") || Path::new(written).is_absolute())
}

/// Whether the walk takes the file at `rel`. Everything else, such as local preferences
/// (`.kicad_prl`), keys, notes and outputs, is left out.
fn design_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let folder = parent(rel).rsplit('/').next().unwrap_or_default();
    if matches!(name, CONFIG | TABLE | SYM_TABLE | BLOCK_LIB_TABLE) || [".ticad.net", ".ticad.eco.log", ".ticad.matches"].iter().any(|s| name.ends_with(s)) {
        return true;
    }
    let Some((stem, ext)) = name.rsplit_once('.') else { return false };
    match ext {
        "kicad_pcb" | "kicad_pro" | "kicad_dru" | "kicad_sch" | "kicad_sym" | "kicad_wks" | "kicad_mod" | "kicad_jobset" | "ticad_dwg"
        | "ticad_panel" => true,
        "toml" => folder == crate::review_file::REVIEW_DIR,
        PADSTACK_EXT => folder == PADSTACK_DIR,
        // A design block's description, `<name>.kicad_block/<name>.json`.
        "json" => folder.rsplit_once('.') == Some((stem, BLOCK_EXT)),
        e => e == JOB_EXT,
    }
}

/// Whether the archive path `rel` is a file of a design block's folder.
fn in_block(rel: &str) -> bool {
    parent(rel).rsplit_once('.').is_some_and(|(_, ext)| ext == BLOCK_EXT)
}

/// A board of the archive whose footprints and models are collected.
struct BoardFile {
    /// Its archive path.
    rel: String,
    /// The board file on this machine.
    file: PathBuf,
    /// The board whose library tables and path variables resolve what it names: itself, except
    /// for a design block's board, which is resolved by the board it is placed on.
    context: PathBuf,
}

/// A footprint to collect, as the first board that uses it names it.
struct Wanted {
    file: PathBuf,
    context: PathBuf,
    lib_id: String,
}

struct Builder<'a> {
    /// The project folder, canonical.
    root: PathBuf,
    libs: &'a dyn ArchiveLibraries,
    entries: BTreeMap<String, Vec<u8>>,
    /// The folder of this machine that each archive folder with a board in it stands for.
    sources: BTreeMap<String, PathBuf>,
    /// `[paths]` of this machine's user configuration.
    user: BTreeMap<String, String>,
    footprints: BTreeSet<String>,
    models: BTreeSet<String>,
    notes: BTreeSet<String>,
}

impl Builder<'_> {
    fn walk(&mut self, dir: &Path, rel: &str, depth: usize) -> Result<(), ArchiveError> {
        for entry in std::fs::read_dir(dir).map_err(io(dir))? {
            let entry = entry.map_err(io(dir))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if ignored(&name) {
                continue;
            }
            let (path, child) = (entry.path(), join(rel, &name));
            if path.is_dir() {
                // Links to folders are not followed; `outputs` holds what the jobs wrote.
                if depth < MAX_DEPTH && name != "outputs" && entry.file_type().is_ok_and(|t| !t.is_symlink()) {
                    self.walk(&path, &child, depth + 1)?;
                }
            } else if design_file(&child) && path.is_file() {
                if safe_entry(&child) {
                    self.entries.insert(child, std::fs::read(&path).map_err(io(&path))?);
                } else {
                    self.notes.insert(format!("{child} is left out: other systems cannot hold its name"));
                }
            }
        }
        Ok(())
    }

    /// The archive path of `file`, if it is in the project folder.
    fn inside(&self, file: &Path) -> Option<String> {
        let real = std::fs::canonicalize(file).ok()?;
        let parts: Vec<String> = real.strip_prefix(&self.root).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        let rel = parts.join("/");
        (rel.is_empty() || safe_entry(&rel)).then_some(rel)
    }

    /// Take the project file `file` as the entry `rel`, if the walk has not.
    fn include(&mut self, rel: &str, file: &Path) -> Result<(), ArchiveError> {
        if !self.entries.contains_key(rel) {
            let bytes = std::fs::read(file).map_err(io(file))?;
            self.entries.insert(rel.to_owned(), bytes);
        }
        Ok(())
    }

    /// Store `bytes` as `folder/name`, or under a numbered name if another file has that one.
    fn place(&mut self, folder: &str, name: &str, bytes: Vec<u8>) -> String {
        let name = made_plain(name);
        let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
        let mut rel = join(folder, &name);
        let mut n = 1;
        // Names that differ only in case are one file on some systems.
        while let Some((held, data)) = self.entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(&rel)) {
            if *data == bytes {
                return held.clone();
            }
            n += 1;
            rel = join(folder, &format!("{stem}-{n}{ext}"));
        }
        self.entries.insert(rel.clone(), bytes);
        rel
    }

    /// The new path of a model reference of a board of the archive folder `dir`, or `None` to
    /// keep it as written. The model's file is taken into the archive.
    fn model(&mut self, dir: &str, board: &Path, lib_id: &str, written: &str) -> Result<Option<String>, ArchiveError> {
        if written.is_empty() || written.starts_with("kicad-embed://") {
            return Ok(None);
        }
        let Ok(file) = self.libs.model(board, lib_id, written) else {
            self.notes.insert(format!("3D model `{written}` of {lib_id} is not found, so it is not in the archive"));
            return Ok(None);
        };
        if let Some(rel) = self.inside(&file) {
            self.include(&rel, &file)?;
            self.models.insert(rel.clone());
            // A relative path may have been found beside the library, not the board.
            let beside_board = written.starts_with(PROJECT_DIR)
                || board.parent().is_some_and(|d| std::fs::canonicalize(d.join(written)).ok() == std::fs::canonicalize(&file).ok());
            return Ok((!(portable(written) && beside_board)).then(|| project_path(dir, &rel)));
        }
        let bytes = std::fs::read(&file).map_err(io(&file))?;
        let shapes = file.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).filter(|n| n.ends_with(".3dshapes"));
        let folder = join(&join(dir, "models"), &shapes.map(|n| made_plain(&n)).unwrap_or_default());
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let rel = self.place(&folder, &name, bytes);
        self.models.insert(rel.clone());
        Ok(Some(project_path(dir, &rel)))
    }

    /// Rewrite the model paths of one footprint node; whether any changed.
    fn footprint_models(&mut self, node: &mut Sexpr, dir: &str, board: &Path, lib_id: &str) -> Result<bool, ArchiveError> {
        let mut changed = false;
        let Some(children) = node.as_list_mut() else { return Ok(false) };
        for model in children.iter_mut().filter(|c| c.is("model")) {
            let Some(written) = model.arg(0).and_then(Sexpr::as_str).map(str::to_owned) else { continue };
            if let Some(new) = self.model(dir, board, lib_id, &written)?
                && let Some(parts) = model.as_list_mut()
            {
                parts[1] = Sexpr::Str(new);
                changed = true;
            }
        }
        Ok(changed)
    }

    fn tree(&mut self, rel: &str) -> Option<Sexpr> {
        let parsed = std::str::from_utf8(self.entries.get(rel)?).ok().and_then(|t| ticad_sexpr::parse(t).ok());
        if parsed.is_none() {
            self.notes.insert(format!("{rel} cannot be read, so what it names is not collected"));
        }
        parsed
    }

    /// Collect what `boards` use into the archive folder `dir`.
    fn boards(&mut self, dir: &str, boards: &[BoardFile]) -> Result<(), ArchiveError> {
        // Nickname, then footprint name, to the first board that uses it.
        let mut wanted: BTreeMap<String, BTreeMap<String, Wanted>> = BTreeMap::new();
        for BoardFile { rel, file, context } in boards {
            let Some(mut tree) = self.tree(rel) else { continue };
            let mut changed = false;
            for node in tree.as_list_mut().into_iter().flatten().filter(|c| c.is("footprint") || c.is("module")) {
                let lib_id = node.arg(0).and_then(Sexpr::as_str).unwrap_or_default().to_owned();
                changed |= self.footprint_models(node, dir, context, &lib_id)?;
                let (nickname, name) = lib_id.split_once(':').unwrap_or(("", &lib_id));
                if plain_name(name) && (nickname.is_empty() || plain_name(nickname)) {
                    let first = || Wanted { file: file.clone(), context: context.clone(), lib_id: lib_id.clone() };
                    wanted.entry(nickname.to_owned()).or_default().entry(name.to_owned()).or_insert_with(first);
                } else if !lib_id.is_empty() {
                    self.notes.insert(format!("footprint `{lib_id}` cannot be a library file, so only the board holds it"));
                }
            }
            if changed {
                self.entries.insert(rel.clone(), to_kicad_string(&tree, FormatMode::Normal).into_bytes());
            }
        }
        let mut targets = BTreeMap::new();
        for (nickname, names) in &wanted {
            let target = self.library(dir, nickname, names)?;
            if !nickname.is_empty() {
                targets.insert(nickname.clone(), target);
            }
        }
        self.table(dir, &targets)
    }

    /// Put the footprints `names` of one nickname into a library inside the archive; its folder.
    fn library(&mut self, dir: &str, nickname: &str, names: &BTreeMap<String, Wanted>) -> Result<String, ArchiveError> {
        let found: BTreeMap<&str, PathBuf> = names
            .iter()
            .filter_map(|(name, w)| Some((name.as_str(), self.libs.footprint(&w.context, &w.lib_id).filter(|f| f.is_file())?)))
            .collect();
        // A library inside the project that holds every footprint found stays where it is.
        let held: BTreeSet<Option<String>> = found.values().map(|f| f.parent().and_then(|d| self.inside(d))).collect();
        let own = |rel: &String| rel.ends_with(".pretty");
        let kept = match held.len() {
            0 => names.values().next().and_then(|w| self.libs.library_dir(&w.context, nickname)).and_then(|d| self.inside(&d)).filter(own),
            1 => held.into_iter().next().flatten().filter(own),
            _ => None,
        };
        let target = match kept {
            _ if nickname.is_empty() => dir.to_owned(),
            Some(rel) => rel,
            None => {
                let libraries = join(dir, "libraries");
                let taken = |rel: &str| {
                    let prefix = format!("{}/", rel.to_lowercase());
                    self.entries.keys().any(|k| k.to_lowercase().starts_with(&prefix))
                };
                let mut rel = join(&libraries, &format!("{nickname}.pretty"));
                let mut n = 1;
                while taken(&rel) {
                    n += 1;
                    rel = join(&libraries, &format!("{nickname}-{n}.pretty"));
                }
                rel
            }
        };

        // Those in no library, made from the boards that use them.
        let mut missing: BTreeMap<&Path, Vec<String>> = BTreeMap::new();
        for (name, w) in names {
            if !found.contains_key(name.as_str()) {
                missing.entry(&w.file).or_default().push(w.lib_id.clone());
            }
        }
        let mut made: BTreeMap<String, String> = BTreeMap::new();
        for (board, lib_ids) in missing {
            match self.libs.board_copies(board, &lib_ids) {
                Ok(texts) => made.extend(texts),
                Err(why) => {
                    self.notes.insert(format!("library `{nickname}`: footprints could not be taken from the board: {why}"));
                }
            }
        }

        for (name, Wanted { context, lib_id, .. }) in names {
            let file = found.get(name.as_str());
            // Without a nickname, a footprint of the project is found where it is.
            let rel = match file.and_then(|f| self.inside(f)).filter(|_| nickname.is_empty()) {
                Some(rel) => rel,
                None => join(&target, &format!("{name}.kicad_mod")),
            };
            // A project library that boards of another folder share is done already.
            if self.footprints.contains(&rel) {
                continue;
            }
            let bytes = match (self.entries.get(&rel), file) {
                (Some(held), _) => held.clone(),
                (None, Some(f)) => std::fs::read(f).map_err(io(f))?,
                (None, None) => {
                    let Some(text) = made.get(lib_id) else {
                        self.notes.insert(format!("footprint {lib_id} is in no library and only the board holds it"));
                        continue;
                    };
                    self.notes.insert(format!("footprint {lib_id} is in no library on this machine; it is taken from the board"));
                    text.clone().into_bytes()
                }
            };
            self.entries.insert(rel.clone(), bytes);
            self.footprints.insert(rel.clone());
            if let Some(mut tree) = self.tree(&rel)
                && self.footprint_models(&mut tree, dir, context, lib_id)?
            {
                self.entries.insert(rel, to_kicad_string(&tree, FormatMode::Normal).into_bytes());
            }
        }
        Ok(target)
    }

    /// Make the footprint library table of the folder `dir` name the libraries in `targets`.
    fn table(&mut self, dir: &str, targets: &BTreeMap<String, String>) -> Result<(), ArchiveError> {
        let rel = join(dir, TABLE);
        let mut tree = match self.entries.get(&rel) {
            Some(_) => match self.tree(&rel) {
                Some(t) => t,
                None => return Ok(()),
            },
            None if targets.is_empty() => return Ok(()),
            None => Sexpr::list(vec![Sexpr::atom("fp_lib_table"), pair("version", Sexpr::atom("7"))]),
        };
        let Some(rows) = tree.as_list_mut() else { return Ok(()) };
        let mut changed = false;
        let mut named = BTreeSet::new();
        for row in rows.iter_mut().filter(|c| c.is("lib")) {
            let nickname = row.child_str("name").unwrap_or_default().to_owned();
            let uri = row.child_str("uri").unwrap_or_default().to_owned();
            let Some(target) = targets.get(&nickname) else { continue };
            let written = [project_path(dir, target), relative(dir, target)].contains(&uri);
            let usable = row.child_str("type").is_none_or(|t| t.eq_ignore_ascii_case("KiCad")) && row.child("disabled").is_none();
            if !(written && usable) {
                set(row, "type", "KiCad");
                set(row, "uri", &project_path(dir, target));
                if let Some(parts) = row.as_list_mut() {
                    parts.retain(|p| !p.is("disabled"));
                }
                changed = true;
            }
            named.insert(nickname);
        }
        for (nickname, target) in targets.iter().filter(|(n, _)| !named.contains(*n)) {
            let fields = [("name", nickname.as_str()), ("type", "KiCad"), ("uri", &project_path(dir, target)), ("options", ""), ("descr", "")];
            let mut row = vec![Sexpr::atom("lib")];
            row.extend(fields.iter().map(|(k, v)| pair(k, Sexpr::string(*v))));
            rows.push(Sexpr::list(row));
            changed = true;
        }
        if changed {
            self.entries.insert(rel, to_kicad_string(&tree, FormatMode::LibraryTable).into_bytes());
        }
        Ok(())
    }

    /// The folder of this machine that the archive folder `dir` stands for.
    fn source_of(&self, dir: &str) -> PathBuf {
        self.sources.get(dir).cloned().unwrap_or_else(|| self.root.join(dir))
    }

    /// The folder of this machine that the archive folder `dir` stands for, and its path
    /// variables.
    fn path_vars(&self, dir: &str) -> (PathBuf, PathVars) {
        let source = self.source_of(dir);
        let config = std::fs::read_to_string(source.join(CONFIG)).ok().and_then(|t| t.parse::<toml::Table>().ok());
        let vars = PathVars::new(&source, config.map(|t| vars_from_table(&t)).unwrap_or_default(), self.user.clone());
        (source, vars)
    }

    /// The archive path of the file or folder of the project that `written`, a path of the archive
    /// folder `dir`, leads to; `None` if it is portable as written or leads elsewhere.
    fn leading_into_project(&self, dir: &str, written: &str) -> Option<String> {
        if portable(written) {
            return None;
        }
        let (source, vars) = self.path_vars(dir);
        self.inside(&source.join(vars.resolve_path(written).ok()?))
    }

    fn entries_named(&self, names: &[&str]) -> Vec<String> {
        self.entries.keys().filter(|k| names.contains(&k.rsplit('/').next().unwrap_or(k))).cloned().collect()
    }

    /// Re-base the rows of the footprint, symbol and design block library tables that lead into
    /// the project by a path of this machine: an absolute one, or one through a variable.
    fn library_tables(&mut self) {
        for rel in self.entries_named(&[TABLE, SYM_TABLE, BLOCK_LIB_TABLE]) {
            let Some(mut tree) = self.tree(&rel) else { continue };
            let dir = parent(&rel).to_owned();
            let mut changed = false;
            for row in tree.as_list_mut().into_iter().flatten().filter(|c| c.is("lib")) {
                let Some(inside) = row.child_str("uri").and_then(|uri| self.leading_into_project(&dir, uri)) else { continue };
                set(row, "uri", &project_path(&dir, &inside));
                changed = true;
            }
            if changed {
                self.entries.insert(rel, to_kicad_string(&tree, FormatMode::LibraryTable).into_bytes());
            }
        }
    }

    /// Re-base the `[paths]` values of the settings files that lead into the project, and report
    /// those that are absolute folders elsewhere on this machine.
    fn settings(&mut self) {
        for rel in self.entries_named(&[CONFIG]) {
            let text = self.entries.get(&rel).and_then(|b| std::str::from_utf8(b).ok());
            let Some(mut doc) = text.and_then(|t| t.parse::<toml_edit::DocumentMut>().ok()) else {
                self.notes.insert(format!("{rel} cannot be read; it is archived as it is"));
                continue;
            };
            let Some(paths) = doc.get_mut("paths").and_then(toml_edit::Item::as_table_like_mut) else { continue };
            let dir = parent(&rel).to_owned();
            let mut changed = false;
            for (name, item) in paths.iter_mut() {
                let Some(value) = item.as_value_mut() else { continue };
                let Some(written) = value.as_str().map(str::to_owned) else { continue };
                if let Some(inside) = self.leading_into_project(&dir, &written) {
                    // Keeps the comment on the line.
                    let decor = value.decor().clone();
                    *value = toml_edit::Value::from(project_path(&dir, &inside));
                    *value.decor_mut() = decor;
                    changed = true;
                } else if Path::new(&written).is_absolute() {
                    let name = name.get();
                    self.notes.insert(format!("{rel}: path variable {name} is `{written}`, a folder of this machine; set it where the archive is opened"));
                }
            }
            if changed {
                self.entries.insert(rel, doc.to_string().into_bytes());
            }
        }
    }

    fn entries_with(&self, extension: &str) -> Vec<String> {
        let suffix = format!(".{extension}");
        self.entries.keys().filter(|k| k.ends_with(&suffix)).cloned().collect()
    }

    /// Re-base the board paths of the panels, taking in the boards from outside the project;
    /// those boards are added to `boards`.
    fn panels(&mut self, boards: &mut Vec<(String, PathBuf)>) -> Result<(), ArchiveError> {
        // Real path of an outside board to its archive path.
        let mut taken: BTreeMap<PathBuf, String> = BTreeMap::new();
        for panel in self.entries_with("ticad_panel") {
            let Some(mut tree) = self.tree(&panel) else { continue };
            let dir = parent(&panel).to_owned();
            let source = self.source_of(&dir);
            let mut changed = false;
            for instance in tree.as_list_mut().into_iter().flatten().filter(|c| c.is("instance")) {
                let Some(written) = instance.child_str("board").map(str::to_owned) else { continue };
                let file = source.join(&written);
                if !file.is_file() {
                    self.notes.insert(format!("{panel}: board `{written}` is not found"));
                    continue;
                }
                let rel = match self.inside(&file) {
                    Some(rel) if !Path::new(&written).is_absolute() => {
                        self.include(&rel, &file)?;
                        continue;
                    }
                    Some(rel) => rel,
                    None => {
                        let real = std::fs::canonicalize(&file).map_err(io(&file))?;
                        match taken.get(&real) {
                            Some(rel) => rel.clone(),
                            None => {
                                let rel = self.outside_board(&real)?;
                                self.sources.insert(parent(&rel).to_owned(), real.parent().map(Path::to_path_buf).unwrap_or_default());
                                boards.push((rel.clone(), real.clone()));
                                taken.insert(real, rel.clone());
                                rel
                            }
                        }
                    }
                };
                set(instance, "board", &relative(&dir, &rel));
                changed = true;
            }
            if changed {
                self.entries.insert(panel, to_kicad_string(&tree, FormatMode::Normal).into_bytes());
            }
        }
        Ok(())
    }

    /// Take in the board `file` and its design files under `boards/`; its archive path.
    fn outside_board(&mut self, file: &Path) -> Result<String, ArchiveError> {
        let text = |s: Option<&std::ffi::OsStr>| s.map(|n| made_plain(&n.to_string_lossy())).unwrap_or_default();
        let (name, stem) = (text(file.file_name()), text(file.file_stem()));
        let mut dir = join("boards", &stem);
        let mut n = 1;
        while self.entries.keys().any(|k| k.to_lowercase().starts_with(&format!("{}/", dir.to_lowercase()))) {
            n += 1;
            dir = join("boards", &format!("{stem}-{n}"));
        }
        let rel = join(&dir, &name);
        self.include(&rel, file)?;
        let own = ["kicad_pro", "kicad_dru", "ticad.net"].map(|ext| file.with_extension(ext));
        let shared = [CONFIG, TABLE, SYM_TABLE, BLOCK_LIB_TABLE].map(|n| file.with_file_name(n));
        for sibling in own.iter().chain(&shared).filter(|p| p.is_file()) {
            let child = join(&dir, &text(sibling.file_name()));
            self.include(&child, sibling)?;
        }
        let padstacks = file.with_file_name(PADSTACK_DIR);
        if padstacks.is_dir() {
            self.walk(&padstacks, &join(&dir, PADSTACK_DIR), 1)?;
        }
        Ok(rel)
    }

    /// Take in the drawing sheets the project files name, and re-base the names.
    fn drawing_sheets(&mut self) -> Result<(), ArchiveError> {
        for pro in self.entries_with("kicad_pro") {
            let Some(mut json) = self.entries.get(&pro).and_then(|b| serde_json::from_slice::<Json>(b).ok()) else {
                self.notes.insert(format!("{pro} cannot be read, so its drawing sheet is not collected"));
                continue;
            };
            let dir = parent(&pro).to_owned();
            let (source, vars) = self.path_vars(&dir);
            let mut changed = false;
            for section in ["pcbnew", "schematic"] {
                let pointer = format!("/{section}/page_layout_descr_file");
                let written = json.pointer(&pointer).and_then(Json::as_str).unwrap_or_default().to_owned();
                if written.is_empty() || written.starts_with("kicad-embed://") {
                    continue;
                }
                let Some(file) = vars.resolve_path(&written).ok().map(|p| source.join(p)).filter(|p| p.is_file()) else {
                    self.notes.insert(format!("drawing sheet `{written}` of {pro} is not found"));
                    continue;
                };
                let rel = match self.inside(&file) {
                    Some(rel) => {
                        self.include(&rel, &file)?;
                        if portable(&written) {
                            continue;
                        }
                        rel
                    }
                    None => {
                        let bytes = std::fs::read(&file).map_err(io(&file))?;
                        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        self.place(&join(&dir, "sheets"), &name, bytes)
                    }
                };
                if let Some(slot) = json.pointer_mut(&pointer) {
                    *slot = Json::String(relative(&dir, &rel));
                    changed = true;
                }
            }
            if changed {
                let mut text = serde_json::to_string_pretty(&json).map_err(|e| bad(format!("{pro}: {e}")))?;
                text.push('\n');
                self.entries.insert(pro, text.into_bytes());
            }
        }
        Ok(())
    }

    /// Make relative the absolute output paths of jobs that lead into the project.
    fn jobs(&mut self) -> Result<(), ArchiveError> {
        const KEY: &str = "output_path";
        for rel in self.entries_with(JOB_EXT) {
            let name = rel.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map_or("", |(stem, _)| stem).to_owned();
            let Some(mut job) = self.entries.get(&rel).and_then(|b| std::str::from_utf8(b).ok()).and_then(|t| Job::parse(&name, t).ok()) else {
                self.notes.insert(format!("{rel} cannot be read; it is archived as it is"));
                continue;
            };
            let output = self.source_of(parent(&rel)).join("outputs").join(&name);
            let job_base = absolute_in(&output, &job.text_at(None, KEY).unwrap_or_default());
            let mut changed = false;
            for step in std::iter::once(None).chain((1..=job.steps().len()).map(Some)) {
                let Some(text) = job.text_at(step, KEY) else { continue };
                // Only the folders before the first variable are a known place.
                let literal = match text.find("${") {
                    Some(i) => text[..i].rfind(['/', '\\']).map_or(0, |s| s + 1),
                    None => text.len(),
                };
                let (head, tail) = text.split_at(literal);
                let place = absolute_in(Path::new(""), head);
                if !Path::new(head).is_absolute() || !place.starts_with(&self.root) {
                    continue;
                }
                let base = if step.is_some() { &job_base } else { &output };
                let mut new = path_from(base, Path::new(""), &place.to_string_lossy());
                if !tail.is_empty() {
                    new = join(&new, tail);
                }
                if new.is_empty() {
                    new = ".".into();
                }
                job.set_text_at(step, KEY, &new).map_err(|e| bad(format!("{rel}: {e}")))?;
                changed = true;
            }
            if changed {
                self.entries.insert(rel, job.to_text().into_bytes());
            }
        }
        Ok(())
    }
}

fn pair(name: &str, value: Sexpr) -> Sexpr {
    Sexpr::list(vec![Sexpr::atom(name), value])
}

/// Set the text of the child `name` of `node`, adding the child if there is none.
fn set(node: &mut Sexpr, name: &str, value: &str) {
    let new = pair(name, Sexpr::string(value));
    match node.child_mut(name) {
        Some(child) => *child = new,
        None => {
            if let Some(parts) = node.as_list_mut() {
                parts.push(new);
            }
        }
    }
}

/// Write the project of `board`, a saved board file, into the zip file `file`.
pub fn archive_project(board: &Path, file: &Path, libs: &dyn ArchiveLibraries) -> Result<ArchiveReport, ArchiveError> {
    let folder = board.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let root = std::fs::canonicalize(folder).map_err(io(folder))?;
    let name = board.file_name().ok_or_else(|| bad(format!("{}: not a board file", board.display())))?.to_string_lossy().into_owned();
    let mut b = Builder {
        root: root.clone(),
        libs,
        entries: BTreeMap::new(),
        sources: BTreeMap::new(),
        user: ticad_platform::config_dir().and_then(|c| read_user_vars(&c.join("ticad").join("paths.toml")).ok()).unwrap_or_default(),
        footprints: BTreeSet::new(),
        models: BTreeSet::new(),
        notes: BTreeSet::new(),
    };
    b.walk(&root, "", 0)?;
    if !safe_entry(&name) || !root.join(&name).is_file() {
        return Err(bad(format!("{}: not a board file that can be archived", board.display())));
    }
    b.include(&name, &root.join(&name))?;

    let mut boards: Vec<(String, PathBuf)> = b.entries_with("kicad_pcb").into_iter().map(|rel| (rel.clone(), root.join(rel))).collect();
    b.panels(&mut boards)?;
    let (blocks, boards): (Vec<_>, Vec<_>) = boards.into_iter().partition(|(rel, _)| in_block(rel));
    let mut folders: BTreeMap<String, Vec<BoardFile>> = BTreeMap::new();
    for (rel, file) in &boards {
        folders.entry(parent(rel).to_owned()).or_default().push(BoardFile { rel: rel.clone(), file: file.clone(), context: file.clone() });
    }
    for dir in folders.keys() {
        if b.source_of(dir).join(PLUGINS).is_dir() {
            let plugins = join(dir, PLUGINS);
            b.notes.insert(format!("the plugins in `{plugins}` are not archived; jobs and commands that use them will not work until the folder is copied where the archive is opened"));
        }
    }
    // After the boards, so that a footprint both use is taken as the board has it.
    for (rel, file) in blocks {
        // A schematic-only block has an empty board.
        if b.entries.get(&rel).is_none_or(|bytes| bytes.trim_ascii().is_empty()) {
            continue;
        }
        // The library is `<nickname>.kicad_blocks/<name>.kicad_block`; its owner is the nearest
        // folder above it that has a board, which the project folder always has.
        let mut owner = parent(parent(parent(&rel)));
        while !owner.is_empty() && !folders.contains_key(owner) {
            owner = parent(owner);
        }
        if let Some(of_dir) = folders.get_mut(owner) {
            let context = of_dir[0].context.clone();
            of_dir.push(BoardFile { rel, file, context });
        }
    }
    for (dir, of_dir) in &folders {
        b.boards(dir, of_dir)?;
    }
    b.drawing_sheets()?;
    b.jobs()?;
    b.library_tables();
    b.settings();

    let mut manifest = toml::Table::new();
    manifest.insert("version".into(), toml::Value::Integer(VERSION));
    manifest.insert("open".into(), toml::Value::String(name));
    b.entries.insert(MANIFEST.into(), manifest.to_string().into_bytes());

    write_atomic_bytes(file, &write_zip(&b.entries)?).map_err(|e| bad(e.to_string()))?;
    Ok(ArchiveReport {
        path: file.to_owned(),
        files: b.entries.len() - 1,
        boards: boards.len(),
        footprints: b.footprints.len(),
        models: b.models.len(),
        notes: b.notes.into_iter().collect(),
    })
}

fn write_zip(entries: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, ArchiveError> {
    let large = || bad("the project is too large for one zip file");
    let count = u16::try_from(entries.len()).ok().filter(|n| *n < u16::MAX).ok_or_else(large)?;
    let short = |n: usize| u16::try_from(n).map_err(|_| large());
    let long = |n: usize| u32::try_from(n).ok().filter(|n| *n < u32::MAX).ok_or_else(large);
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let mut total = 0u64;
    for (name, data) in entries {
        total += data.len() as u64;
        if data.len() as u64 > MAX_ENTRY_BYTES || total > MAX_TOTAL_BYTES {
            return Err(large());
        }
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = deflate.write_all(data).and_then(|()| deflate.finish()).map_err(|e| bad(format!("{name}: {e}")))?;
        // What does not shrink is stored.
        let (method, packed) = if packed.len() < data.len() { (8u16, packed.as_slice()) } else { (0, data.as_slice()) };
        let offset = long(out.len())?;
        let mut common = Vec::new();
        // Version needed, flags (UTF-8 names), method, time and date.
        for v in [20, 0x0800, method, 0, ZIP_DATE] {
            common.extend(v.to_le_bytes());
        }
        for v in [crc.sum(), long(packed.len())?, long(data.len())?] {
            common.extend(v.to_le_bytes());
        }
        common.extend(short(name.len())?.to_le_bytes());
        common.extend(0u16.to_le_bytes());

        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(packed);

        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&common);
        // Comment length, disk number, internal and external attributes.
        central.extend([0; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let start = long(out.len())?;
    let length = long(central.len())?;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    for v in [0, 0, count, count] {
        out.extend(v.to_le_bytes());
    }
    out.extend(length.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

fn damaged() -> ArchiveError {
    bad("the zip file is truncated or damaged")
}

fn bytes_at(b: &[u8], at: usize, n: usize) -> Result<&[u8], ArchiveError> {
    at.checked_add(n).and_then(|end| b.get(at..end)).ok_or_else(damaged)
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, ArchiveError> {
    let s = bytes_at(b, at, 2)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, ArchiveError> {
    let s = bytes_at(b, at, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Every file of a zip archive, each name checked to stay inside the target directory.
fn read_zip(zip: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, ArchiveError> {
    // The end record is 22 bytes and a comment of up to 65535.
    let last = zip.len().checked_sub(22).ok_or_else(|| bad("not a zip file"))?;
    let end = (last.saturating_sub(0xffff)..=last).rev().find(|&i| zip.get(i..i + 4) == Some(b"PK\x05\x06")).ok_or_else(|| bad("not a zip file"))?;
    let count = u16_at(zip, end + 10)?;
    let mut at = u32_at(zip, end + 16)? as usize;
    let mut out = BTreeMap::new();
    let mut total = 0u64;
    for _ in 0..count {
        if u32_at(zip, at)? != 0x0201_4b50 {
            return Err(damaged());
        }
        let (flags, method, crc) = (u16_at(zip, at + 8)?, u16_at(zip, at + 10)?, u32_at(zip, at + 16)?);
        let (packed, size) = (u32_at(zip, at + 20)? as usize, u64::from(u32_at(zip, at + 24)?));
        let name_length = usize::from(u16_at(zip, at + 28)?);
        let skip = 46 + name_length + usize::from(u16_at(zip, at + 30)?) + usize::from(u16_at(zip, at + 32)?);
        let header = u32_at(zip, at + 42)? as usize;
        let name = String::from_utf8(bytes_at(zip, at + 46, name_length)?.to_vec()).map_err(|_| bad("an entry's name is not UTF-8"))?;
        at = at.checked_add(skip).ok_or_else(damaged)?;
        let folder = name.strip_suffix('/');
        if !safe_entry(folder.unwrap_or(&name)) {
            return Err(bad(format!("the archive has an entry with an unsafe path: {name:?}; nothing is unpacked")));
        }
        if folder.is_some() {
            continue;
        }
        total += size;
        if size > MAX_ENTRY_BYTES || total > MAX_TOTAL_BYTES {
            return Err(bad("the archive's contents are too large"));
        }
        if flags & 1 != 0 {
            return Err(bad(format!("{name}: the entry is encrypted")));
        }
        if u32_at(zip, header)? != 0x0403_4b50 {
            return Err(damaged());
        }
        let start = header + 30 + usize::from(u16_at(zip, header + 26)?) + usize::from(u16_at(zip, header + 28)?);
        let stored = bytes_at(zip, start, packed)?;
        let mut data = Vec::new();
        match method {
            0 => data.extend_from_slice(stored),
            8 => {
                flate2::read::DeflateDecoder::new(stored).take(size + 1).read_to_end(&mut data).map_err(|_| damaged())?;
            }
            m => return Err(bad(format!("{name}: compression method {m} is not read"))),
        }
        let mut sum = flate2::Crc::new();
        sum.update(&data);
        if data.len() as u64 != size || sum.sum() != crc {
            return Err(damaged());
        }
        if out.insert(name.clone(), data).is_some() {
            return Err(bad(format!("the archive holds two files named {name}")));
        }
    }
    Ok(out)
}

/// Whether `entry` can be written below `dir` as `bytes`: no link or file is in the way, and a
/// file that is there holds the same. True if it has to be written.
fn writable(dir: &Path, entry: &str, bytes: &[u8]) -> Result<bool, ArchiveError> {
    let mut path = dir.to_owned();
    let mut parts = Path::new(entry).components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else { return Err(bad(format!("unsafe path: {entry:?}"))) };
        path.push(name);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(ArchiveError::Io(path, e)),
        };
        let last = parts.peek().is_none();
        if meta.is_symlink() || meta.is_dir() == last {
            return Err(bad(format!("{} is in the way; unpack into an empty directory", path.display())));
        }
    }
    if std::fs::read(&path).map_err(io(&path))? == bytes {
        Ok(false)
    } else {
        Err(bad(format!("{} exists and differs; unpack into an empty directory", path.display())))
    }
}

/// Unpack the project archive `file` into the directory `dir`. Nothing is written unless all of it
/// can be.
pub fn unarchive_project(file: &Path, dir: &Path) -> Result<Unarchived, ArchiveError> {
    let mut zip = Vec::new();
    std::fs::File::open(file).and_then(|f| f.take(MAX_TOTAL_BYTES).read_to_end(&mut zip)).map_err(io(file))?;
    let mut entries = read_zip(&zip)?;
    let not_one = || bad(format!("{} is not a ticad project archive", file.display()));
    let manifest = entries.remove(MANIFEST).ok_or_else(not_one)?;
    let manifest: toml::Table = std::str::from_utf8(&manifest).ok().and_then(|t| t.parse().ok()).ok_or_else(not_one)?;
    if manifest.get("version").and_then(toml::Value::as_integer) != Some(VERSION) {
        return Err(bad(format!("{}: this version of ticad cannot read the archive", file.display())));
    }
    let open = manifest.get("open").and_then(toml::Value::as_str).filter(|n| entries.contains_key(*n)).ok_or_else(not_one)?;

    let dir = absolute_in(Path::new(""), &dir.to_string_lossy());
    let mut new = Vec::new();
    for (name, bytes) in &entries {
        if writable(&dir, name, bytes)? {
            new.push((dir.join(name), bytes));
        }
    }
    std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    for (path, bytes) in new {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(io(folder))?;
        }
        // `create_new` follows no link and replaces nothing.
        std::fs::File::create_new(&path).and_then(|mut f| f.write_all(bytes)).map_err(io(&path))?;
    }
    Ok(Unarchived { board: dir.join(open), files: entries.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_between_archive_folders() {
        assert_eq!(relative("", "models/r.wrl"), "models/r.wrl");
        assert_eq!(relative("boards/a", "lib.pretty"), "../../lib.pretty");
        assert_eq!(relative("sub", "sub/models/r.wrl"), "models/r.wrl");
        assert_eq!(project_path("", ""), "${KIPRJMOD}");
    }

    #[test]
    fn file_name_takes_variables() {
        let vars = |n: &str| match n {
            "REVISION" => Some("B/2".to_owned()),
            "EMPTY" => Some(String::new()),
            _ => None,
        };
        assert_eq!(archive_file_name("out/a-${REVISION}.zip", &vars).unwrap(), "out/a-B_2.zip");
        assert!(archive_file_name("a-${EMPTY}.zip", &vars).is_err());
        assert!(archive_file_name("a-${NONE}.zip", &vars).is_err());
        assert!(archive_file_name("a-${.zip", &vars).is_err());
    }

    #[test]
    fn zip_reads_back_what_it_wrote() {
        let entries: BTreeMap<String, Vec<u8>> =
            [("a".to_owned(), Vec::new()), ("d/b".to_owned(), vec![7; 4096]), ("c".to_owned(), b"xy".to_vec())].into();
        assert_eq!(read_zip(&write_zip(&entries).unwrap()).unwrap(), entries);
    }
}
