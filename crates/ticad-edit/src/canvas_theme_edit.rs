//! User colour theme management (`theme.new`, `theme.set`, `theme.delete`, `theme.import`,
//! `theme.export`) and persistence in the user configuration directory.

use crate::appearance::Color;
use crate::canvas_theme::CanvasTheme;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::LayerId;

const VALID_NAME_HELP: &str =
    "Theme name must be non-empty and contain only ASCII letters, digits, '-' or '_'.";

fn validate_theme_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("invalid theme name '{name}': {VALID_NAME_HELP}"));
    }
    Ok(())
}

fn is_builtin(name: &str) -> bool {
    CanvasTheme::builtin(name).is_some()
}

/// Target item within a [`CanvasTheme`] for `theme.set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeItem {
    Background,
    DefaultLayer,
    Grid,
    Cursor,
    Selection,
    Highlight,
    Hover,
    DrcError,
    DrcWarning,
    DrcInfo,
    Agent,
    Ratsnest,
    Origin,
    PlatedHoles,
    NonPlatedHoles,
    WireBonds,
    Layer(LayerId),
}

impl ThemeItem {
    /// Parse a layer name (e.g. `F.Cu`) or system item name.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let norm = trimmed.to_ascii_lowercase().replace(['-', ' '], "_");
        match norm.as_str() {
            "background" | "bg" => Ok(Self::Background),
            "default_layer" => Ok(Self::DefaultLayer),
            "grid" => Ok(Self::Grid),
            "cursor" => Ok(Self::Cursor),
            "selection" | "select" => Ok(Self::Selection),
            "highlight" => Ok(Self::Highlight),
            "hover" => Ok(Self::Hover),
            "drc" | "drc_marker" | "drc_markers" | "error" | "drc_error" => Ok(Self::DrcError),
            "warning" | "drc_warning" => Ok(Self::DrcWarning),
            "info" | "drc_info" => Ok(Self::DrcInfo),
            "agent" => Ok(Self::Agent),
            "ratsnest" => Ok(Self::Ratsnest),
            "origin" => Ok(Self::Origin),
            "plated_holes" => Ok(Self::PlatedHoles),
            "non_plated_holes" => Ok(Self::NonPlatedHoles),
            "wire_bonds" | "wire_bond" => Ok(Self::WireBonds),
            _ => LayerId::from_name(trimmed)
                .map(Self::Layer)
                .ok_or_else(|| format!("unknown theme item '{raw}'")),
        }
    }

    /// Apply `color` to this item in `theme`.
    pub fn apply(self, theme: &mut CanvasTheme, color: Color) {
        match self {
            Self::Background => theme.background = color,
            Self::DefaultLayer => theme.default_layer = color,
            Self::Grid => theme.overlay.grid = color,
            Self::Cursor => theme.overlay.cursor = color,
            Self::Selection => theme.overlay.selection = color,
            Self::Highlight => theme.overlay.highlight = color,
            Self::Hover => theme.overlay.hover = color,
            Self::DrcError => theme.overlay.error = color,
            Self::DrcWarning => theme.overlay.warning = color,
            Self::DrcInfo => theme.overlay.info = color,
            Self::Agent => theme.overlay.agent = color,
            Self::Ratsnest => theme.overlay.ratsnest = color,
            Self::Origin => theme.system.origin = color,
            Self::PlatedHoles => theme.system.plated_holes = color,
            Self::NonPlatedHoles => theme.system.non_plated_holes = color,
            Self::WireBonds => theme.system.wire_bonds = color,
            Self::Layer(layer) => theme.set_layer_color(layer, color),
        }
    }
}

/// Store for user-defined canvas colour themes, optionally backed by a directory on disk.
#[derive(Clone, Debug, Default)]
pub struct ThemeStore {
    dir: Option<PathBuf>,
    themes: BTreeMap<String, CanvasTheme>,
}

impl ThemeStore {
    /// Default user themes directory (`<config_dir>/ticad/themes`).
    pub fn default_themes_dir() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad").join("themes"))
    }

    /// Create an in-memory theme store (used in tests and deterministic registries).
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a theme store backed by `dir`, loading any existing `*.toml` themes.
    pub fn with_dir(dir: PathBuf) -> Result<Self, String> {
        let mut store = Self::new();
        store.attach(dir)?;
        Ok(store)
    }

    /// Attach a directory on disk and load any existing `*.toml` themes from it.
    pub fn attach(&mut self, dir: PathBuf) -> Result<(), String> {
        if dir.exists() {
            let entries = std::fs::read_dir(&dir)
                .map_err(|e| format!("read theme directory '{}': {e}", dir.display()))?;
            for entry in entries {
                let path = entry
                    .map_err(|e| format!("read theme directory entry: {e}"))?
                    .path();
                if path.extension().and_then(|e| e.to_str()) == Some("toml") && path.is_file() {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("read theme '{}': {e}", path.display()))?;
                    let mut theme = CanvasTheme::from_toml_str(&text)
                        .map_err(|e| format!("parse theme '{}': {e}", path.display()))?;
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                        && theme.name.is_empty()
                    {
                        theme.name = stem.to_owned();
                    }
                    if !is_builtin(&theme.name) && validate_theme_name(&theme.name).is_ok() {
                        self.themes.insert(theme.name.clone(), theme);
                    }
                }
            }
        }
        self.dir = Some(dir);
        Ok(())
    }

    /// Look up a theme by name, checking built-in themes first and then user themes.
    pub fn resolve(&self, name: &str) -> Option<CanvasTheme> {
        CanvasTheme::builtin(name).or_else(|| self.themes.get(name).cloned())
    }

    /// Look up a user-defined theme by name.
    pub fn get(&self, name: &str) -> Option<CanvasTheme> {
        self.themes.get(name).cloned()
    }

    /// All available theme names (built-in followed by user themes).
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = CanvasTheme::builtin_names()
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        out.extend(self.themes.keys().cloned());
        out
    }

    fn theme_path(&self, name: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(format!("{name}.toml")))
    }

    fn persist_theme(&self, theme: &CanvasTheme) -> Result<(), String> {
        let Some(path) = self.theme_path(&theme.name) else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create theme directory '{}': {e}", parent.display()))?;
        }
        let text = theme
            .to_toml_string()
            .map_err(|e| format!("serialise theme '{}': {e}", theme.name))?;
        std::fs::write(&path, text)
            .map_err(|e| format!("write theme '{}': {e}", path.display()))
    }

    /// Create a new user theme `name` copied from `from`.
    pub fn create(&mut self, name: &str, from: &str) -> Result<CanvasTheme, String> {
        validate_theme_name(name)?;
        if is_builtin(name) {
            return Err(format!("cannot overwrite built-in theme '{name}'"));
        }
        if self.themes.contains_key(name) {
            return Err(format!("theme '{name}' already exists"));
        }
        let mut theme = self
            .resolve(from)
            .ok_or_else(|| format!("unknown base theme '{from}'"))?;
        theme.name = name.to_owned();
        theme.title = name.to_owned();
        self.persist_theme(&theme)?;
        self.themes.insert(name.to_owned(), theme.clone());
        Ok(theme)
    }

    /// Set `item` in `name` to `color`. Editing a built-in theme writes to its single
    /// `<name>-custom` copy (creating it on first edit) and returns `(effective_name, created)`.
    pub fn set_item(
        &mut self,
        name: &str,
        item: &str,
        color: Color,
    ) -> Result<(String, bool), String> {
        let parsed = ThemeItem::parse(item)?;
        if let Some(builtin) = CanvasTheme::builtin(name) {
            let copy_name = format!("{name}-custom");
            let (mut copy, created) = if let Some(existing) = self.themes.get(&copy_name).cloned() {
                (existing, false)
            } else {
                let mut c = builtin;
                c.name = copy_name.clone();
                c.title = copy_name.clone();
                (c, true)
            };
            parsed.apply(&mut copy, color);
            self.persist_theme(&copy)?;
            self.themes.insert(copy_name.clone(), copy);
            return Ok((copy_name, created));
        }
        let mut theme = self
            .themes
            .get(name)
            .cloned()
            .ok_or_else(|| format!("unknown theme '{name}'"))?;
        parsed.apply(&mut theme, color);
        self.persist_theme(&theme)?;
        self.themes.insert(name.to_owned(), theme);
        Ok((name.to_owned(), false))
    }

    /// Delete a user-defined theme. Built-in themes are read-only and cannot be deleted.
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        if is_builtin(name) {
            return Err(format!("cannot delete built-in theme '{name}'"));
        }
        if self.themes.remove(name).is_none() {
            return Err(format!("unknown user theme '{name}'"));
        }
        if let Some(path) = self.theme_path(name)
            && path.exists()
        {
            std::fs::remove_file(&path)
                .map_err(|e| format!("remove theme '{}': {e}", path.display()))?;
        }
        Ok(())
    }

    /// Export a built-in or user theme to `path`.
    pub fn export_to_file(&self, name: &str, path: &Path) -> Result<(), String> {
        let theme = self
            .resolve(name)
            .ok_or_else(|| format!("unknown theme '{name}'"))?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create directory '{}': {e}", parent.display()))?;
        }
        let text = theme
            .to_toml_string()
            .map_err(|e| format!("serialise theme '{name}': {e}"))?;
        std::fs::write(path, text).map_err(|e| format!("write '{}': {e}", path.display()))
    }

    /// All user-defined themes in deterministic name order.
    pub fn user_themes(&self) -> Vec<CanvasTheme> {
        self.themes.values().cloned().collect()
    }

    /// Import a theme from a TOML string into the user theme store.
    pub fn import_from_str(
        &mut self,
        text: &str,
        name_override: Option<&str>,
    ) -> Result<CanvasTheme, String> {
        let mut theme = CanvasTheme::from_toml_str(text)
            .map_err(|e| format!("parse theme: {e}"))?;
        let target_name = match name_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(n) => n.to_owned(),
            None => theme.name.clone(),
        };
        validate_theme_name(&target_name)?;
        if is_builtin(&target_name) {
            return Err(format!("cannot overwrite built-in theme '{target_name}'"));
        }
        theme.name = target_name.clone();
        if theme.title.trim().is_empty() || name_override.is_some_and(|s| !s.trim().is_empty()) {
            theme.title = target_name.clone();
        }
        self.persist_theme(&theme)?;
        self.themes.insert(target_name, theme.clone());
        Ok(theme)
    }

    /// Import a theme from `path` into the user theme store.
    pub fn import_from_file(
        &mut self,
        path: &Path,
        name_override: Option<&str>,
    ) -> Result<CanvasTheme, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read '{}': {e}", path.display()))?;
        self.import_from_str(&text, name_override)
            .map_err(|e| format!("import theme '{}': {e}", path.display()))
    }
}

/// Shared handle to a [`ThemeStore`].
#[derive(Clone, Debug, Default)]
pub struct ThemeStoreHandle(Arc<Mutex<ThemeStore>>);

impl ThemeStoreHandle {
    /// Attach a directory on disk and load any existing `*.toml` themes from it.
    pub fn attach(&self, dir: PathBuf) -> Result<(), String> {
        self.0.lock().unwrap().attach(dir)
    }

    /// Resolve a built-in or user theme by name.
    pub fn resolve(&self, name: &str) -> Option<CanvasTheme> {
        self.0.lock().unwrap().resolve(name)
    }

    /// Look up a user-defined theme by name.
    pub fn get(&self, name: &str) -> Option<CanvasTheme> {
        self.0.lock().unwrap().get(name)
    }

    /// All available theme names.
    pub fn names(&self) -> Vec<String> {
        self.0.lock().unwrap().names()
    }

    /// Create a new user theme.
    pub fn create(&self, name: &str, from: &str) -> Result<CanvasTheme, String> {
        self.0.lock().unwrap().create(name, from)
    }

    /// Set a layer or system item colour in a theme.
    pub fn set_item(
        &self,
        name: &str,
        item: &str,
        color: Color,
    ) -> Result<(String, bool), String> {
        self.0.lock().unwrap().set_item(name, item, color)
    }

    /// Delete a user-defined theme.
    pub fn delete(&self, name: &str) -> Result<(), String> {
        self.0.lock().unwrap().delete(name)
    }

    /// Export a theme to a TOML file.
    pub fn export_to_file(&self, name: &str, path: &Path) -> Result<(), String> {
        self.0.lock().unwrap().export_to_file(name, path)
    }

    /// Import a theme from a TOML file.
    pub fn import_from_file(
        &self,
        path: &Path,
        name_override: Option<&str>,
    ) -> Result<CanvasTheme, String> {
        self.0
            .lock()
            .unwrap()
            .import_from_file(path, name_override)
    }

    /// All user-defined themes in deterministic name order.
    pub fn user_themes(&self) -> Vec<CanvasTheme> {
        self.0.lock().unwrap().user_themes()
    }

    /// Import a theme from a TOML string into the user theme store.
    pub fn import_from_str(
        &self,
        text: &str,
        name_override: Option<&str>,
    ) -> Result<CanvasTheme, String> {
        self.0
            .lock()
            .unwrap()
            .import_from_str(text, name_override)
    }
}

/// Register `theme.new`, `theme.set`, `theme.delete`, `theme.import` and `theme.export`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let store = r.theme_store();
    let appearance = r.appearance();

    // theme.new
    let mut new_cmd = CommandSpec::new("theme.new", "New Colour Theme");
    new_cmd.description = "Create a new user colour theme copied from an existing theme.".into();
    new_cmd.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "new".into(),
        "create".into(),
        "preset".into(),
    ];
    new_cmd.menu = Some("View/Theme/New Theme…".into());
    new_cmd.example = Some("theme.new my-dark standard-dark".into());
    new_cmd.read_only = true;
    new_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name for the new user colour theme."),
        ParamSpec::optional("from", ParamType::Text, Value::Text("standard-dark".into()))
            .doc("Base theme to copy from (defaults to standard-dark)."),
    ];
    let s_new = store.clone();
    r.register(
        new_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let from = p
                .str("from")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("standard-dark");
            match s_new.create(name, from) {
                Ok(_) => Reply::text(format!("created theme {name} from {from}")),
                Err(e) => Reply::error(format!("theme.new: {e}")),
            }
        }),
    )?;

    // theme.set
    let mut set_cmd = CommandSpec::new("theme.set", "Set Theme Item Colour");
    set_cmd.description = "Set the colour of a layer or system item in a colour theme.".into();
    set_cmd.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "set".into(),
        "layer".into(),
        "system".into(),
    ];
    set_cmd.menu = Some("View/Theme/Set Colour…".into());
    // UIG-027: command example string, not a UI colour literal.
    set_cmd.example = Some(r##"theme.set standard-dark background "#101820""##.into());
    set_cmd.read_only = true;
    set_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Theme name (editing a built-in theme creates a copy)."),
        ParamSpec::required("item", ParamType::Text).doc(
            "Layer name (e.g. F.Cu) or system item (background, grid, cursor, selection, highlight, drc_markers, ratsnest, origin).",
        ),
        ParamSpec::required("colour", ParamType::Text).doc("Hex colour (#RRGGBB or #RRGGBBAA)."),
    ];
    let s_set = store.clone();
    let app_set = appearance.clone();
    r.register(
        set_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let item = p.str("item").unwrap_or_default().trim();
            let colour_raw = p.str("colour").unwrap_or_default().trim();
            let color = match Color::from_hex(colour_raw) {
                Ok(c) => c,
                Err(e) => return Reply::error(format!("theme.set: {e}")),
            };
            match s_set.set_item(name, item, color) {
                Ok((effective, created)) => {
                    if effective != name && app_set.theme_name() == name {
                        app_set.set_theme_name(&effective);
                    }
                    if created {
                        Reply::text(format!(
                            "copied {name} to {effective} and set {item} to {}",
                            color.to_hex()
                        ))
                    } else {
                        Reply::text(format!("set {effective} {item} to {}", color.to_hex()))
                    }
                }
                Err(e) => Reply::error(format!("theme.set: {e}")),
            }
        }),
    )?;

    // theme.delete
    let mut del_cmd = CommandSpec::new("theme.delete", "Delete Colour Theme");
    del_cmd.description = "Delete a user-defined colour theme.".into();
    del_cmd.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "delete".into(),
        "remove".into(),
    ];
    del_cmd.menu = Some("View/Theme/Delete Theme…".into());
    del_cmd.example = Some("theme.delete my-dark".into());
    del_cmd.read_only = true;
    del_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name of the user colour theme to delete."),
    ];
    let s_del = store.clone();
    let app_del = appearance;
    r.register(
        del_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            match s_del.delete(name) {
                Ok(()) => {
                    if app_del.theme_name() == name {
                        app_del.set_theme_name("standard-dark");
                    }
                    Reply::text(format!("deleted theme {name}"))
                }
                Err(e) => Reply::error(format!("theme.delete: {e}")),
            }
        }),
    )?;

    // theme.export
    let mut exp_cmd = CommandSpec::new("theme.export", "Export Colour Theme");
    exp_cmd.description = "Export a colour theme to a TOML file.".into();
    exp_cmd.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "export".into(),
        "save".into(),
        "file".into(),
    ];
    exp_cmd.menu = Some("View/Theme/Export Theme…".into());
    exp_cmd.example = Some("theme.export standard-dark theme.toml".into());
    exp_cmd.read_only = true;
    exp_cmd.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name of the colour theme to export."),
        ParamSpec::required("file", ParamType::Text).doc("Destination TOML file path."),
    ];
    let s_exp = store.clone();
    r.register(
        exp_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("theme.export: file path must not be empty");
            }
            match s_exp.export_to_file(name, Path::new(file)) {
                Ok(()) => Reply::text(format!("exported theme {name} to {file}")),
                Err(e) => Reply::error(format!("theme.export: {e}")),
            }
        }),
    )?;

    // theme.import
    let mut imp_cmd = CommandSpec::new("theme.import", "Import Colour Theme");
    imp_cmd.description = "Import a colour theme from a TOML file.".into();
    imp_cmd.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "import".into(),
        "load".into(),
        "file".into(),
    ];
    imp_cmd.menu = Some("View/Theme/Import Theme…".into());
    imp_cmd.example = Some("theme.import theme.toml".into());
    imp_cmd.read_only = true;
    imp_cmd.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the theme TOML file to import."),
        ParamSpec::optional("name", ParamType::Text, Value::Text(String::new()))
            .doc("Optional override name for the imported theme."),
    ];
    r.register(
        imp_cmd,
        Box::new(move |_: &mut Engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("theme.import: file path must not be empty");
            }
            let override_name = p.str("name");
            match store.import_from_file(Path::new(file), override_name) {
                Ok(theme) => Reply::text(format!("imported theme {}", theme.name)),
                Err(e) => Reply::error(format!("theme.import: {e}")),
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_item_parses_all_system_items_and_layers() {
        for item in [
            "background",
            "grid",
            "cursor",
            "selection",
            "highlight",
            "drc_markers",
            "ratsnest",
            "origin",
            "F.Cu",
            "In1.Cu",
            "Edge.Cuts",
        ] {
            assert!(ThemeItem::parse(item).is_ok(), "failed to parse {item}");
        }
        assert!(ThemeItem::parse("no_such_item").is_err());
    }

    #[test]
    fn invalid_theme_names_are_rejected() {
        let mut store = ThemeStore::new();
        assert!(store.create("", "standard-dark").is_err());
        assert!(store.create("../bad", "standard-dark").is_err());
        assert!(store.create("standard-dark", "standard-dark").is_err());
    }
}
