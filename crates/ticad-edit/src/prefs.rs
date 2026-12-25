//! User preferences schema, TOML store, migrations, and commands (ARCH_UI_012, UIG-093).
//!
//! Preferences are user-level settings (display, editor, router defaults, etc.), distinct from
//! board/design settings (grids, net colours, design rules) which live in the board/project.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use ticad_engine::Reply;

/// Current schema version for newly created preference files.
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// Maximum number of preference changes kept on the undo stack.
pub const MAX_PREFS_UNDO_DEPTH: usize = 100;

const SCHEMA_VERSION_KEY: &str = "schema_version";

/// Errors produced by preference schema registration, lookup, parsing, or I/O.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefError {
    InvalidDefinition(String),
    DuplicatePath(String),
    UnknownPath(String),
    TypeMismatch { path: String, expected: String, got: String },
    InvalidValue { path: String, message: String },
    Toml(String),
    Io(String),
    Migration(String),
}

impl fmt::Display for PrefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrefError::InvalidDefinition(m) => write!(f, "invalid preference definition: {m}"),
            PrefError::DuplicatePath(p) => write!(f, "duplicate preference path '{p}'"),
            PrefError::UnknownPath(p) => write!(f, "unknown preference '{p}'"),
            PrefError::TypeMismatch { path, expected, got } => {
                write!(f, "preference '{path}' expects {expected}, got {got}")
            }
            PrefError::InvalidValue { path, message } => {
                write!(f, "invalid value for '{path}': {message}")
            }
            PrefError::Toml(m) => write!(f, "TOML error: {m}"),
            PrefError::Io(m) => write!(f, "I/O error: {m}"),
            PrefError::Migration(m) => write!(f, "migration error: {m}"),
        }
    }
}

impl std::error::Error for PrefError {}

/// Declared type of a preference setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefType {
    Bool,
    Int,
    Float,
    String,
    Enum(Vec<String>),
    StringList,
}

impl PrefType {
    pub fn name(&self) -> &'static str {
        match self {
            PrefType::Bool => "bool",
            PrefType::Int => "int",
            PrefType::Float => "float",
            PrefType::String => "string",
            PrefType::Enum(_) => "enum",
            PrefType::StringList => "list of strings",
        }
    }
}

/// Typed value of a preference setting.
#[derive(Clone, Debug, PartialEq)]
pub enum PrefValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    StringList(Vec<String>),
}

impl PrefValue {
    pub fn default_type(&self) -> PrefType {
        match self {
            PrefValue::Bool(_) => PrefType::Bool,
            PrefValue::Int(_) => PrefType::Int,
            PrefValue::Float(_) => PrefType::Float,
            PrefValue::String(_) => PrefType::String,
            PrefValue::StringList(_) => PrefType::StringList,
        }
    }

    pub fn type_name(&self) -> &'static str {
        self.default_type().name()
    }

    pub fn matches_type(&self, ty: &PrefType) -> bool {
        match (ty, self) {
            (PrefType::Bool, PrefValue::Bool(_)) => true,
            (PrefType::Int, PrefValue::Int(_)) => true,
            (PrefType::Float, PrefValue::Float(v)) => v.is_finite(),
            (PrefType::String, PrefValue::String(_)) => true,
            (PrefType::Enum(choices), PrefValue::String(s)) => choices.iter().any(|c| c == s),
            (PrefType::StringList, PrefValue::StringList(_)) => true,
            _ => false,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            PrefValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            PrefValue::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        match self {
            PrefValue::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            PrefValue::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_string_list(&self) -> Option<&[String]> {
        match self {
            PrefValue::StringList(v) => Some(v),
            _ => None,
        }
    }

    /// Format the value for command replies and UI display.
    pub fn format_display(&self) -> String {
        match self {
            PrefValue::Bool(b) => b.to_string(),
            PrefValue::Int(i) => i.to_string(),
            PrefValue::Float(f) => f.to_string(),
            PrefValue::String(s) => s.clone(),
            PrefValue::StringList(v) => v.join(","),
        }
    }

    /// Parse a string value according to `ty` (used by `prefs.set`).
    pub fn parse(path: &str, ty: &PrefType, text: &str) -> Result<PrefValue, PrefError> {
        let t = text.trim();
        match ty {
            PrefType::Bool => match t.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => Ok(PrefValue::Bool(true)),
                "false" | "no" | "off" | "0" => Ok(PrefValue::Bool(false)),
                _ => Err(PrefError::InvalidValue {
                    path: path.into(),
                    message: format!("expected boolean, got '{text}'"),
                }),
            },
            PrefType::Int => t.parse::<i64>().map(PrefValue::Int).map_err(|_| PrefError::InvalidValue {
                path: path.into(),
                message: format!("expected integer, got '{text}'"),
            }),
            PrefType::Float => {
                let v = t.parse::<f64>().map_err(|_| PrefError::InvalidValue {
                    path: path.into(),
                    message: format!("expected float, got '{text}'"),
                })?;
                if !v.is_finite() {
                    return Err(PrefError::InvalidValue {
                        path: path.into(),
                        message: "float must be finite".into(),
                    });
                }
                Ok(PrefValue::Float(v))
            }
            PrefType::String => Ok(PrefValue::String(text.to_string())),
            PrefType::Enum(choices) => {
                if choices.iter().any(|c| c == t) {
                    Ok(PrefValue::String(t.to_string()))
                } else {
                    Err(PrefError::InvalidValue {
                        path: path.into(),
                        message: format!("expected one of [{}], got '{t}'", choices.join(", ")),
                    })
                }
            }
            PrefType::StringList => {
                if t.is_empty() {
                    Ok(PrefValue::StringList(Vec::new()))
                } else {
                    Ok(PrefValue::StringList(
                        text.split(',').map(|s| s.trim().to_string()).collect(),
                    ))
                }
            }
        }
    }

    fn to_toml(&self) -> toml::Value {
        match self {
            PrefValue::Bool(b) => toml::Value::Boolean(*b),
            PrefValue::Int(i) => toml::Value::Integer(*i),
            PrefValue::Float(f) => toml::Value::Float(*f),
            PrefValue::String(s) => toml::Value::String(s.clone()),
            PrefValue::StringList(v) => {
                toml::Value::Array(v.iter().cloned().map(toml::Value::String).collect())
            }
        }
    }

    fn from_toml(path: &str, ty: &PrefType, v: &toml::Value) -> Result<PrefValue, PrefError> {
        match (ty, v) {
            (PrefType::Bool, toml::Value::Boolean(b)) => Ok(PrefValue::Bool(*b)),
            (PrefType::Int, toml::Value::Integer(i)) => Ok(PrefValue::Int(*i)),
            (PrefType::Float, toml::Value::Float(f)) if f.is_finite() => Ok(PrefValue::Float(*f)),
            (PrefType::Float, toml::Value::Integer(i)) => Ok(PrefValue::Float(*i as f64)),
            (PrefType::String, toml::Value::String(s)) => Ok(PrefValue::String(s.clone())),
            (PrefType::Enum(choices), toml::Value::String(s)) => {
                if choices.iter().any(|c| c == s) {
                    Ok(PrefValue::String(s.clone()))
                } else {
                    Err(PrefError::InvalidValue {
                        path: path.into(),
                        message: format!("expected one of [{}], got '{s}'", choices.join(", ")),
                    })
                }
            }
            (PrefType::StringList, toml::Value::Array(arr)) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    let s = item.as_str().ok_or_else(|| PrefError::TypeMismatch {
                        path: path.into(),
                        expected: ty.name().into(),
                        got: item.type_str().into(),
                    })?;
                    out.push(s.to_string());
                }
                Ok(PrefValue::StringList(out))
            }
            _ => Err(PrefError::TypeMismatch {
                path: path.into(),
                expected: ty.name().into(),
                got: v.type_str().into(),
            }),
        }
    }
}

/// Metadata and default value for a single preference setting.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingDef {
    pub path: String,
    pub ty: PrefType,
    pub default: PrefValue,
    pub title: String,
    pub description: String,
    pub page: String,
}

impl SettingDef {
    /// Create a setting definition. All of `path`, `page`, `title`, `description`, and `default`
    /// are mandatory and validated when registered in a `Schema`.
    pub fn new(
        path: impl Into<String>,
        page: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        default: PrefValue,
    ) -> Self {
        let ty = default.default_type();
        Self {
            path: path.into(),
            ty,
            default,
            title: title.into(),
            description: description.into(),
            page: page.into(),
        }
    }

    /// Override the inferred `PrefType` (for example, to restrict a string setting to `PrefType::Enum`).
    pub fn with_type(mut self, ty: PrefType) -> Self {
        self.ty = ty;
        self
    }
}

/// Migration step transforming a parsed TOML table from `from_version` to `from_version + 1`.
pub type MigrationFn = Arc<dyn Fn(&mut toml::Table) -> Result<(), PrefError> + Send + Sync>;

/// Registry of preference definitions and schema migrations.
#[derive(Clone)]
pub struct Schema {
    version: u32,
    settings: BTreeMap<String, SettingDef>,
    order: Vec<String>,
    migrations: BTreeMap<(u32, u32), MigrationFn>,
}

impl Default for Schema {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Schema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Schema")
            .field("version", &self.version)
            .field("settings", &self.settings)
            .finish()
    }
}

fn valid_path(path: &str) -> bool {
    if path.is_empty() || path == SCHEMA_VERSION_KEY {
        return false;
    }
    path.split('.').all(|seg| {
        !seg.is_empty()
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

impl Schema {
    pub fn new() -> Self {
        Self::with_version(CURRENT_SCHEMA_VERSION)
    }

    pub fn with_version(version: u32) -> Self {
        Self {
            version,
            settings: BTreeMap::new(),
            order: Vec::new(),
            migrations: BTreeMap::new(),
        }
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// Register a setting definition. Rejects missing title/description/page/path, invalid types,
    /// or duplicate paths.
    pub fn register(&mut self, def: SettingDef) -> Result<(), PrefError> {
        if !valid_path(&def.path) {
            return Err(PrefError::InvalidDefinition(format!(
                "invalid preference path '{}'",
                def.path
            )));
        }
        if def.page.trim().is_empty() {
            return Err(PrefError::InvalidDefinition(format!(
                "preference '{}' has an empty page",
                def.path
            )));
        }
        if def.title.trim().is_empty() {
            return Err(PrefError::InvalidDefinition(format!(
                "preference '{}' has an empty title",
                def.path
            )));
        }
        if def.description.trim().is_empty() {
            return Err(PrefError::InvalidDefinition(format!(
                "preference '{}' has an empty description",
                def.path
            )));
        }
        if let PrefType::Enum(choices) = &def.ty
            && choices.is_empty()
        {
            return Err(PrefError::InvalidDefinition(format!(
                "enum preference '{}' has no choices",
                def.path
            )));
        }
        if !def.default.matches_type(&def.ty) {
            return Err(PrefError::TypeMismatch {
                path: def.path.clone(),
                expected: def.ty.name().into(),
                got: def.default.type_name().into(),
            });
        }
        if self.settings.contains_key(&def.path) {
            return Err(PrefError::DuplicatePath(def.path));
        }
        let path = def.path.clone();
        self.settings.insert(path.clone(), def);
        self.order.push(path);
        Ok(())
    }

    /// Register a migration function from `from_version` to `to_version`.
    pub fn add_migration(&mut self, from_version: u32, to_version: u32, f: MigrationFn) {
        self.migrations.insert((from_version, to_version), f);
    }

    pub fn get(&self, path: &str) -> Option<&SettingDef> {
        self.settings.get(path)
    }

    pub fn iter(&self) -> impl Iterator<Item = &SettingDef> {
        self.order.iter().filter_map(|p| self.settings.get(p))
    }

    /// Unique page names in registration order.
    pub fn pages(&self) -> Vec<&str> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for def in self.iter() {
            if seen.insert(def.page.as_str()) {
                out.push(def.page.as_str());
            }
        }
        out
    }

    /// All settings belonging to `page` in registration order.
    pub fn page_settings(&self, page: &str) -> Vec<&SettingDef> {
        self.iter().filter(|d| d.page == page).collect()
    }

    /// Case-insensitive search across path, title, description, and page.
    pub fn search(&self, query: &str) -> Vec<&SettingDef> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.iter().collect();
        }
        self.iter()
            .filter(|d| {
                d.path.to_ascii_lowercase().contains(&q)
                    || d.title.to_ascii_lowercase().contains(&q)
                    || d.description.to_ascii_lowercase().contains(&q)
                    || d.page.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    fn migrate(&self, table: &mut toml::Table, from_version: u32) -> Result<(), PrefError> {
        let mut v = from_version;
        while v < self.version {
            let next = v + 1;
            let Some(m) = self.migrations.get(&(v, next)) else {
                return Err(PrefError::Migration(format!(
                    "missing migration from version {v} to {next}"
                )));
            };
            m(table)?;
            v = next;
        }
        Ok(())
    }
}

/// Emitted synchronously whenever a preference value changes.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefChanged {
    pub path: String,
    pub old: PrefValue,
    pub new: PrefValue,
}

/// Callback invoked immediately when a preference changes.
pub type PrefSubscriber = Arc<dyn Fn(&PrefChanged) + Send + Sync>;

type CollectedSet = (Option<PrefChanged>, Vec<(usize, PrefSubscriber)>);
type CollectedBatch = (Vec<PrefChanged>, Vec<(usize, PrefSubscriber)>);

/// In-memory preference store backed by a `Schema`, with TOML persistence and change subscribers.
#[derive(Clone)]
pub struct Prefs {
    schema: Schema,
    values: BTreeMap<String, PrefValue>,
    unknown: toml::Table,
    next_sub_id: usize,
    subscribers: Vec<(usize, PrefSubscriber)>,
    undo_stack: VecDeque<Vec<PrefChanged>>,
    redo_stack: Vec<Vec<PrefChanged>>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self::new(Schema::new())
    }
}

impl fmt::Debug for Prefs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prefs")
            .field("schema", &self.schema)
            .field("values", &self.values)
            .finish()
    }
}

fn remove_toml_path(table: &mut toml::Table, segments: &[&str]) -> Option<toml::Value> {
    let (&head, rest) = segments.split_first()?;
    if rest.is_empty() {
        return table.remove(head);
    }
    let child = table.get_mut(head)?.as_table_mut()?;
    let removed = remove_toml_path(child, rest);
    if child.is_empty() {
        table.remove(head);
    }
    removed
}

fn insert_toml_path(table: &mut toml::Table, segments: &[&str], value: toml::Value) {
    let Some((&head, rest)) = segments.split_first() else {
        return;
    };
    if rest.is_empty() {
        table.insert(head.to_string(), value);
        return;
    }
    let entry = table
        .entry(head.to_string())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    if !entry.is_table() {
        *entry = toml::Value::Table(toml::Table::new());
    }
    if let Some(sub) = entry.as_table_mut() {
        insert_toml_path(sub, rest, value);
    }
}

impl Prefs {
    pub fn new(schema: Schema) -> Self {
        let mut values = BTreeMap::new();
        for def in schema.iter() {
            values.insert(def.path.clone(), def.default.clone());
        }
        Self {
            schema,
            values,
            unknown: toml::Table::new(),
            next_sub_id: 1,
            subscribers: Vec::new(),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Standard per-user preferences file path in the XDG / platform config directory.
    pub fn default_path() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad").join("prefs.toml"))
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    /// Let a module register its settings into `Prefs`, populating defaults for newly added keys
    /// and extracting any matching values previously held in `unknown`.
    pub fn register_schema(&mut self, f: impl FnOnce(&mut Schema)) {
        f(&mut self.schema);
        for def in self.schema.iter() {
            if self.values.contains_key(&def.path) {
                continue;
            }
            let segs: Vec<&str> = def.path.split('.').collect();
            let val = if let Some(raw) = remove_toml_path(&mut self.unknown, &segs) {
                PrefValue::from_toml(&def.path, &def.ty, &raw).unwrap_or_else(|_| def.default.clone())
            } else {
                def.default.clone()
            };
            self.values.insert(def.path.clone(), val);
        }
    }

    fn push_undo(&mut self, batch: Vec<PrefChanged>) {
        if batch.is_empty() {
            return;
        }
        if self.undo_stack.len() >= MAX_PREFS_UNDO_DEPTH {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(batch);
        self.redo_stack.clear();
    }

    pub fn get(&self, path: &str) -> Option<&PrefValue> {
        self.values.get(path)
    }

    /// Set `path` to `value`, returning `Ok(true)` if the value changed.
    pub fn set(&mut self, path: &str, value: PrefValue) -> Result<bool, PrefError> {
        let (changed, subs) = self.set_collecting(path, value)?;
        if let Some(ev) = &changed {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(changed.is_some())
    }

    fn set_collecting(
        &mut self,
        path: &str,
        value: PrefValue,
    ) -> Result<CollectedSet, PrefError> {
        let def = self
            .schema
            .get(path)
            .ok_or_else(|| PrefError::UnknownPath(path.into()))?;
        if !value.matches_type(&def.ty) {
            return Err(PrefError::TypeMismatch {
                path: path.into(),
                expected: def.ty.name().into(),
                got: value.type_name().into(),
            });
        }
        let old = self
            .values
            .get(path)
            .cloned()
            .unwrap_or_else(|| def.default.clone());
        if old == value {
            return Ok((None, Vec::new()));
        }
        self.values.insert(path.into(), value.clone());
        let ev = PrefChanged {
            path: path.into(),
            old,
            new: value,
        };
        self.push_undo(vec![ev.clone()]);
        Ok((Some(ev), self.subscribers.clone()))
    }

    fn set_batch_collecting(
        &mut self,
        updates: &[(&str, PrefValue)],
    ) -> Result<CollectedBatch, PrefError> {
        let mut validated = Vec::with_capacity(updates.len());
        for (path, value) in updates {
            let def = self
                .schema
                .get(path)
                .ok_or_else(|| PrefError::UnknownPath((*path).into()))?;
            if !value.matches_type(&def.ty) {
                return Err(PrefError::TypeMismatch {
                    path: (*path).into(),
                    expected: def.ty.name().into(),
                    got: value.type_name().into(),
                });
            }
            validated.push((*path, value.clone(), def.default.clone()));
        }
        let mut events = Vec::new();
        for (path, value, default) in validated {
            let old = self.values.get(path).cloned().unwrap_or(default);
            if old != value {
                self.values.insert(path.into(), value.clone());
                events.push(PrefChanged {
                    path: path.into(),
                    old,
                    new: value,
                });
            }
        }
        if events.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.push_undo(events.clone());
        Ok((events, self.subscribers.clone()))
    }

    fn undo_collecting(&mut self) -> CollectedBatch {
        let Some(batch) = self.undo_stack.pop_back() else {
            return (Vec::new(), Vec::new());
        };
        let mut events = Vec::with_capacity(batch.len());
        for ch in batch.iter().rev() {
            self.values.insert(ch.path.clone(), ch.old.clone());
            events.push(PrefChanged {
                path: ch.path.clone(),
                old: ch.new.clone(),
                new: ch.old.clone(),
            });
        }
        self.redo_stack.push(batch);
        (events, self.subscribers.clone())
    }

    fn redo_collecting(&mut self) -> CollectedBatch {
        let Some(batch) = self.redo_stack.pop() else {
            return (Vec::new(), Vec::new());
        };
        let mut events = Vec::with_capacity(batch.len());
        for ch in &batch {
            self.values.insert(ch.path.clone(), ch.new.clone());
            events.push(ch.clone());
        }
        if self.undo_stack.len() >= MAX_PREFS_UNDO_DEPTH {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(batch);
        (events, self.subscribers.clone())
    }

    /// Parse `text` according to the schema type of `path` and set it.
    pub fn set_from_str(&mut self, path: &str, text: &str) -> Result<bool, PrefError> {
        let def = self
            .schema
            .get(path)
            .ok_or_else(|| PrefError::UnknownPath(path.into()))?;
        let val = PrefValue::parse(path, &def.ty, text)?;
        self.set(path, val)
    }

    /// Reset a single setting to its schema default.
    pub fn reset(&mut self, path: &str) -> Result<bool, PrefError> {
        let default = self
            .schema
            .get(path)
            .ok_or_else(|| PrefError::UnknownPath(path.into()))?
            .default
            .clone();
        self.set(path, default)
    }

    /// Reset all settings on `page` to their schema defaults; returns the count of changed settings.
    pub fn reset_page(&mut self, page: &str) -> Result<usize, PrefError> {
        let paths: Vec<(String, PrefValue)> = self
            .schema
            .page_settings(page)
            .into_iter()
            .map(|d| (d.path.clone(), d.default.clone()))
            .collect();
        if paths.is_empty() {
            return Err(PrefError::InvalidDefinition(format!("unknown page '{page}'")));
        }
        let refs: Vec<(&str, PrefValue)> =
            paths.iter().map(|(p, v)| (p.as_str(), v.clone())).collect();
        let (events, subs) = self.set_batch_collecting(&refs)?;
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(events.len())
    }

    /// Reset every registered setting to its schema default; returns the count of changed settings.
    pub fn reset_all(&mut self) -> usize {
        let paths: Vec<(String, PrefValue)> = self
            .schema
            .iter()
            .map(|d| (d.path.clone(), d.default.clone()))
            .collect();
        let refs: Vec<(&str, PrefValue)> =
            paths.iter().map(|(p, v)| (p.as_str(), v.clone())).collect();
        let Ok((events, subs)) = self.set_batch_collecting(&refs) else {
            return 0;
        };
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        events.len()
    }

    pub fn subscribe(&mut self, cb: PrefSubscriber) -> usize {
        let id = self.next_sub_id;
        self.next_sub_id += 1;
        self.subscribers.push((id, cb));
        id
    }

    pub fn unsubscribe(&mut self, id: usize) -> bool {
        let before = self.subscribers.len();
        self.subscribers.retain(|(sid, _)| *sid != id);
        self.subscribers.len() != before
    }

    /// Serialize the preferences (including schema version and preserved unknown keys) to TOML.
    pub fn to_toml_string(&self) -> Result<String, PrefError> {
        let mut root = self.unknown.clone();
        root.insert(
            SCHEMA_VERSION_KEY.into(),
            toml::Value::Integer(self.schema.version() as i64),
        );
        for def in self.schema.iter() {
            if let Some(val) = self.values.get(&def.path) {
                let segs: Vec<&str> = def.path.split('.').collect();
                insert_toml_path(&mut root, &segs, val.to_toml());
            }
        }
        toml::to_string_pretty(&root).map_err(|e| PrefError::Toml(e.to_string()))
    }

    /// Parse preferences from TOML, running schema migrations if needed and preserving unknown keys.
    pub fn from_toml_str(schema: Schema, s: &str) -> Result<Self, PrefError> {
        let mut table: toml::Table = toml::from_str(s).map_err(|e| PrefError::Toml(e.to_string()))?;
        let file_version = match table.remove(SCHEMA_VERSION_KEY) {
            None => schema.version(),
            Some(toml::Value::Integer(v)) if v >= 0 => v as u32,
            Some(other) => {
                return Err(PrefError::Toml(format!(
                    "{SCHEMA_VERSION_KEY} must be a non-negative integer, got {}",
                    other.type_str()
                )));
            }
        };

        if file_version > schema.version() {
            return Err(PrefError::Migration(format!(
                "preferences file has schema_version {file_version}, newer than supported version {}",
                schema.version()
            )));
        }
        if file_version < schema.version() {
            schema.migrate(&mut table, file_version)?;
        }

        let mut values = BTreeMap::new();
        for def in schema.iter() {
            let segs: Vec<&str> = def.path.split('.').collect();
            let val = match remove_toml_path(&mut table, &segs) {
                Some(raw) => match PrefValue::from_toml(&def.path, &def.ty, &raw) {
                    Ok(v) => v,
                    Err(_) => {
                        insert_toml_path(&mut table, &segs, raw);
                        def.default.clone()
                    }
                },
                None => def.default.clone(),
            };
            values.insert(def.path.clone(), val);
        }

        Ok(Self {
            schema,
            values,
            unknown: table,
            next_sub_id: 1,
            subscribers: Vec::new(),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
        })
    }

    /// Import preferences from a TOML string, accepting older or newer schema versions,
    /// stripping source-machine absolute paths, preserving unknown keys, and returning
    /// a report of imported, unknown, and skipped entries.
    pub fn import_toml_str(&mut self, s: &str) -> Result<PrefsImportReport, PrefError> {
        let (report, events, subs) = self.import_toml_collecting(s)?;
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(report)
    }

    fn import_toml_collecting(&mut self, s: &str) -> Result<CollectedImport, PrefError> {
        let mut table: toml::Table = toml::from_str(s).map_err(|e| PrefError::Toml(e.to_string()))?;
        let target_version = self.schema.version();
        let file_version = match table.remove(SCHEMA_VERSION_KEY) {
            None => target_version,
            Some(toml::Value::Integer(v)) if v >= 0 => v as u32,
            Some(other) => {
                return Err(PrefError::Toml(format!(
                    "{SCHEMA_VERSION_KEY} must be a non-negative integer, got {}",
                    other.type_str()
                )));
            }
        };

        let mut report = PrefsImportReport {
            source_version: file_version,
            target_version,
            ..Default::default()
        };

        if file_version < target_version
            && let Err(e) = self.schema.migrate(&mut table, file_version)
        {
            report.skipped.push(format!(
                "schema migration v{file_version} -> v{target_version}: {e}"
            ));
        }

        let paths_and_defs: Vec<(String, PrefType)> = self
            .schema
            .iter()
            .map(|d| (d.path.clone(), d.ty.clone()))
            .collect();

        let mut updates: Vec<(String, PrefValue)> = Vec::new();
        for (path, ty) in paths_and_defs {
            let segs: Vec<&str> = path.split('.').collect();
            let Some(raw) = remove_toml_path(&mut table, &segs) else {
                continue;
            };
            let parsed = match PrefValue::from_toml(&path, &ty, &raw) {
                Ok(v) => v,
                Err(e) => {
                    report.skipped.push(format!("{path}: {e}"));
                    continue;
                }
            };
            let sanitized = match parsed {
                PrefValue::String(st) if is_source_absolute_path(&st) => {
                    report.skipped.push(format!(
                        "{path}: skipped source-machine absolute path '{st}'"
                    ));
                    continue;
                }
                PrefValue::StringList(list) => {
                    let mut kept = Vec::with_capacity(list.len());
                    for item in list {
                        if is_source_absolute_path(&item) {
                            report.skipped.push(format!(
                                "{path}: skipped source-machine absolute path '{item}'"
                            ));
                        } else {
                            kept.push(item);
                        }
                    }
                    PrefValue::StringList(kept)
                }
                other => other,
            };
            updates.push((path, sanitized));
        }

        let refs: Vec<(&str, PrefValue)> =
            updates.iter().map(|(p, v)| (p.as_str(), v.clone())).collect();
        let (events, subs) = self.set_batch_collecting(&refs)?;
        report.imported = events.len();

        for (k, v) in table {
            if let Some(clean) = sanitize_toml_value(&k, v, &mut report.skipped) {
                self.unknown.insert(k, clean);
                report.unknown_kept += 1;
            }
        }

        Ok((report, events, subs))
    }

    /// Synchronously write preferences to `path` (creating parent directories if needed).
    pub fn save(&self, path: &Path) -> Result<(), PrefError> {
        let text = self.to_toml_string()?;
        write_atomic(path, &text)
    }

    /// Synchronously load preferences from `path`.
    pub fn load(schema: Schema, path: &Path) -> Result<Self, PrefError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| PrefError::Io(format!("read {}: {e}", path.display())))?;
        Self::from_toml_str(schema, &text)
    }

    /// Load preferences from `path`, or return defaults if the file does not exist.
    pub fn load_or_default(schema: Schema, path: &Path) -> Result<Self, PrefError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml_str(schema, &text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::new(schema)),
            Err(e) => Err(PrefError::Io(format!("read {}: {e}", path.display()))),
        }
    }
}

/// Summary returned by [`Prefs::import_toml_str`] / [`PrefsHandle::import_toml_str`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefsImportReport {
    pub imported: usize,
    pub unknown_kept: usize,
    pub skipped: Vec<String>,
    pub source_version: u32,
    pub target_version: u32,
}

type CollectedImport = (PrefsImportReport, Vec<PrefChanged>, Vec<(usize, PrefSubscriber)>);

/// Returns `true` if `s` looks like a Unix, UNC, or Windows drive absolute path.
pub fn is_source_absolute_path(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.starts_with('/') || trimmed.starts_with("\\\\") {
        return true;
    }
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn sanitize_toml_value(
    path: &str,
    val: toml::Value,
    skipped: &mut Vec<String>,
) -> Option<toml::Value> {
    match val {
        toml::Value::String(st) => {
            if is_source_absolute_path(&st) {
                skipped.push(format!("{path}: skipped source-machine absolute path '{st}'"));
                None
            } else {
                Some(toml::Value::String(st))
            }
        }
        toml::Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.into_iter().enumerate() {
                let item_path = format!("{path}[{i}]");
                if let Some(clean) = sanitize_toml_value(&item_path, item, skipped) {
                    out.push(clean);
                }
            }
            Some(toml::Value::Array(out))
        }
        toml::Value::Table(tbl) => {
            let mut out = toml::Table::new();
            for (k, v) in tbl {
                let sub_path = format!("{path}.{k}");
                if let Some(clean) = sanitize_toml_value(&sub_path, v, skipped) {
                    out.insert(k, clean);
                }
            }
            if out.is_empty() {
                None
            } else {
                Some(toml::Value::Table(out))
            }
        }
        other => Some(other),
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), PrefError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| PrefError::Io(format!("create dir {}: {e}", parent.display())))?;
    }
    let tmp = path.with_extension(format!("toml.tmp.{}", std::process::id()));
    std::fs::write(&tmp, text)
        .map_err(|e| PrefError::Io(format!("write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        PrefError::Io(format!("rename {} -> {}: {e}", tmp.display(), path.display()))
    })
}

enum WriteJob {
    Save(String),
    Flush(Sender<Result<(), PrefError>>),
}

struct WriterState {
    tx: Sender<WriteJob>,
    _thread: JoinHandle<()>,
}

struct PrefsInner {
    prefs: Mutex<Prefs>,
    writer: Mutex<Option<WriterState>>,
}

impl Default for PrefsInner {
    fn default() -> Self {
        Self {
            prefs: Mutex::new(Prefs::default()),
            writer: Mutex::new(None),
        }
    }
}

fn spawn_writer(path: PathBuf) -> WriterState {
    let (tx, rx) = mpsc::channel::<WriteJob>();
    let handle = std::thread::spawn(move || {
        let mut last_err: Result<(), PrefError> = Ok(());
        while let Ok(job) = rx.recv() {
            match job {
                WriteJob::Save(mut latest) => {
                    // Coalesce bursty writes into a single disk write.
                    let mut pending_flush: Option<Sender<Result<(), PrefError>>> = None;
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            WriteJob::Save(s) => latest = s,
                            WriteJob::Flush(ack) => {
                                pending_flush = Some(ack);
                                break;
                            }
                        }
                    }
                    last_err = write_atomic(&path, &latest);
                    if let Some(ack) = pending_flush {
                        let _ = ack.send(last_err.clone());
                    }
                }
                WriteJob::Flush(ack) => {
                    let _ = ack.send(last_err.clone());
                }
            }
        }
    });
    WriterState { tx, _thread: handle }
}

/// Thread-safe handle to `Prefs`, shared between the UI, command registry, and subsystems.
///
/// When created with `with_path` or attached with `attach`, mutations update memory immediately
/// and queue a background TOML write so the UI thread never blocks on file I/O.
#[derive(Clone, Default)]
pub struct PrefsHandle(Arc<PrefsInner>);

impl fmt::Debug for PrefsHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrefsHandle").finish()
    }
}

impl PrefsHandle {
    pub fn new(prefs: Prefs) -> Self {
        Self(Arc::new(PrefsInner {
            prefs: Mutex::new(prefs),
            writer: Mutex::new(None),
        }))
    }

    /// Create a handle that queues TOML writes to `path` on a background thread.
    pub fn with_path(prefs: Prefs, path: PathBuf) -> Self {
        Self(Arc::new(PrefsInner {
            prefs: Mutex::new(prefs),
            writer: Mutex::new(Some(spawn_writer(path))),
        }))
    }

    /// Load preferences from `path` (or defaults if missing) using the current schema, preserving
    /// any registered subscribers, and start the background writer thread for `path`.
    pub fn attach(&self, path: PathBuf) -> Result<(), PrefError> {
        let mut prefs = self.0.prefs.lock().unwrap();
        let mut writer = self.0.writer.lock().unwrap();
        let schema = prefs.schema().clone();
        let mut loaded = Prefs::load_or_default(schema, &path)?;
        loaded.subscribers = std::mem::take(&mut prefs.subscribers);
        loaded.next_sub_id = prefs.next_sub_id;
        *prefs = loaded;
        *writer = None;
        *writer = Some(spawn_writer(path));
        Ok(())
    }

    pub fn register_schema(&self, f: impl FnOnce(&mut Schema)) -> Result<(), PrefError> {
        self.0.prefs.lock().unwrap().register_schema(f);
        Ok(())
    }

    /// Return a cloned snapshot of the registered schema and current values.
    pub fn snapshot(&self) -> (Schema, BTreeMap<String, PrefValue>) {
        let prefs = self.0.prefs.lock().unwrap();
        (prefs.schema().clone(), prefs.values.clone())
    }

    pub fn get(&self, path: &str) -> Option<PrefValue> {
        self.0.prefs.lock().unwrap().get(path).cloned()
    }

    pub fn set(&self, path: &str, value: PrefValue) -> Result<bool, PrefError> {
        let (changed, subs) = {
            let mut prefs = self.0.prefs.lock().unwrap();
            let (changed, subs) = prefs.set_collecting(path, value)?;
            if changed.is_some() {
                let writer = self.0.writer.lock().unwrap();
                if let Some(w) = writer.as_ref() {
                    let text = prefs.to_toml_string()?;
                    let _ = w.tx.send(WriteJob::Save(text));
                }
            }
            (changed, subs)
        };
        if let Some(ev) = &changed {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(changed.is_some())
    }

    /// Apply multiple preference updates atomically as a single undoable change.
    /// Returns the number of settings whose value actually changed.
    pub fn set_batch(&self, updates: &[(&str, PrefValue)]) -> Result<usize, PrefError> {
        let (events, subs) = {
            let mut prefs = self.0.prefs.lock().unwrap();
            let (events, subs) = prefs.set_batch_collecting(updates)?;
            if !events.is_empty() {
                let writer = self.0.writer.lock().unwrap();
                if let Some(w) = writer.as_ref() {
                    let text = prefs.to_toml_string()?;
                    let _ = w.tx.send(WriteJob::Save(text));
                }
            }
            (events, subs)
        };
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(events.len())
    }

    /// Undo the most recent preference change (single or batch), returning `true` if anything changed.
    pub fn undo(&self) -> Result<bool, PrefError> {
        let (events, subs) = {
            let mut prefs = self.0.prefs.lock().unwrap();
            let (events, subs) = prefs.undo_collecting();
            if !events.is_empty() {
                let writer = self.0.writer.lock().unwrap();
                if let Some(w) = writer.as_ref() {
                    let text = prefs.to_toml_string()?;
                    let _ = w.tx.send(WriteJob::Save(text));
                }
            }
            (events, subs)
        };
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(!events.is_empty())
    }

    /// Redo the most recently undone preference change, returning `true` if anything changed.
    pub fn redo(&self) -> Result<bool, PrefError> {
        let (events, subs) = {
            let mut prefs = self.0.prefs.lock().unwrap();
            let (events, subs) = prefs.redo_collecting();
            if !events.is_empty() {
                let writer = self.0.writer.lock().unwrap();
                if let Some(w) = writer.as_ref() {
                    let text = prefs.to_toml_string()?;
                    let _ = w.tx.send(WriteJob::Save(text));
                }
            }
            (events, subs)
        };
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(!events.is_empty())
    }

    /// True if there is at least one preference change on the undo stack.
    pub fn can_undo(&self) -> bool {
        !self.0.prefs.lock().unwrap().undo_stack.is_empty()
    }

    /// True if there is at least one preference change on the redo stack.
    pub fn can_redo(&self) -> bool {
        !self.0.prefs.lock().unwrap().redo_stack.is_empty()
    }

    pub fn set_from_str(&self, path: &str, text: &str) -> Result<bool, PrefError> {
        let val = {
            let prefs = self.0.prefs.lock().unwrap();
            let def = prefs
                .schema()
                .get(path)
                .ok_or_else(|| PrefError::UnknownPath(path.into()))?;
            PrefValue::parse(path, &def.ty, text)?
        };
        self.set(path, val)
    }

    pub fn reset(&self, path: &str) -> Result<bool, PrefError> {
        let default = {
            let prefs = self.0.prefs.lock().unwrap();
            prefs
                .schema()
                .get(path)
                .ok_or_else(|| PrefError::UnknownPath(path.into()))?
                .default
                .clone()
        };
        self.set(path, default)
    }

    pub fn reset_page(&self, page: &str) -> Result<usize, PrefError> {
        let defaults: Vec<(String, PrefValue)> = {
            let prefs = self.0.prefs.lock().unwrap();
            prefs
                .schema()
                .page_settings(page)
                .into_iter()
                .map(|d| (d.path.clone(), d.default.clone()))
                .collect()
        };
        if defaults.is_empty() {
            return Err(PrefError::InvalidDefinition(format!("unknown page '{page}'")));
        }
        let refs: Vec<(&str, PrefValue)> = defaults
            .iter()
            .map(|(p, v)| (p.as_str(), v.clone()))
            .collect();
        self.set_batch(&refs)
    }

    pub fn reset_all(&self) -> usize {
        let defaults: Vec<(String, PrefValue)> = {
            let prefs = self.0.prefs.lock().unwrap();
            prefs
                .schema()
                .iter()
                .map(|d| (d.path.clone(), d.default.clone()))
                .collect()
        };
        let refs: Vec<(&str, PrefValue)> = defaults
            .iter()
            .map(|(p, v)| (p.as_str(), v.clone()))
            .collect();
        self.set_batch(&refs).unwrap_or(0)
    }

    pub fn subscribe(&self, cb: PrefSubscriber) -> usize {
        self.0.prefs.lock().unwrap().subscribe(cb)
    }

    pub fn unsubscribe(&self, id: usize) -> bool {
        self.0.prefs.lock().unwrap().unsubscribe(id)
    }

    /// Serialize the current preferences (including schema version and unknown keys) to TOML.
    pub fn to_toml_string(&self) -> Result<String, PrefError> {
        self.0.prefs.lock().unwrap().to_toml_string()
    }

    /// Import preferences from a TOML string (cross-machine / cross-version), notify
    /// subscribers, and schedule persistence if attached.
    pub fn import_toml_str(&self, s: &str) -> Result<PrefsImportReport, PrefError> {
        let (report, events, subs) = {
            let mut prefs = self.0.prefs.lock().unwrap();
            let (report, events, subs) = prefs.import_toml_collecting(s)?;
            if !events.is_empty() || report.unknown_kept > 0 {
                let writer = self.0.writer.lock().unwrap();
                if let Some(w) = writer.as_ref() {
                    let text = prefs.to_toml_string()?;
                    let _ = w.tx.send(WriteJob::Save(text));
                }
            }
            (report, events, subs)
        };
        for ev in &events {
            for (_, cb) in &subs {
                cb(ev);
            }
        }
        Ok(report)
    }

    /// Block until any queued background writes have finished.
    pub fn flush(&self) -> Result<(), PrefError> {
        let (ack_tx, ack_rx) = mpsc::channel();
        {
            let writer = self.0.writer.lock().unwrap();
            let Some(w) = writer.as_ref() else {
                return Ok(());
            };
            let _ = w.tx.send(WriteJob::Flush(ack_tx));
        }
        ack_rx
            .recv()
            .map_err(|_| PrefError::Io("preferences writer thread stopped".into()))?
    }
}

/// Preference key controlling GPU compute offloading (`auto`, `on`, `off`).
pub const PREF_GPU_COMPUTE: &str = "gpu.compute";
/// Preference key selecting the preferred render adapter (name or PCI bus key).
pub const PREF_GPU_RENDER_ADAPTER: &str = "gpu.render_adapter";
/// Preference key selecting preferred compute adapters (list of names or PCI bus keys).
pub const PREF_GPU_COMPUTE_ADAPTERS: &str = "gpu.compute_adapters";

/// Register GPU compute and adapter selection preferences into a [`Schema`].
pub fn register_gpu_prefs(schema: &mut Schema) {
    if schema.get(PREF_GPU_COMPUTE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GPU_COMPUTE,
                "Performance",
                "GPU compute",
                "Whether to offload data-parallel compute stages to the GPU (auto, on, or off).",
                PrefValue::String("auto".into()),
            )
            .with_type(PrefType::Enum(vec![
                "auto".into(),
                "on".into(),
                "off".into(),
            ])),
        );
    }
    if schema.get(PREF_GPU_RENDER_ADAPTER).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_GPU_RENDER_ADAPTER,
            "Performance",
            "Render adapter",
            "Preferred graphics adapter name or PCI bus key for rendering (empty for automatic).",
            PrefValue::String(String::new()),
        ));
    }
    if schema.get(PREF_GPU_COMPUTE_ADAPTERS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_GPU_COMPUTE_ADAPTERS,
            "Performance",
            "Compute adapters",
            "Preferred graphics adapter names or PCI bus keys for GPU compute (empty for automatic).",
            PrefValue::StringList(Vec::new()),
        ));
    }
}

/// Register `prefs.get`, `prefs.set`, `prefs.reset`, `prefs.undo`, and `prefs.redo` in the
/// command registry.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_gpu_prefs);

    let mut get_cmd = CommandSpec::new("prefs.get", "Get Preference");
    get_cmd.description = "Read the current value of a preference setting.".into();
    get_cmd.keywords = vec!["preferences".into(), "settings".into(), "get".into(), "config".into()];
    get_cmd.menu = Some("Edit/Preferences/Get".into());
    get_cmd.example = Some("prefs.get path=display.anti_alias".into());
    get_cmd.read_only = true;
    get_cmd.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Dotted preference path, e.g. display.anti_alias."),
    ];
    let p_get = prefs.clone();
    r.register(
        get_cmd,
        Box::new(move |_, p| {
            let path = p.str("path").unwrap_or_default();
            match p_get.get(path) {
                Some(v) => Reply::text(v.format_display()),
                None => Reply::error(format!("prefs.get: unknown preference '{path}'")),
            }
        }),
    )?;

    let mut set_cmd = CommandSpec::new("prefs.set", "Set Preference");
    set_cmd.description = "Set a preference setting to a new value.".into();
    set_cmd.keywords = vec!["preferences".into(), "settings".into(), "set".into(), "config".into()];
    set_cmd.menu = Some("Edit/Preferences/Set".into());
    set_cmd.example = Some("prefs.set path=display.anti_alias value=false".into());
    set_cmd.read_only = true;
    set_cmd.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("Dotted preference path, e.g. display.anti_alias."),
        ParamSpec::required("value", ParamType::Text).rest().doc("New value for the preference."),
    ];
    let p_set = prefs.clone();
    r.register(
        set_cmd,
        Box::new(move |_, p| {
            let path = p.str("path").unwrap_or_default();
            let value = p.str("value").unwrap_or_default();
            match p_set.set_from_str(path, value) {
                Ok(_) => {
                    let cur = p_set.get(path).map(|v| v.format_display()).unwrap_or_default();
                    Reply::text(format!("{path} = {cur}"))
                }
                Err(e) => Reply::error(format!("prefs.set: {e}")),
            }
        }),
    )?;

    let mut reset_cmd = CommandSpec::new("prefs.reset", "Reset Preference");
    reset_cmd.description = "Reset a preference setting, a page, or all preferences to their defaults.".into();
    reset_cmd.keywords = vec![
        "preferences".into(),
        "settings".into(),
        "reset".into(),
        "default".into(),
        "config".into(),
    ];
    reset_cmd.menu = Some("Edit/Preferences/Reset".into());
    reset_cmd.example = Some("prefs.reset path=display.anti_alias".into());
    reset_cmd.read_only = true;
    reset_cmd.params = vec![
        ParamSpec::optional_keep("path", ParamType::Text).doc("Dotted preference path to reset."),
        ParamSpec::optional_keep("page", ParamType::Text).doc("Preference page name to reset."),
    ];
    let p_reset = prefs.clone();
    r.register(
        reset_cmd,
        Box::new(move |_, p| {
            if let Some(path) = p.str("path") {
                match p_reset.reset(path) {
                    Ok(_) => Reply::text(format!("reset {path}")),
                    Err(e) => Reply::error(format!("prefs.reset: {e}")),
                }
            } else if let Some(page) = p.str("page") {
                match p_reset.reset_page(page) {
                    Ok(n) => Reply::text(format!("reset {n} preference(s) on page '{page}'")),
                    Err(e) => Reply::error(format!("prefs.reset: {e}")),
                }
            } else {
                let n = p_reset.reset_all();
                Reply::text(format!("reset {n} preference(s)"))
            }
        }),
    )?;

    let mut undo_cmd = CommandSpec::new("prefs.undo", "Undo Preference Change");
    undo_cmd.description = "Undo the most recent preference change.".into();
    undo_cmd.keywords = vec![
        "preferences".into(),
        "settings".into(),
        "undo".into(),
        "revert".into(),
        "config".into(),
    ];
    undo_cmd.menu = Some("Edit/Preferences/Undo".into());
    undo_cmd.example = Some("prefs.undo".into());
    undo_cmd.read_only = true;
    let p_undo = prefs.clone();
    r.register(
        undo_cmd,
        Box::new(move |_, _| match p_undo.undo() {
            Ok(true) => Reply::text("undid preference change"),
            Ok(false) => Reply::text("nothing to undo"),
            Err(e) => Reply::error(format!("prefs.undo: {e}")),
        }),
    )?;

    let mut redo_cmd = CommandSpec::new("prefs.redo", "Redo Preference Change");
    redo_cmd.description = "Redo the most recently undone preference change.".into();
    redo_cmd.keywords = vec![
        "preferences".into(),
        "settings".into(),
        "redo".into(),
        "config".into(),
    ];
    redo_cmd.menu = Some("Edit/Preferences/Redo".into());
    redo_cmd.example = Some("prefs.redo".into());
    redo_cmd.read_only = true;
    r.register(
        redo_cmd,
        Box::new(move |_, _| match prefs.redo() {
            Ok(true) => Reply::text("redid preference change"),
            Ok(false) => Reply::text("nothing to redo"),
            Err(e) => Reply::error(format!("prefs.redo: {e}")),
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod gpu_prefs_tests {
    use super::*;

    #[test]
    fn gpu_preferences_registered_with_expected_defaults() {
        let mut reg = Registry::new();
        register(&mut reg).expect("register prefs");
        let prefs = reg.prefs();

        assert_eq!(prefs.get(PREF_GPU_COMPUTE), Some(PrefValue::String("auto".into())));
        assert_eq!(prefs.get(PREF_GPU_RENDER_ADAPTER), Some(PrefValue::String(String::new())));
        assert_eq!(prefs.get(PREF_GPU_COMPUTE_ADAPTERS), Some(PrefValue::StringList(Vec::new())));

        prefs.set_from_str(PREF_GPU_COMPUTE, "off").expect("off is valid");
        assert_eq!(prefs.get(PREF_GPU_COMPUTE), Some(PrefValue::String("off".into())));
        prefs.set_from_str(PREF_GPU_COMPUTE, "on").expect("on is valid");
        assert!(prefs.set_from_str(PREF_GPU_COMPUTE, "invalid").is_err());
    }
}
