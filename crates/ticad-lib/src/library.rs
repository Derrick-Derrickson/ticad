//! Generic library traits, library-qualified identifiers, and footprint library resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use ticad_project::{PathVarError, PathVars, Project, read_user_vars, vars_from_table};

/// Errors returned by library operations.
#[derive(Debug)]
pub enum LibError {
    Io(std::io::Error),
    Parse(String),
    NotFound(String),
    ReadOnly(String),
    InvalidId(String),
}

impl LibError {
    /// A read or parse error with the file or directory it came from. An I/O error keeps its
    /// kind, so that callers can still match on it. Other errors, and messages that name the file
    /// already, are unchanged.
    pub fn in_file(self, path: &std::path::Path) -> Self {
        let file = path.display().to_string();
        match self {
            LibError::Parse(msg) if !msg.contains(&file) => LibError::Parse(format!("{file}: {msg}")),
            LibError::Io(e) if !e.to_string().contains(&file) => {
                LibError::Io(std::io::Error::new(e.kind(), format!("{file}: {e}")))
            }
            other => other,
        }
    }
}

impl fmt::Display for LibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibError::Io(e) => write!(f, "library I/O error: {e}"),
            LibError::Parse(msg) => write!(f, "library parse error: {msg}"),
            LibError::NotFound(name) => write!(f, "library item not found: {name}"),
            LibError::ReadOnly(msg) => write!(f, "library is read-only: {msg}"),
            LibError::InvalidId(id) => write!(f, "invalid library identifier: {id}"),
        }
    }
}

impl std::error::Error for LibError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LibError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for LibError {
    fn from(e: std::io::Error) -> Self {
        LibError::Io(e)
    }
}

/// A library-qualified item identifier (`nickname:name`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LibId {
    pub nickname: String,
    pub name: String,
}

impl LibId {
    /// Construct a `LibId` from a library nickname and item name.
    pub fn new(nickname: impl Into<String>, name: impl Into<String>) -> Self {
        Self { nickname: nickname.into(), name: name.into() }
    }

    /// Parse `nickname:name` (or bare `name` with an empty nickname).
    pub fn parse(s: &str) -> Result<Self, LibError> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(LibError::InvalidId(s.to_owned()));
        }
        match trimmed.split_once(':') {
            Some((nick, name)) => {
                if nick.is_empty() || name.is_empty() {
                    return Err(LibError::InvalidId(s.to_owned()));
                }
                Ok(Self { nickname: nick.to_owned(), name: name.to_owned() })
            }
            None => Ok(Self { nickname: String::new(), name: trimmed.to_owned() }),
        }
    }

    /// Split a string into `(nickname, name)` leniently, using `""` when no `:` is present.
    pub fn split(s: &str) -> (&str, &str) {
        s.split_once(':').unwrap_or(("", s))
    }
}

impl fmt::Display for LibId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.nickname.is_empty() {
            f.write_str(&self.name)
        } else {
            write!(f, "{}:{}", self.nickname, self.name)
        }
    }
}

impl FromStr for LibId {
    type Err = LibError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// A library of items of kind `T` (footprints, padstacks, design blocks, or read-only foreign
/// libraries).
pub trait Library<T> {
    /// List item names in this library in deterministic order.
    fn list(&self) -> Result<Vec<String>, LibError>;
    /// Load one item by name.
    fn load(&self, name: &str) -> Result<T, LibError>;
    /// Save or overwrite an item by name. Read-only libraries return `LibError::ReadOnly`.
    fn save(&self, name: &str, item: &T) -> Result<(), LibError>;
    /// Delete an item by name. Read-only libraries return `LibError::ReadOnly`.
    fn delete(&self, name: &str) -> Result<(), LibError>;
    /// Whether this library is read-only (e.g. foreign formats).
    fn is_read_only(&self) -> bool {
        false
    }
}

/// The environment for path variables: KiCad's footprint directory variables default to the
/// system's share directory when unset.
pub(crate) fn kicad_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .or_else(|| (name.starts_with("KICAD") && name.ends_with("_FOOTPRINT_DIR")).then(|| ticad_platform::kicad_footprint_dir().to_string_lossy().into_owned()))
}

/// Library name -> directory, from a KiCad `fp-lib-table`. Entries whose URI cannot be resolved
/// (an undefined or cyclic path variable) are left out and their problems are added to `problems`.
fn lib_table(path: &Path, vars: &PathVars, problems: &mut Vec<PathVarError>) -> Vec<(String, PathBuf)> {
    let Ok(src) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(t) = ticad_sexpr::parse(&src) else { return Vec::new() };
    t.children("lib")
        .filter_map(|lb| {
            let name = lb.child_str("name")?.to_owned();
            match vars.resolve_path_with_env(lb.child_str("uri")?, kicad_env) {
                Ok(dir) => Some((name, dir)),
                Err(e) => {
                    problems.push(e);
                    None
                }
            }
        })
        .collect()
}

/// The user's path variables, the `[paths]` of `ticad`'s user configuration file. A file that
/// cannot be read or parsed contributes nothing, and its error is returned for reporting.
pub(crate) fn user_vars() -> (BTreeMap<String, String>, Option<String>) {
    // ARCH_UI_012: this ad-hoc file should move into the Prefs store once it exists.
    let Some(p) = ticad_platform::config_dir().map(|b| b.join("ticad").join("paths.toml")) else {
        return (BTreeMap::new(), None);
    };
    match read_user_vars(&p) {
        Ok(v) => (v, None),
        Err(e) => (BTreeMap::new(), Some(e.to_string())),
    }
}

/// Where footprints are looked up, in order.
pub struct FootprintLibs {
    dirs: Vec<PathBuf>,
    tables: Vec<(String, PathBuf)>,
    /// Path variables used by a library table entry but defined nowhere.
    undefined: Vec<String>,
    /// Path variables used by a library table entry that refer to themselves.
    cyclic: Vec<String>,
    /// Why the user configuration could not be read, if it could not.
    user_error: Option<String>,
}

impl FootprintLibs {
    /// Libraries for a board, with the user's path variables read from the user configuration.
    pub fn new(extra: &[PathBuf], board: Option<&Path>) -> FootprintLibs {
        let (user, user_error) = user_vars();
        Self::build(extra, board, user, user_error)
    }

    /// As `new`, with the user's `[paths]` given by the caller.
    pub fn with_user_vars(extra: &[PathBuf], board: Option<&Path>, user: BTreeMap<String, String>) -> FootprintLibs {
        Self::build(extra, board, user, None)
    }

    fn build(extra: &[PathBuf], board: Option<&Path>, user: BTreeMap<String, String>, user_error: Option<String>) -> FootprintLibs {
        let board_dir = board
            .and_then(|b| std::fs::canonicalize(b).ok())
            .and_then(|b| b.parent().map(Path::to_path_buf));
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        if let Some(d) = &board_dir {
            dirs.push(d.clone());
        }
        // Path variables (REQ_UI_223): the design's own, then the user's configuration.
        let project = board
            .and_then(|b| Project::open_lenient(b).ok())
            .map(|p| vars_from_table(p.config()))
            .unwrap_or_default();
        let vars = PathVars::new(board_dir.clone().unwrap_or_default(), project, user);
        let mut problems = Vec::new();
        let mut tables = Vec::new();
        if let Some(d) = &board_dir {
            tables.extend(lib_table(&d.join("fp-lib-table"), &vars, &mut problems));
        }
        // The newest KiCad configuration's global table.
        if let Some(base) = ticad_platform::config_dir() {
            let cfg = base.join("kicad");
            let mut vers: Vec<PathBuf> = std::fs::read_dir(&cfg)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.join("fp-lib-table").exists())
                .collect();
            vers.sort_by(|a, b| {
                let v = |p: &PathBuf| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>())
                        .unwrap_or_default()
                };
                v(b).cmp(&v(a))
            });
            if let Some(v) = vers.first() {
                tables.extend(lib_table(&v.join("fp-lib-table"), &vars, &mut problems));
            }
        }
        let mut undefined = BTreeSet::new();
        let mut cyclic = BTreeSet::new();
        for p in problems {
            match p {
                PathVarError::Undefined { name, .. } => undefined.insert(name),
                PathVarError::Cycle { name, .. } => cyclic.insert(name),
            };
        }
        FootprintLibs {
            dirs,
            tables,
            undefined: undefined.into_iter().collect(),
            cyclic: cyclic.into_iter().collect(),
            user_error,
        }
    }

    /// Text saying why library entries were left out: undefined or cyclic path variables, and
    /// an unreadable user configuration. Empty when there is nothing to say.
    pub fn undefined_note(&self) -> String {
        let mut parts = Vec::new();
        if !self.undefined.is_empty() {
            let names: Vec<String> = self.undefined.iter().map(|n| format!("${{{n}}}")).collect();
            parts.push(format!("undefined path variables {}", names.join(", ")));
        }
        if !self.cyclic.is_empty() {
            let names: Vec<String> = self.cyclic.iter().map(|n| format!("${{{n}}}")).collect();
            parts.push(format!("path variables refer to themselves {}", names.join(", ")));
        }
        if let Some(e) = &self.user_error {
            parts.push(format!("user path variables not read: {e}"));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("; {}", parts.join("; "))
        }
    }

    /// Find "Lib:Name" as a `.kicad_mod` file; on failure, the places searched.
    pub fn find(&self, lib_id: &str) -> Result<PathBuf, Vec<PathBuf>> {
        let (lib, name) = LibId::split(lib_id);
        let file = format!("{name}.kicad_mod");
        let mut tried = Vec::new();
        let mut cands: Vec<PathBuf> = Vec::new();
        for d in &self.dirs {
            if !lib.is_empty() {
                cands.push(d.join(format!("{lib}.pretty")).join(&file));
            }
            let stem = d.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if d.extension().is_some_and(|e| e == "pretty") && (lib.is_empty() || stem == lib) {
                cands.push(d.join(&file));
            }
            cands.push(d.join(&file));
        }
        for (n, dir) in &self.tables {
            if n == lib {
                cands.push(dir.join(&file));
            }
        }
        if !lib.is_empty() {
            cands.push(ticad_platform::kicad_footprint_dir().join(format!("{lib}.pretty")).join(&file));
        }
        for c in cands {
            if c.is_file() {
                return Ok(c);
            }
            if !tried.contains(&c) {
                tried.push(c);
            }
        }
        Err(tried)
    }
}
