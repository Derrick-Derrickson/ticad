//! User-defined fabrication output presets (REQ_OUT_184, REQ_OUT_185, ARCH_OUT_001).
//!
//! A preset is a plain TOML file (`[[output]]` entries and optional `[fields]`) stored in the
//! user's configuration directory or the project directory. `ticad` ships generic defaults only
//! and contains no built-in presets for specific manufacturers.

use crate::framework::{default_outputs, merge_with_defaults, parse_outputs, OutputDef, Registry};
use crate::outputs::Fields;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Storage location for a user-defined output preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetScope {
    Project,
    User,
}

impl PresetScope {
    pub fn as_str(self) -> &'static str {
        match self {
            PresetScope::Project => "project",
            PresetScope::User => "user",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "project" => Ok(PresetScope::Project),
            "user" => Ok(PresetScope::User),
            other => Err(format!(
                "unknown preset scope `{other}` (expected `project` or `user`)"
            )),
        }
    }
}

/// Built-in shipped output presets (always empty: REQ_OUT_185).
pub fn shipped_presets() -> &'static [&'static str] {
    &[]
}

/// A shareable fabrication output preset: optional `[fields]` and `[[output]]` definitions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputPreset {
    pub fields: Option<Fields>,
    pub outputs: Vec<OutputDef>,
}

#[derive(Deserialize)]
struct FieldsSection {
    #[serde(default)]
    fields: Option<Fields>,
}

impl OutputPreset {
    /// Parse a preset from TOML source, validating every generator and setting against `registry`.
    pub fn parse(path: Option<&Path>, src: &str, registry: &Registry) -> Result<Self, String> {
        let outputs = parse_outputs(path, src, registry)?;
        let fields = toml::from_str::<FieldsSection>(src)
            .map_err(|e| match path {
                Some(p) => format!("{}: {e}", p.display()),
                None => format!("<input>: {e}"),
            })?
            .fields;
        Ok(Self { fields, outputs })
    }

    /// Load and validate a preset from a TOML file.
    pub fn load(path: &Path, registry: &Registry) -> Result<Self, String> {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(Some(path), &src, registry)
    }

    /// Serialize this preset to a deterministic, shareable TOML string.
    pub fn to_toml_string(&self) -> Result<String, String> {
        let mut root = toml::map::Map::new();
        if let Some(fields) = &self.fields {
            let val = toml::Value::try_from(fields).map_err(|e| e.to_string())?;
            root.insert("fields".into(), val);
        }
        let arr: Vec<toml::Value> = self.outputs.iter().map(output_def_to_toml).collect();
        root.insert("output".into(), toml::Value::Array(arr));
        toml::to_string_pretty(&toml::Value::Table(root)).map_err(|e| e.to_string())
    }

    /// Write this preset to `path`, creating parent directories if needed.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = self.to_toml_string()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn output_def_to_toml(def: &OutputDef) -> toml::Value {
    let mut table = toml::map::Map::new();
    table.insert(
        "generator".into(),
        toml::Value::String(def.generator.clone()),
    );
    if let Some(name) = &def.name {
        table.insert("name".into(), toml::Value::String(name.clone()));
    }
    for (k, v) in def.settings.iter() {
        if k != "generator" {
            table.insert(k.to_owned(), v.clone());
        }
    }
    toml::Value::Table(table)
}

/// Validate a preset name (plain identifier, no path separators or traversal).
pub fn validate_preset_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("preset name cannot be empty".into());
    }
    if trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(format!(
            "invalid preset name `{trimmed}`: use a plain name without path separators or leading dots"
        ));
    }
    Ok(trimmed)
}

/// File path for preset `name` inside `dir` (`<dir>/<name>.toml`).
pub fn preset_file_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let valid = validate_preset_name(name)?;
    Ok(dir.join(format!("{valid}.toml")))
}

/// One discovered preset entry on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetEntry {
    pub name: String,
    pub scope: PresetScope,
    pub path: PathBuf,
}

/// List presets in `dir` in sorted order by name.
pub fn list_presets_in_dir(dir: &Path, scope: PresetScope) -> Result<Vec<PresetEntry>, String> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for item in rd {
        let entry = item.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_file()
            && path.extension().is_some_and(|e| e == "toml")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            entries.push(PresetEntry {
                name: stem.to_owned(),
                scope,
                path,
            });
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

/// List presets across `project_dir` and `user_dir` (project presets first, each sorted by name).
pub fn list_presets(
    project_dir: Option<&Path>,
    user_dir: Option<&Path>,
) -> Result<Vec<PresetEntry>, String> {
    let mut out = Vec::new();
    if let Some(dir) = project_dir {
        out.extend(list_presets_in_dir(dir, PresetScope::Project)?);
    }
    if let Some(dir) = user_dir {
        out.extend(list_presets_in_dir(dir, PresetScope::User)?);
    }
    Ok(out)
}

/// Snapshot the effective output settings from `config_path` (or generic defaults if absent).
pub fn preset_from_config(
    config_path: Option<&Path>,
    registry: &Registry,
) -> Result<OutputPreset, String> {
    let Some(path) = config_path.filter(|p| p.exists()) else {
        return Ok(OutputPreset {
            fields: None,
            outputs: default_outputs(),
        });
    };
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let parsed = OutputPreset::parse(Some(path), &src, registry)?;
    Ok(OutputPreset {
        fields: parsed.fields,
        outputs: merge_with_defaults(parsed.outputs),
    })
}

/// Apply `preset` to `config_path`, preserving comments, formatting, and unrelated sections.
pub fn apply_preset_to_config(preset: &OutputPreset, config_path: &Path) -> Result<(), String> {
    let mut doc: toml_edit::DocumentMut = if config_path.exists() {
        let src = std::fs::read_to_string(config_path)
            .map_err(|e| format!("{}: {e}", config_path.display()))?;
        src.parse::<toml_edit::DocumentMut>()
            .map_err(|e| format!("{}: {e}", config_path.display()))?
    } else {
        toml_edit::DocumentMut::new()
    };

    let preset_src = preset.to_toml_string()?;
    let preset_doc = preset_src
        .parse::<toml_edit::DocumentMut>()
        .map_err(|e| e.to_string())?;

    doc.remove("fields");
    doc.remove("output");

    if let Some(fields_item) = preset_doc.get("fields") {
        doc.insert("fields", fields_item.clone());
    }
    if let Some(output_item) = preset_doc.get("output") {
        doc.insert("output", output_item.clone());
    }

    let text = doc.to_string();
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(config_path, text).map_err(|e| format!("{}: {e}", config_path.display()))
}
