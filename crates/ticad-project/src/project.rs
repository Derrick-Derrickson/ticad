//! Reading and writing the project files of a design.

use crate::settings::{Settings, grid_choices, settings_from_json};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum ProjectError {
    Io(PathBuf, std::io::Error),
    Json(PathBuf, String),
    Toml(PathBuf, String),
    NoBoard(PathBuf),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ProjectError::Json(p, e) | ProjectError::Toml(p, e) => write!(f, "{}: {e}", p.display()),
            ProjectError::NoBoard(p) => write!(f, "{}: no .kicad_pcb or .kicad_pro found", p.display()),
        }
    }
}
impl std::error::Error for ProjectError {}

/// Extensions of KiCad files that name a design; stripped to get the design name.
const DESIGN_EXTS: [&str; 4] = ["kicad_pcb", "kicad_pro", "kicad_dru", "kicad_sch"];

/// A design's project files. Each file keeps its original text; it is rewritten from the
/// parsed document only when it was changed, so an untouched project is never written at
/// all (no new mtime). Keys ticad does not know stay in the document, verbatim and in
/// original order.
///
/// Limitations once a document is changed and rewritten: numbers are printed by
/// serde_json's formatter (`2.50` becomes `2.5`, and exponent forms such as `1e-5` differ
/// from KiCad's `1e-05`), and `ticad.toml` loses its comments and layout. KiCad reads both
/// forms; untouched files are unaffected.
#[derive(Debug)]
pub struct Project {
    /// Directory holding the files.
    dir: PathBuf,
    /// Design name: the board's file name without its KiCad extension. It may contain dots
    /// (`amp-v1.2`), so sibling paths append an extension to it rather than replace one.
    name: String,
    pro: Value,
    pro_text: Option<String>,
    pro_dirty: bool,
    rules_text: Option<String>,
    rules_dirty: bool,
    config: toml::Table,
    config_text: Option<String>,
    config_dirty: bool,
    problems: Vec<ProjectError>,
}

fn read_opt(p: &Path) -> Result<Option<String>, ProjectError> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ProjectError::Io(p.to_owned(), e)),
    }
}

/// Write `text` to `path` through a temporary file in the same directory and a rename, so a
/// power loss or crash leaves the old file or the new one, never a truncated or empty file.
///
/// Power-loss durability rests on strict fsync ordering:
/// 1. Write all bytes to a sibling temporary file in the same directory.
/// 2. `sync_all` the temporary file so its data blocks and inode metadata (size, extents) are on
///    stable storage *before* the target directory entry can point to it. A power cut before this
///    step leaves the original `path` untouched and an orphaned temp file.
/// 3. `rename(&tmp, path)` atomically updates the directory entry. A power cut before the
///    directory sync either keeps the old `path` or exposes the already-synced new file.
/// 4. `ticad_platform::sync_dir(parent)` flushes the directory entry so the new file name is
///    durable on disk before returning.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), ProjectError> {
    write_atomic_bytes(path, text.as_bytes())
}

/// [`write_atomic`] for data that is not text.
pub(crate) fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), ProjectError> {
    let io = |e| ProjectError::Io(path.to_owned(), e);
    let mut tmp = path.as_os_str().to_owned();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    tmp.push(format!(".tmp{}-{}", std::process::id(), SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let tmp = PathBuf::from(tmp);
    let res = (|| {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        ticad_platform::sync_dir(parent)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res.map_err(io)
}

impl Project {
    /// Open the project of a board file (`x.kicad_pcb`, `x.kicad_pro`) or of a directory
    /// holding one. Missing files are empty; they are created by [`Project::write`] if set.
    pub fn open(dir_or_board: impl AsRef<Path>) -> Result<Project, ProjectError> {
        let mut pr = Project::open_lenient(dir_or_board)?;
        if pr.problems.is_empty() { Ok(pr) } else { Err(pr.problems.remove(0)) }
    }

    /// Like [`Project::open`], but the three files fail independently: a file that cannot
    /// be read or parsed is left empty and its error is kept in [`Project::problems`], so
    /// the other files still load. Only a missing board or directory is an error here.
    pub fn open_lenient(dir_or_board: impl AsRef<Path>) -> Result<Project, ProjectError> {
        let p = dir_or_board.as_ref();
        let file: PathBuf = if p.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(p)
                .map_err(|e| ProjectError::Io(p.to_owned(), e))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|f| matches!(f.extension().and_then(|e| e.to_str()), Some("kicad_pro" | "kicad_pcb")))
                .collect();
            // Prefer a project file, then a board; ties by name.
            found.sort_by_key(|f| (f.extension().map(|e| e != "kicad_pro"), f.clone()));
            found.into_iter().next().ok_or_else(|| ProjectError::NoBoard(p.to_owned()))?
        } else {
            p.to_owned()
        };
        let dir = match file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_owned(),
            _ => PathBuf::from("."),
        };
        let full = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = DESIGN_EXTS
            .iter()
            .find_map(|e| full.strip_suffix(&format!(".{e}")))
            .unwrap_or(&full)
            .to_owned();
        let mut pr = Project {
            dir,
            name,
            pro: Value::Object(Default::default()),
            pro_text: None,
            pro_dirty: false,
            rules_text: None,
            rules_dirty: false,
            config: toml::Table::new(),
            config_text: None,
            config_dirty: false,
            problems: Vec::new(),
        };
        let pro_path = pr.pro_path();
        match read_opt(&pro_path) {
            Ok(Some(t)) => match serde_json::from_str(&t) {
                Ok(v) => {
                    pr.pro = v;
                    pr.pro_text = Some(t);
                }
                Err(e) => pr.problems.push(ProjectError::Json(pro_path, e.to_string())),
            },
            Ok(None) => {}
            Err(e) => pr.problems.push(e),
        }
        match read_opt(&pr.rules_path()) {
            Ok(t) => pr.rules_text = t,
            Err(e) => pr.problems.push(e),
        }
        let cfg_path = pr.config_path();
        match read_opt(&cfg_path) {
            Ok(Some(t)) => match t.parse::<toml::Table>() {
                Ok(v) => {
                    pr.config = v;
                    pr.config_text = Some(t);
                }
                Err(e) => pr.problems.push(ProjectError::Toml(cfg_path, e.to_string())),
            },
            Ok(None) => {}
            Err(e) => pr.problems.push(e),
        }
        Ok(pr)
    }

    /// Files that could not be read or parsed by [`Project::open_lenient`]; they are empty.
    pub fn problems(&self) -> &[ProjectError] {
        &self.problems
    }

    /// The files whose changes are held in memory until [`Project::write`].
    pub(crate) fn unsaved_files(&self) -> Vec<PathBuf> {
        [(self.pro_dirty, self.pro_path()), (self.rules_dirty, self.rules_path()), (self.config_dirty, self.config_path())]
            .into_iter()
            .filter_map(|(dirty, path)| dirty.then_some(path))
            .collect()
    }

    fn sibling(&self, ext: &str) -> PathBuf {
        self.dir.join(format!("{}.{ext}", self.name))
    }
    pub fn pro_path(&self) -> PathBuf {
        self.sibling("kicad_pro")
    }
    pub fn rules_path(&self) -> PathBuf {
        self.sibling("kicad_dru")
    }
    pub fn netlist_path(&self) -> PathBuf {
        self.sibling("ticad.net")
    }
    pub fn eco_log_path(&self) -> PathBuf {
        self.sibling("ticad.eco.log")
    }
    pub fn config_path(&self) -> PathBuf {
        self.dir.join("ticad.toml")
    }

    /// Read the last imported netlist stored with the project (`<name>.ticad.net`), if present.
    pub fn last_netlist(&self) -> Result<Option<String>, ProjectError> {
        read_opt(&self.netlist_path())
    }

    /// Store the last imported netlist text with the project (`<name>.ticad.net`), skipping the
    /// write if the file already holds identical text.
    pub fn save_last_netlist(&self, text: &str) -> Result<(), ProjectError> {
        let p = self.netlist_path();
        if let Ok(Some(existing)) = read_opt(&p)
            && existing == text
        {
            return Ok(());
        }
        write_atomic(&p, text)
    }

    /// Directory holding the design's files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
    /// Typed design settings read from `.kicad_pro`.
    pub fn settings(&self) -> Settings {
        settings_from_json(&self.pro)
    }
    /// Grid choices (mm) from `ticad.toml`.
    pub fn grids(&self) -> Vec<f64> {
        grid_choices(&self.config)
    }
    /// The whole `.kicad_pro` document, read only.
    pub fn pro(&self) -> &Value {
        &self.pro
    }
    /// The `.kicad_pro` document for editing; marks it changed.
    pub fn pro_mut(&mut self) -> &mut Value {
        self.pro_dirty = true;
        &mut self.pro
    }
    pub fn config(&self) -> &toml::Table {
        &self.config
    }
    /// The `ticad.toml` table for editing; marks it changed.
    pub fn config_mut(&mut self) -> &mut toml::Table {
        self.config_dirty = true;
        &mut self.config
    }
    /// Custom design rules text (`.kicad_dru`), if the file exists or was set.
    pub fn rules_text(&self) -> Option<&str> {
        self.rules_text.as_deref()
    }
    /// Replace `board.design_settings.clearance_pairs` with `pairs` (the object-pair table).
    /// Every other key of the document is kept; [`Project::write`] saves the change.
    pub fn set_clearance_pairs(&mut self, pairs: &[crate::settings::ClearancePairSetting]) {
        let list = Value::Array(pairs.iter().map(|p| p.to_json()).collect());
        let mut node = &mut self.pro;
        for key in ["board", "design_settings"] {
            if !node.get(key).is_some_and(Value::is_object) {
                node[key] = Value::Object(Default::default());
            }
            node = &mut node[key];
        }
        node["clearance_pairs"] = list;
        self.pro_dirty = true;
    }

    /// Replace the custom rules text; marks it changed.
    pub fn set_rules_text(&mut self, text: String) {
        self.rules_text = Some(text);
        self.rules_dirty = true;
    }

    /// The exact text `.kicad_pro` is written as: the original when unchanged, otherwise
    /// two-space indented JSON in document key order with a final newline (KiCad's layout).
    pub fn pro_text(&self) -> Result<String, ProjectError> {
        match (&self.pro_text, self.pro_dirty) {
            (Some(t), false) => Ok(t.clone()),
            _ => {
                let mut s = serde_json::to_string_pretty(&self.pro).map_err(|e| ProjectError::Json(self.pro_path(), e.to_string()))?;
                s.push('\n');
                Ok(s)
            }
        }
    }
    /// The exact text `ticad.toml` is written as.
    pub fn config_text(&self) -> Result<String, ProjectError> {
        match (&self.config_text, self.config_dirty) {
            (Some(t), false) => Ok(t.clone()),
            _ => toml::to_string(&self.config).map_err(|e| ProjectError::Toml(self.config_path(), e.to_string())),
        }
    }

    /// Write the files that were changed, each atomically. Files that were not changed are
    /// left alone, so their modification times stay put.
    pub fn write(&mut self) -> Result<(), ProjectError> {
        if self.pro_dirty {
            let t = self.pro_text()?;
            write_atomic(&self.pro_path(), &t)?;
            self.pro_text = Some(t);
            self.pro_dirty = false;
        }
        if self.rules_dirty {
            if let Some(t) = &self.rules_text {
                write_atomic(&self.rules_path(), t)?;
            }
            self.rules_dirty = false;
        }
        if self.config_dirty {
            let t = self.config_text()?;
            write_atomic(&self.config_path(), &t)?;
            self.config_text = Some(t);
            self.config_dirty = false;
        }
        Ok(())
    }
}
