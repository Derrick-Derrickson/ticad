//! Library tables (REQ_LIB_069, REQ_LIB_070, ARCH_LIB_001): KiCad's `fp-lib-table` files, the
//! global one in the user's configuration directory and the project one beside the board, and the
//! `Resolver` that merges both and turns a `LibId` into a library. Paths are local; nothing is
//! fetched.

use crate::library::{FootprintLibs, LibError, LibId, kicad_env, user_vars};
use crate::pretty::PrettyLibrary;
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use ticad_project::{PathVarError, PathVars, Project, vars_from_table};
use ticad_sexpr::Sexpr;

/// The file name of a footprint library table.
pub const FP_LIB_TABLE: &str = "fp-lib-table";
/// The format name of a native `.pretty` directory library.
pub const KICAD_FORMAT: &str = "KiCad";

/// Errors of library tables and their resolution.
#[derive(Debug)]
pub enum TableError {
    Io(PathBuf, std::io::Error),
    /// The file is not a library table.
    Parse(PathBuf, String),
    /// No entry of that nickname in the table.
    NoEntry(String),
    /// An entry of that nickname exists already.
    Duplicate(String),
    /// The entry is disabled, so it is not resolved.
    Disabled(String),
    /// The entry's path uses a variable that is undefined or refers to itself.
    Variable { nickname: String, error: PathVarError },
    /// The entry's format is not one ticad reads (the entry is kept in the file unchanged).
    UnsupportedFormat { nickname: String, format: String },
    /// The nickname is empty or contains a character a nickname may not have.
    InvalidNickname(String),
    /// No table file can be named: no board, or no configuration directory.
    NoTable(String),
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TableError::Io(p, e) => write!(f, "library table {}: {e}", p.display()),
            TableError::Parse(p, m) => write!(f, "library table {} is not valid: {m}", p.display()),
            TableError::NoEntry(n) => write!(f, "no library table entry `{n}`"),
            TableError::Duplicate(n) => write!(f, "library table entry `{n}` exists already"),
            TableError::Disabled(n) => write!(f, "library `{n}` is disabled in its library table"),
            TableError::Variable { nickname, error } => write!(f, "library `{nickname}`: {error}"),
            TableError::UnsupportedFormat { nickname, format } => {
                write!(f, "library `{nickname}` has format `{format}`, which ticad does not read")
            }
            TableError::InvalidNickname(n) => write!(f, "`{n}` is not a valid library nickname"),
            TableError::NoTable(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for TableError {}

impl From<TableError> for LibError {
    fn from(e: TableError) -> Self {
        match e {
            TableError::Io(p, e) => LibError::Io(e).in_file(&p),
            TableError::NoEntry(n) => LibError::NotFound(n),
            other => LibError::Parse(other.to_string()),
        }
    }
}

/// Which table an entry comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TableScope {
    Project,
    Global,
}

impl TableScope {
    pub fn as_str(self) -> &'static str {
        match self {
            TableScope::Project => "project",
            TableScope::Global => "global",
        }
    }

    /// The table file of this scope: beside the board for the project, the user's for the global.
    pub fn file(self, board: Option<&Path>) -> Result<PathBuf, TableError> {
        match self {
            TableScope::Project => board
                .map(LibTable::project_path)
                .ok_or_else(|| TableError::NoTable("no open board: the project library table is the one beside a board".to_owned())),
            TableScope::Global => LibTable::global_path().ok_or_else(|| TableError::NoTable("no user configuration directory for the global library table".to_owned())),
        }
    }

    pub fn parse(s: &str) -> Option<TableScope> {
        match s.trim().to_ascii_lowercase().as_str() {
            "project" => Some(TableScope::Project),
            "global" | "user" => Some(TableScope::Global),
            _ => None,
        }
    }
}

/// One row of a library table.
#[derive(Clone, Debug, PartialEq)]
pub struct TableEntry {
    pub nickname: String,
    /// The path as written, with `${VAR}` references unexpanded.
    pub path: String,
    /// The format (KiCad's `type`), for example `KiCad`.
    pub format: String,
    pub options: String,
    pub description: String,
    pub enabled: bool,
    pub visible: bool,
    /// Fields of the row ticad does not know, kept in order and written back unchanged.
    extra: Vec<Sexpr>,
}

impl TableEntry {
    /// A native `.pretty` entry, enabled and visible.
    pub fn new(nickname: impl Into<String>, path: impl Into<String>) -> TableEntry {
        TableEntry {
            nickname: nickname.into(),
            path: path.into(),
            format: KICAD_FORMAT.to_owned(),
            options: String::new(),
            description: String::new(),
            enabled: true,
            visible: true,
            extra: Vec::new(),
        }
    }

    fn from_sexpr(node: &Sexpr) -> Option<TableEntry> {
        let nickname = node.child_str("name")?.to_owned();
        let mut e = TableEntry::new(nickname, node.child_str("uri").unwrap_or_default());
        e.format = node.child_str("type").unwrap_or(KICAD_FORMAT).to_owned();
        e.options = node.child_str("options").unwrap_or_default().to_owned();
        e.description = node.child_str("descr").unwrap_or_default().to_owned();
        let flag = |name: &str| node.child(name).is_some() || node.has_flag(name);
        e.enabled = !flag("disabled");
        e.visible = !flag("hidden");
        for c in node.args() {
            let known = ["name", "type", "uri", "options", "descr", "disabled", "hidden"];
            if !known.iter().any(|k| c.is(k) || matches!(c, Sexpr::Atom(a) if a == k)) {
                e.extra.push(c.clone());
            }
        }
        Some(e)
    }

    fn write(&self, out: &mut String) {
        let q = |s: &str| ticad_sexpr::to_compact(&Sexpr::Str(s.to_owned()));
        out.push_str(&format!(
            "\t(lib (name {}) (type {}) (uri {}) (options {}) (descr {})",
            q(&self.nickname),
            q(&self.format),
            q(&self.path),
            q(&self.options),
            q(&self.description)
        ));
        if !self.enabled {
            out.push_str(" (disabled)");
        }
        if !self.visible {
            out.push_str(" (hidden)");
        }
        for x in &self.extra {
            out.push(' ');
            out.push_str(&ticad_sexpr::to_compact(x));
        }
        out.push_str(")\n");
    }
}

/// A change to an entry: a field left `None` keeps its value.
#[derive(Clone, Debug, Default)]
pub struct EntryEdit {
    pub path: Option<String>,
    pub format: Option<String>,
    pub options: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub visible: Option<bool>,
}

/// A footprint library table: KiCad's `fp-lib-table` file.
#[derive(Clone, Debug, Default)]
pub struct LibTable {
    /// The file's `(version N)`, if it has one.
    version: Option<String>,
    entries: Vec<TableEntry>,
    /// Top-level nodes ticad does not know, written back after the version.
    extra: Vec<Sexpr>,
    /// The text the table was parsed from and its canonical rendering then: while the table is
    /// unchanged it is written back as it was read, byte for byte.
    source: Option<(String, String)>,
}

fn valid_nickname(n: &str) -> bool {
    !n.trim().is_empty() && !n.contains(':') && !n.contains('"') && !n.contains(['\n', '\r'])
}

impl LibTable {
    /// An empty table in the current KiCad file version.
    pub fn new() -> LibTable {
        LibTable { version: Some("7".to_owned()), ..Default::default() }
    }

    /// Parse the text of an `fp-lib-table` file.
    pub fn parse(text: &str) -> Result<LibTable, String> {
        let root = ticad_sexpr::parse(text).map_err(|e| e.to_string())?;
        if !root.is("fp_lib_table") {
            return Err("it does not start with (fp_lib_table".to_owned());
        }
        let mut t = LibTable::default();
        for c in root.args() {
            if c.is("version") {
                t.version = c.arg(0).and_then(|a| a.as_str()).map(str::to_owned);
            } else if c.is("lib") {
                match TableEntry::from_sexpr(c) {
                    Some(e) => t.entries.push(e),
                    None => return Err("a (lib ...) row has no (name ...)".to_owned()),
                }
            } else {
                t.extra.push(c.clone());
            }
        }
        let canonical = t.render();
        t.source = Some((text.to_owned(), canonical));
        Ok(t)
    }

    /// Read a table file. A file that does not exist is an empty table.
    pub fn read(path: &Path) -> Result<LibTable, TableError> {
        match std::fs::read_to_string(path) {
            Ok(text) => LibTable::parse(&text).map_err(|m| TableError::Parse(path.to_owned(), m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LibTable::new()),
            Err(e) => Err(TableError::Io(path.to_owned(), e)),
        }
    }

    fn render(&self) -> String {
        let mut out = String::from("(fp_lib_table\n");
        if let Some(v) = &self.version {
            out.push_str(&format!("\t(version {v})\n"));
        }
        for x in &self.extra {
            out.push('\t');
            out.push_str(&ticad_sexpr::to_compact(x));
            out.push('\n');
        }
        for e in &self.entries {
            e.write(&mut out);
        }
        out.push_str(")\n");
        out
    }

    /// The file text. A table not changed since it was read gives its source text unchanged.
    pub fn to_text(&self) -> String {
        let canonical = self.render();
        match &self.source {
            Some((text, original)) if *original == canonical => text.clone(),
            _ => canonical,
        }
    }

    /// Write the table, replacing the file through a temporary file. Parent directories are made.
    pub fn write(&self, path: &Path) -> Result<(), TableError> {
        let io = |e| TableError::Io(path.to_owned(), e);
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_text()).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
    }

    /// The project table beside a board.
    pub fn project_path(board: &Path) -> PathBuf {
        board.parent().filter(|d| !d.as_os_str().is_empty()).map_or_else(|| PathBuf::from(FP_LIB_TABLE), |d| d.join(FP_LIB_TABLE))
    }

    /// The global table: the newest KiCad configuration's when there is one, otherwise ticad's own
    /// beside its configuration. `None` without a configuration directory.
    pub fn global_path() -> Option<PathBuf> {
        let base = ticad_platform::config_dir()?;
        let cfg = base.join("kicad");
        let mut vers: Vec<PathBuf> = std::fs::read_dir(&cfg)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join(FP_LIB_TABLE).is_file())
            .collect();
        let version = |p: &PathBuf| {
            p.file_name().and_then(|n| n.to_str()).map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>()).unwrap_or_default()
        };
        vers.sort_by_key(|p| std::cmp::Reverse(version(p)));
        Some(vers.first().map_or_else(|| base.join("ticad").join(FP_LIB_TABLE), |v| v.join(FP_LIB_TABLE)))
    }

    pub fn entries(&self) -> &[TableEntry] {
        &self.entries
    }

    pub fn get(&self, nickname: &str) -> Option<&TableEntry> {
        self.entries.iter().find(|e| e.nickname == nickname)
    }

    /// Add a row at the end. The nickname must be new.
    pub fn add(&mut self, entry: TableEntry) -> Result<(), TableError> {
        if !valid_nickname(&entry.nickname) {
            return Err(TableError::InvalidNickname(entry.nickname));
        }
        if self.get(&entry.nickname).is_some() {
            return Err(TableError::Duplicate(entry.nickname));
        }
        self.entries.push(entry);
        Ok(())
    }

    /// Change the fields of a row that `edit` names.
    pub fn edit(&mut self, nickname: &str, edit: &EntryEdit) -> Result<(), TableError> {
        let e = self.entries.iter_mut().find(|e| e.nickname == nickname).ok_or_else(|| TableError::NoEntry(nickname.to_owned()))?;
        if let Some(v) = &edit.path {
            e.path = v.clone();
        }
        if let Some(v) = &edit.format {
            e.format = v.clone();
        }
        if let Some(v) = &edit.options {
            e.options = v.clone();
        }
        if let Some(v) = &edit.description {
            e.description = v.clone();
        }
        if let Some(v) = edit.enabled {
            e.enabled = v;
        }
        if let Some(v) = edit.visible {
            e.visible = v;
        }
        Ok(())
    }

    /// Give a row another nickname, keeping its place and its other fields.
    pub fn rename(&mut self, nickname: &str, new: &str) -> Result<(), TableError> {
        if !valid_nickname(new) {
            return Err(TableError::InvalidNickname(new.to_owned()));
        }
        if new != nickname && self.get(new).is_some() {
            return Err(TableError::Duplicate(new.to_owned()));
        }
        let e = self.entries.iter_mut().find(|e| e.nickname == nickname).ok_or_else(|| TableError::NoEntry(nickname.to_owned()))?;
        e.nickname = new.to_owned();
        Ok(())
    }

    /// Remove a row.
    pub fn remove(&mut self, nickname: &str) -> Result<TableEntry, TableError> {
        let i = self.entries.iter().position(|e| e.nickname == nickname).ok_or_else(|| TableError::NoEntry(nickname.to_owned()))?;
        Ok(self.entries.remove(i))
    }
}

/// A table row as the resolver sees it: where it comes from, and what it resolves to.
#[derive(Debug)]
pub struct ResolvedEntry {
    pub scope: TableScope,
    pub entry: TableEntry,
    /// The directory the path expands to, or why it does not.
    pub location: Result<PathBuf, TableError>,
}

/// Where a resolver reads environment variables from.
type EnvFn = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// The global and project tables merged, with the path variables to expand their rows.
pub struct Resolver {
    project: LibTable,
    global: LibTable,
    vars: PathVars,
    env: EnvFn,
    fallback: Option<FootprintLibs>,
}

impl Resolver {
    /// A resolver over two tables. `vars` holds the project's and the user's path variables; the
    /// environment (with KiCad's default footprint directory) is the last source of variables.
    pub fn new(global: LibTable, project: LibTable, vars: PathVars) -> Resolver {
        Resolver { project, global, vars, env: Box::new(kicad_env), fallback: None }
    }

    /// Replace the environment variables are read from (tests and callers with their own).
    pub fn with_env(mut self, env: impl Fn(&str) -> Option<String> + Send + Sync + 'static) -> Resolver {
        self.env = Box::new(env);
        self
    }

    /// Footprints named by a nickname no table has are looked up through `libs`, the search
    /// directories that serve boards with no tables.
    pub fn with_fallback(mut self, libs: FootprintLibs) -> Resolver {
        self.fallback = Some(libs);
        self
    }

    /// The resolver of a board: the project table beside it, the global table, the project's and
    /// the user's path variables, and the search directories as fallback. Unreadable tables are
    /// reported in the second value and contribute nothing.
    pub fn for_board(board: Option<&Path>) -> (Resolver, Vec<TableError>) {
        let mut problems = Vec::new();
        let mut read = |p: Option<PathBuf>| match p.map(|p| LibTable::read(&p)) {
            Some(Ok(t)) => t,
            Some(Err(e)) => {
                problems.push(e);
                LibTable::new()
            }
            None => LibTable::new(),
        };
        let project = read(board.map(LibTable::project_path));
        let global = read(LibTable::global_path());
        let (user, _) = user_vars();
        let board_dir = board.and_then(|b| std::fs::canonicalize(b).ok()).and_then(|b| b.parent().map(Path::to_path_buf)).unwrap_or_default();
        let project_vars = board.and_then(|b| Project::open_lenient(b).ok()).map(|p| vars_from_table(p.config())).unwrap_or_default();
        let vars = PathVars::new(board_dir, project_vars, user);
        let resolver = Resolver::new(global, project, vars).with_fallback(FootprintLibs::new(&[], board));
        (resolver, problems)
    }

    pub fn table(&self, scope: TableScope) -> &LibTable {
        match scope {
            TableScope::Project => &self.project,
            TableScope::Global => &self.global,
        }
    }

    /// Expand the `${VAR}` references of a path as for a table row.
    pub fn expand(&self, path: &str) -> Result<PathBuf, PathVarError> {
        self.vars.resolve_path_with_env(path, &*self.env)
    }

    fn locate(&self, e: &TableEntry) -> Result<PathBuf, TableError> {
        self.vars
            .resolve_path_with_env(&e.path, &*self.env)
            .map_err(|error| TableError::Variable { nickname: e.nickname.clone(), error })
    }

    /// The merged rows: every project row, then the global rows whose nickname the project table
    /// does not use.
    pub fn entries(&self) -> Vec<ResolvedEntry> {
        let mut out: Vec<ResolvedEntry> = Vec::new();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for (scope, table) in [(TableScope::Project, &self.project), (TableScope::Global, &self.global)] {
            for e in table.entries() {
                if seen.insert(e.nickname.as_str()) {
                    out.push(ResolvedEntry { scope, entry: e.clone(), location: self.locate(e) });
                }
            }
        }
        out
    }

    /// The merged row of a nickname: the project's when both tables have one.
    pub fn entry(&self, nickname: &str) -> Option<(TableScope, &TableEntry)> {
        self.project
            .get(nickname)
            .map(|e| (TableScope::Project, e))
            .or_else(|| self.global.get(nickname).map(|e| (TableScope::Global, e)))
    }

    /// The directory of a library: its row's path with variables expanded. A disabled row, an
    /// undefined variable and a format ticad does not read are errors that name the row.
    pub fn library_dir(&self, nickname: &str) -> Result<PathBuf, TableError> {
        let (_, e) = self.entry(nickname).ok_or_else(|| TableError::NoEntry(nickname.to_owned()))?;
        if !e.enabled {
            return Err(TableError::Disabled(nickname.to_owned()));
        }
        if !e.format.eq_ignore_ascii_case(KICAD_FORMAT) {
            return Err(TableError::UnsupportedFormat { nickname: nickname.to_owned(), format: e.format.clone() });
        }
        self.locate(e)
    }

    /// The library a `LibId` names.
    pub fn library(&self, id: &LibId) -> Result<PrettyLibrary, TableError> {
        self.library_dir(&id.nickname).map(PrettyLibrary::open)
    }

    /// The `.kicad_mod` file of a footprint. A nickname that a table has resolves through its row
    /// only; any other goes through the fallback search directories, if there are any.
    pub fn find(&self, id: &LibId) -> Result<PathBuf, TableError> {
        if self.entry(&id.nickname).is_some() {
            let file = self.library_dir(&id.nickname)?.join(format!("{}.kicad_mod", id.name));
            return if file.is_file() { Ok(file) } else { Err(TableError::NoEntry(id.to_string())) };
        }
        match &self.fallback {
            Some(libs) => libs.find(&id.to_string()).map_err(|_| TableError::NoEntry(id.to_string())),
            None => Err(TableError::NoEntry(id.nickname.clone())),
        }
    }
}
