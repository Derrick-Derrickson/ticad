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

/// A design's project files. Each file keeps its original text; it is rewritten from the
/// parsed document only when it was changed, so an untouched project is written back byte
/// for byte. Keys ticad does not know stay in the document, verbatim and in original order.
#[derive(Debug)]
pub struct Project {
    /// Path stem: `<dir>/<name>`; the files are `<stem>.kicad_pro` and so on.
    stem: PathBuf,
    pro: Value,
    pro_text: Option<String>,
    pro_dirty: bool,
    /// Custom rules text (`.kicad_dru`), if any.
    pub rules_text: Option<String>,
    config: toml::Table,
    config_text: Option<String>,
    config_dirty: bool,
}

fn read_opt(p: &Path) -> Result<Option<String>, ProjectError> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ProjectError::Io(p.to_owned(), e)),
    }
}

impl Project {
    /// Open the project of a board file (`x.kicad_pcb`, `x.kicad_pro`) or of a directory
    /// holding one. Missing files are empty; they are created by [`Project::write`] if set.
    pub fn open(dir_or_board: impl AsRef<Path>) -> Result<Project, ProjectError> {
        let p = dir_or_board.as_ref();
        let stem = if p.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(p)
                .map_err(|e| ProjectError::Io(p.to_owned(), e))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|f| matches!(f.extension().and_then(|e| e.to_str()), Some("kicad_pro" | "kicad_pcb")))
                .collect();
            // Prefer a project file, then a board; ties by name.
            found.sort_by_key(|f| (f.extension().map(|e| e != "kicad_pro"), f.clone()));
            found.first().ok_or_else(|| ProjectError::NoBoard(p.to_owned()))?.with_extension("")
        } else {
            p.with_extension("")
        };
        let pro_path = stem.with_extension("kicad_pro");
        let pro_text = read_opt(&pro_path)?;
        let pro = match &pro_text {
            Some(t) => serde_json::from_str(t).map_err(|e| ProjectError::Json(pro_path.clone(), e.to_string()))?,
            None => Value::Object(Default::default()),
        };
        let rules_text = read_opt(&stem.with_extension("kicad_dru"))?;
        let cfg_path = Self::config_path_of(&stem);
        let config_text = read_opt(&cfg_path)?;
        let config = match &config_text {
            Some(t) => t.parse::<toml::Table>().map_err(|e| ProjectError::Toml(cfg_path.clone(), e.to_string()))?,
            None => toml::Table::new(),
        };
        Ok(Project { stem, pro, pro_text, pro_dirty: false, rules_text, config, config_text, config_dirty: false })
    }

    fn config_path_of(stem: &Path) -> PathBuf {
        stem.parent().map_or_else(|| PathBuf::from("ticad.toml"), |d| d.join("ticad.toml"))
    }

    pub fn pro_path(&self) -> PathBuf {
        self.stem.with_extension("kicad_pro")
    }
    pub fn rules_path(&self) -> PathBuf {
        self.stem.with_extension("kicad_dru")
    }
    pub fn config_path(&self) -> PathBuf {
        Self::config_path_of(&self.stem)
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

    /// The exact text `.kicad_pro` is written as: the original when unchanged, otherwise
    /// two-space indented JSON in document key order with a final newline (KiCad's layout).
    pub fn pro_text(&self) -> String {
        match (&self.pro_text, self.pro_dirty) {
            (Some(t), false) => t.clone(),
            _ => {
                let mut s = serde_json::to_string_pretty(&self.pro).unwrap_or_default();
                s.push('\n');
                s
            }
        }
    }
    /// The exact text `ticad.toml` is written as.
    pub fn config_text(&self) -> String {
        match (&self.config_text, self.config_dirty) {
            (Some(t), false) => t.clone(),
            _ => toml::to_string(&self.config).unwrap_or_default(),
        }
    }

    /// Write the files that exist or were changed. Untouched files get their original bytes.
    pub fn write(&mut self) -> Result<(), ProjectError> {
        let put = |p: PathBuf, s: &str| std::fs::write(&p, s).map_err(|e| ProjectError::Io(p, e));
        if self.pro_text.is_some() || self.pro_dirty {
            let t = self.pro_text();
            put(self.pro_path(), &t)?;
            self.pro_text = Some(t);
            self.pro_dirty = false;
        }
        if let Some(t) = &self.rules_text {
            put(self.rules_path(), t)?;
        }
        if self.config_text.is_some() || self.config_dirty {
            let t = self.config_text();
            put(self.config_path(), &t)?;
            self.config_text = Some(t);
            self.config_dirty = false;
        }
        Ok(())
    }
}
