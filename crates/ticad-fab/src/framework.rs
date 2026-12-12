//! Output framework: generator trait, settings schema, `OutputSink`, generator registry,
//! and `ticad.toml` `[[output]]` parsing (ARCH_OUT_001).
//!
//! Generators receive only an immutable [`Snapshot`] and validated [`Settings`], and emit
//! named byte buffers into an [`OutputSink`]. They cannot read view, editor, or session state.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::Board;

/// Immutable board snapshot passed to output generators (ARCH_OUT_001).
///
/// Holds only the board and its base file name, so generators cannot read view, editor, or
/// live session state.
#[derive(Clone)]
pub struct Snapshot {
    pub board: Arc<Board>,
    pub name: String,
}

impl Snapshot {
    /// Create a snapshot for `board` with base output name `name`.
    pub fn new(board: Arc<Board>, name: impl Into<String>) -> Self {
        Self {
            board,
            name: name.into(),
        }
    }
}

/// Expected value type of a generator setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Text,
    Bool,
    Int,
    Float,
    TextList,
    Any,
}

impl SettingKind {
    fn label(self) -> &'static str {
        match self {
            SettingKind::Text => "string",
            SettingKind::Bool => "boolean",
            SettingKind::Int => "integer",
            SettingKind::Float => "number",
            SettingKind::TextList => "array of strings",
            SettingKind::Any => "value",
        }
    }

    fn matches(self, v: &toml::Value) -> bool {
        match self {
            SettingKind::Text => v.is_str(),
            SettingKind::Bool => v.is_bool(),
            SettingKind::Int => v.is_integer(),
            SettingKind::Float => v.is_float() || v.is_integer(),
            SettingKind::TextList => v
                .as_array()
                .is_some_and(|a| a.iter().all(toml::Value::is_str)),
            SettingKind::Any => true,
        }
    }
}

/// One setting accepted by a [`Generator`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingSpec {
    pub name: &'static str,
    pub kind: SettingKind,
    pub required: bool,
    pub description: &'static str,
}

/// Schema of settings accepted by a [`Generator`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    pub fields: Vec<SettingSpec>,
}

impl Schema {
    pub fn new() -> Self {
        Self { fields: Vec::new() }
    }

    /// Add an optional setting to the schema.
    pub fn field(
        mut self,
        name: &'static str,
        kind: SettingKind,
        description: &'static str,
    ) -> Self {
        self.fields.push(SettingSpec {
            name,
            kind,
            required: false,
            description,
        });
        self
    }

    /// Add a required setting to the schema.
    pub fn required(
        mut self,
        name: &'static str,
        kind: SettingKind,
        description: &'static str,
    ) -> Self {
        self.fields.push(SettingSpec {
            name,
            kind,
            required: true,
            description,
        });
        self
    }

    /// Look up a setting specification by name.
    pub fn get(&self, name: &str) -> Option<&SettingSpec> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Validate `settings` against this schema.
    pub fn validate(&self, settings: &Settings) -> Result<(), String> {
        for (k, v) in settings.iter() {
            let Some(spec) = self.get(k) else {
                return Err(format!("unknown setting `{k}`"));
            };
            if !spec.kind.matches(v) {
                return Err(format!(
                    "setting `{k}` expects {}",
                    spec.kind.label()
                ));
            }
        }
        for spec in &self.fields {
            if spec.required && settings.get(spec.name).is_none() {
                return Err(format!("missing required setting `{}`", spec.name));
            }
        }
        Ok(())
    }
}

/// Validated key-value settings for a [`Generator`] invocation.
///
/// Backed by a `BTreeMap` so iteration order is always deterministic.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: BTreeMap<String, toml::Value>,
}

impl Settings {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_map(values: BTreeMap<String, toml::Value>) -> Self {
        Self { values }
    }

    pub fn set(&mut self, key: impl Into<String>, value: toml::Value) {
        self.values.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> Option<&toml::Value> {
        self.values.get(key)
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(toml::Value::as_str)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.values.get(key).and_then(toml::Value::as_bool)
    }

    pub fn get_int(&self, key: &str) -> Option<i64> {
        self.values.get(key).and_then(toml::Value::as_integer)
    }

    pub fn get_float(&self, key: &str) -> Option<f64> {
        self.values.get(key).and_then(|v| {
            v.as_float()
                .or_else(|| v.as_integer().map(|i| i as f64))
        })
    }

    pub fn get_str_list(&self, key: &str) -> Option<Vec<&str>> {
        self.values
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|a| a.iter().filter_map(toml::Value::as_str).collect())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &toml::Value)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn to_toml_table(&self) -> toml::map::Map<String, toml::Value> {
        self.values
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// One named file emitted by a [`Generator`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Collects named output files from [`Generator::generate`].
#[derive(Debug, Default)]
pub struct OutputSink {
    files: Vec<OutputFile>,
}

impl OutputSink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Emit a binary file into the sink.
    pub fn push_bytes(&mut self, name: impl Into<String>, bytes: Vec<u8>) {
        self.files.push(OutputFile {
            name: name.into(),
            bytes,
        });
    }

    /// Emit a UTF-8 text file into the sink.
    pub fn push_text(&mut self, name: impl Into<String>, text: impl Into<String>) {
        self.push_bytes(name, text.into().into_bytes());
    }

    /// Append all files from another sink.
    pub fn extend(&mut self, other: OutputSink) {
        self.files.extend(other.files);
    }

    pub fn files(&self) -> &[OutputFile] {
        &self.files
    }

    pub fn into_files(self) -> Vec<OutputFile> {
        self.files
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// Interface shared by all fabrication output generators (ARCH_OUT_001).
pub trait Generator: Send + Sync {
    /// Unique generator identifier (e.g. `"gerber"`, `"excellon"`, `"position"`, `"bom"`).
    fn id(&self) -> &str;

    /// Schema of accepted settings for this generator.
    fn settings(&self) -> Schema;

    /// Whether this generator runs on its own dedicated thread or process and should be
    /// scheduled outside the CPU worker pool (`par_items`).
    fn runs_off_pool(&self) -> bool {
        false
    }

    /// Generate output files into `sink` from `snapshot` and `settings`.
    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String>;
}

/// Registry of available output generators, keyed by generator ID in deterministic order.
#[derive(Default)]
pub struct Registry {
    generators: BTreeMap<String, Arc<dyn Generator>>,
}

impl Registry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry populated with the built-in generators.
    pub fn with_defaults() -> Self {
        let mut r = Self::new();
        r.register(crate::gerber::GerberGenerator).expect("unique built-in id");
        r.register(crate::gerber::GerberX3Generator).expect("unique built-in id");
        r.register(crate::gerber::GerberJobGenerator).expect("unique built-in id");
        r.register(crate::drill::excellon::ExcellonGenerator).expect("unique built-in id");
        r.register(crate::drill::GerberDrillGenerator).expect("unique built-in id");
        r.register(crate::drill::DrillMapGenerator).expect("unique built-in id");
        r.register(crate::drill::DrillReportGenerator).expect("unique built-in id");
        r.register(crate::drill::NcRouteGenerator).expect("unique built-in id");
        r.register(crate::placement::PositionGenerator).expect("unique built-in id");
        r.register(crate::bom::BomGenerator).expect("unique built-in id");
        r.register(crate::assembly_html::AssemblyHtmlGenerator).expect("unique built-in id");
        r.register(crate::placement::PlacementGenerator).expect("unique built-in id");
        r
    }

    /// Register a generator under its [`Generator::id`], rejecting duplicate IDs.
    pub fn register(&mut self, generator: impl Generator + 'static) -> Result<(), String> {
        self.register_arc(Arc::new(generator))
    }

    /// Register a shared generator under its [`Generator::id`], rejecting duplicate IDs.
    pub fn register_arc(&mut self, generator: Arc<dyn Generator>) -> Result<(), String> {
        let id = generator.id().to_owned();
        if self.generators.contains_key(&id) {
            return Err(format!("duplicate generator id `{id}`"));
        }
        self.generators.insert(id, generator);
        Ok(())
    }

    /// Look up a generator by ID.
    pub fn get(&self, id: &str) -> Option<&Arc<dyn Generator>> {
        self.generators.get(id)
    }

    /// Registered generator IDs in sorted order.
    pub fn ids(&self) -> impl Iterator<Item = &str> + '_ {
        self.generators.keys().map(String::as_str)
    }
}

/// One configured `[[output]]` entry ready to run against a [`Registry`].
#[derive(Clone, Debug, PartialEq)]
pub struct OutputDef {
    pub generator: String,
    pub settings: Settings,
    pub name: Option<String>,
}

/// The default core fabrication outputs (Gerbers, Excellon drills, KiCad position file).
pub fn default_outputs() -> Vec<OutputDef> {
    ["gerber", "excellon", "position"]
        .into_iter()
        .map(|id| OutputDef {
            generator: id.to_string(),
            settings: Settings::new(),
            name: None,
        })
        .collect()
}

/// Combine the core default outputs with user-defined `[[output]]` entries from `ticad.toml`.
///
/// Default generators whose ID is already present in `user_defs` are omitted so user overrides
/// replace rather than duplicate them.
pub fn merge_with_defaults(user_defs: Vec<OutputDef>) -> Vec<OutputDef> {
    let mut out: Vec<OutputDef> = default_outputs()
        .into_iter()
        .filter(|d| !user_defs.iter().any(|u| u.generator == d.generator))
        .collect();
    out.extend(user_defs);
    out
}

// --- Spanned TOML parsing for file:line error reporting ---

struct SpannedMap(Vec<(toml::Spanned<String>, toml::Spanned<toml::Value>)>);

impl<'de> serde::Deserialize<'de> for SpannedMap {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = SpannedMap;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a TOML table")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some(pair) =
                    map.next_entry::<toml::Spanned<String>, toml::Spanned<toml::Value>>()?
                {
                    entries.push(pair);
                }
                Ok(SpannedMap(entries))
            }
        }
        deserializer.deserialize_map(V)
    }
}

#[derive(serde::Deserialize)]
struct SpannedConfig {
    #[serde(default)]
    output: Vec<toml::Spanned<SpannedMap>>,
}

fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let prefix = &src[..offset.min(src.len())];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = prefix
        .rfind('\n')
        .map_or(prefix.len(), |i| prefix.len() - i - 1)
        + 1;
    (line, col)
}

fn format_loc(path: Option<&Path>, src: &str, offset: usize, msg: &str) -> String {
    let (line, col) = line_col(src, offset);
    match path {
        Some(p) => format!("{}:{line}:{col}: {msg}", p.display()),
        None => format!("<input>:{line}:{col}: {msg}"),
    }
}

/// Load and validate `[[output]]` definitions from a `ticad.toml` file.
pub fn load_outputs(path: &Path, registry: &Registry) -> Result<Vec<OutputDef>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_outputs(Some(path), &src, registry)
}

/// Parse and validate `[[output]]` definitions from TOML source, reporting unknown generators or
/// settings with file path and line number.
pub fn parse_outputs(
    path: Option<&Path>,
    src: &str,
    registry: &Registry,
) -> Result<Vec<OutputDef>, String> {
    let doc: SpannedConfig = toml::from_str(src).map_err(|e| {
        let offset = e.span().map_or(0, |r| r.start);
        format_loc(path, src, offset, e.message())
    })?;

    let mut defs = Vec::with_capacity(doc.output.len());
    for entry in doc.output {
        let entry_offset = entry.span().start;
        let entries = entry.into_inner().0;

        let gen_entry = entries.iter().find(|(k, _)| k.get_ref() == "generator");
        let kind_entry = entries.iter().find(|(k, _)| k.get_ref() == "kind");

        let (gen_id, gen_offset, used_legacy_kind) = if let Some((_, v)) = gen_entry {
            let Some(s) = v.get_ref().as_str() else {
                return Err(format_loc(
                    path,
                    src,
                    v.span().start,
                    "`generator` must be a string",
                ));
            };
            (s.to_owned(), v.span().start, false)
        } else if let Some((_, v)) = kind_entry {
            let Some(s) = v.get_ref().as_str() else {
                return Err(format_loc(
                    path,
                    src,
                    v.span().start,
                    "`kind` must be a string",
                ));
            };
            let mapped = match s {
                "bom" => "bom",
                "placement" => "placement",
                other => {
                    return Err(format_loc(
                        path,
                        src,
                        v.span().start,
                        &format!("unknown output kind `{other}`"),
                    ));
                }
            };
            (mapped.to_owned(), v.span().start, true)
        } else {
            ("bom".to_owned(), entry_offset, true)
        };

        let Some(generator) = registry.get(&gen_id) else {
            return Err(format_loc(
                path,
                src,
                gen_offset,
                &format!("unknown generator `{gen_id}`"),
            ));
        };

        let schema = generator.settings();
        let mut map = BTreeMap::new();
        let mut label = None;

        for (k, v) in entries {
            let key = k.get_ref().as_str();
            if key == "generator" || (used_legacy_kind && key == "kind") {
                continue;
            }
            let Some(spec) = schema.get(key) else {
                return Err(format_loc(
                    path,
                    src,
                    k.span().start,
                    &format!("unknown setting `{key}` for generator `{gen_id}`"),
                ));
            };
            if !spec.kind.matches(v.get_ref()) {
                return Err(format_loc(
                    path,
                    src,
                    v.span().start,
                    &format!("setting `{key}` expects {}", spec.kind.label()),
                ));
            }
            if key == "name" {
                label = v.get_ref().as_str().map(str::to_owned);
            }
            map.insert(key.to_owned(), v.into_inner());
        }

        for spec in &schema.fields {
            if spec.required && !map.contains_key(spec.name) {
                return Err(format_loc(
                    path,
                    src,
                    entry_offset,
                    &format!(
                        "missing required setting `{}` for generator `{gen_id}`",
                        spec.name
                    ),
                ));
            }
        }

        defs.push(OutputDef {
            generator: gen_id,
            settings: Settings::from_map(map),
            name: label,
        });
    }

    Ok(defs)
}

/// Run `defs` against `snapshot` using `registry`, returning the generated files in `defs` order.
///
/// Output generation runs in parallel across `defs` (and internally within generators), while
/// preserving deterministic file order and byte-identical output at any thread count.
pub fn run_outputs(
    snapshot: &Snapshot,
    registry: &Registry,
    defs: &[OutputDef],
    progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> Result<Vec<OutputFile>, String> {
    run_outputs_ctx(snapshot, registry, defs, &NoCtx, progress)
}

/// Like [`run_outputs`], scheduling output tasks through `ctx` (e.g. `JobCtx::tasks()`) so
/// job progress and cooperative yielding work automatically.
pub fn run_outputs_ctx<C: ticad_model::par::TaskCtx>(
    snapshot: &Snapshot,
    registry: &Registry,
    defs: &[OutputDef],
    ctx: &C,
    progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> Result<Vec<OutputFile>, String> {
    let total = defs.len();
    if let Some(cb) = progress {
        cb(0, total);
    }

    let resolved: Vec<(&Arc<dyn Generator>, &Settings)> = defs
        .iter()
        .map(|d| {
            let generator = registry
                .get(&d.generator)
                .ok_or_else(|| format!("unknown generator `{}`", d.generator))?;
            generator.settings().validate(&d.settings)?;
            Ok((generator, &d.settings))
        })
        .collect::<Result<Vec<_>, String>>()?;

    let (post, rest): (Vec<_>, Vec<_>) = resolved
        .into_iter()
        .partition(|(g, _)| g.id() == "gerber_job");
    let (off_pool, primary): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|(g, _)| g.runs_off_pool());

    let done = AtomicUsize::new(0);
    let sinks: Vec<Result<OutputSink, String>> = par_items(&primary, ctx, |_, (generator, settings), _| {
        let mut sink = OutputSink::new();
        let res = generator.generate(snapshot, settings, &mut sink).map(|()| sink);
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(cb) = progress {
            cb(n, total);
        }
        res
    })
    .map_err(|_| "fabrication export was cancelled".to_string())?;

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for res in sinks {
        for f in res?.into_files() {
            if !seen.insert(f.name.clone()) {
                return Err(format!("duplicate fabrication file name {}", f.name));
            }
            out.push(f);
        }
    }

    for (generator, settings) in off_pool {
        let mut sink = OutputSink::new();
        generator.generate(snapshot, settings, &mut sink)?;
        for f in sink.into_files() {
            if !seen.insert(f.name.clone()) {
                return Err(format!("duplicate fabrication file name {}", f.name));
            }
            out.push(f);
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(cb) = progress {
            cb(n, total);
        }
    }

    for (generator, settings) in post {
        let mut job_sink = OutputSink::new();
        for f in &out {
            job_sink.push_bytes(f.name.clone(), f.bytes.clone());
        }
        let base_len = out.len();
        generator.generate(snapshot, settings, &mut job_sink)?;
        for f in job_sink.into_files().into_iter().skip(base_len) {
            if !seen.insert(f.name.clone()) {
                return Err(format!("duplicate fabrication file name {}", f.name));
            }
            out.push(f);
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(cb) = progress {
            cb(n, total);
        }
    }
    Ok(out)
}

/// Run `defs` against `snapshot` and write the resulting files into `dir` (only overwriting files
/// whose bytes changed).
pub fn write_outputs(
    snapshot: &Snapshot,
    dir: &Path,
    registry: &Registry,
    defs: &[OutputDef],
    progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> Result<Vec<PathBuf>, String> {
    write_outputs_ctx(snapshot, dir, registry, defs, &NoCtx, progress)
}

/// Validate that a generated output filename is a non-empty relative path without parent
/// directory traversal (`..`), drive prefixes, or leading/trailing path separators.
pub(crate) fn validate_output_filename(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("output filename cannot be empty".to_string());
    }
    if name.ends_with('/') || name.ends_with('\\') {
        return Err(format!(
            "output filename `{name}` cannot end with a path separator"
        ));
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(format!(
            "output filename `{name}` cannot be an absolute path"
        ));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!(
            "output filename `{name}` cannot contain a drive prefix"
        ));
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return Err(format!(
            "output filename `{name}` cannot be an absolute path"
        ));
    }
    for comp in path.components() {
        match comp {
            std::path::Component::Prefix(_) | std::path::Component::RootDir => {
                return Err(format!(
                    "output filename `{name}` cannot be an absolute path"
                ));
            }
            std::path::Component::ParentDir => {
                return Err(format!(
                    "output filename `{name}` cannot contain parent directory traversal (`..`)"
                ));
            }
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
        }
    }
    if name.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!(
            "output filename `{name}` cannot contain parent directory traversal (`..`)"
        ));
    }
    Ok(())
}

/// Result of writing outputs with best-effort error collection: all valid outputs are written
/// even if one generator fails, and any failures are reported in `errors`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputWriteReport {
    pub files: Vec<PathBuf>,
    pub errors: Vec<String>,
}

/// Like [`write_outputs_ctx`], but if an individual generator fails, its error is recorded in
/// [`OutputWriteReport::errors`] and all other valid outputs are still written.
pub fn write_outputs_partial_ctx<C: ticad_model::par::TaskCtx>(
    snapshot: &Snapshot,
    dir: &Path,
    registry: &Registry,
    defs: &[OutputDef],
    ctx: &C,
    progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> Result<OutputWriteReport, String> {
    let total = defs.len();
    if let Some(cb) = progress {
        cb(0, total);
    }

    let resolved: Vec<(&Arc<dyn Generator>, &Settings)> = defs
        .iter()
        .map(|d| {
            let generator = registry
                .get(&d.generator)
                .ok_or_else(|| format!("unknown generator `{}`", d.generator))?;
            generator.settings().validate(&d.settings)?;
            Ok((generator, &d.settings))
        })
        .collect::<Result<Vec<_>, String>>()?;

    let (post, rest): (Vec<_>, Vec<_>) = resolved
        .into_iter()
        .partition(|(g, _)| g.id() == "gerber_job");
    let (off_pool, primary): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|(g, _)| g.runs_off_pool());

    let done = AtomicUsize::new(0);
    let sinks: Vec<(String, Result<OutputSink, String>)> =
        par_items(&primary, ctx, |_, (generator, settings), _| {
            let mut sink = OutputSink::new();
            let res = generator.generate(snapshot, settings, &mut sink).map(|()| sink);
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if let Some(cb) = progress {
                cb(n, total);
            }
            (generator.id().to_owned(), res)
        })
        .map_err(|_| "fabrication export was cancelled".to_string())?;

    let mut out = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();

    for (gen_id, res) in sinks {
        match res {
            Ok(sink) => {
                for f in sink.into_files() {
                    if let Err(e) = validate_output_filename(&f.name) {
                        errors.push(format!("{gen_id}: {e}"));
                        continue;
                    }
                    if !seen.insert(f.name.clone()) {
                        errors.push(format!("duplicate fabrication file name {}", f.name));
                        continue;
                    }
                    out.push(f);
                }
            }
            Err(e) => errors.push(format!("{gen_id}: {e}")),
        }
    }

    for (generator, settings) in off_pool {
        let mut sink = OutputSink::new();
        match generator.generate(snapshot, settings, &mut sink) {
            Ok(()) => {
                for f in sink.into_files() {
                    if let Err(e) = validate_output_filename(&f.name) {
                        errors.push(format!("{}: {e}", generator.id()));
                        continue;
                    }
                    if !seen.insert(f.name.clone()) {
                        errors.push(format!("duplicate fabrication file name {}", f.name));
                        continue;
                    }
                    out.push(f);
                }
            }
            Err(e) => errors.push(format!("{}: {e}", generator.id())),
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(cb) = progress {
            cb(n, total);
        }
    }

    for (generator, settings) in post {
        let mut job_sink = OutputSink::new();
        for f in &out {
            job_sink.push_bytes(f.name.clone(), f.bytes.clone());
        }
        let base_len = out.len();
        match generator.generate(snapshot, settings, &mut job_sink) {
            Ok(()) => {
                for f in job_sink.into_files().into_iter().skip(base_len) {
                    if let Err(e) = validate_output_filename(&f.name) {
                        errors.push(format!("{}: {e}", generator.id()));
                        continue;
                    }
                    if !seen.insert(f.name.clone()) {
                        errors.push(format!("duplicate fabrication file name {}", f.name));
                        continue;
                    }
                    out.push(f);
                }
            }
            Err(e) => errors.push(format!("{}: {e}", generator.id())),
        }
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(cb) = progress {
            cb(n, total);
        }
    }

    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let written = par_items(&out, ctx, |_, f, _| {
        let p = dir.join(&f.name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        match write_if_changed(&p, &f.bytes) {
            Ok(()) => Ok(p),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    })
    .map_err(|_| "fabrication export was cancelled".to_string())?;

    let mut files = Vec::with_capacity(written.len());
    for res in written {
        match res {
            Ok(p) => files.push(p),
            Err(e) => errors.push(e),
        }
    }
    Ok(OutputWriteReport { files, errors })
}

/// Like [`write_outputs`], scheduling tasks through `ctx`.
pub fn write_outputs_ctx<C: ticad_model::par::TaskCtx>(
    snapshot: &Snapshot,
    dir: &Path,
    registry: &Registry,
    defs: &[OutputDef],
    ctx: &C,
    progress: Option<&(dyn Fn(usize, usize) + Send + Sync)>,
) -> Result<Vec<PathBuf>, String> {
    let files = run_outputs_ctx(snapshot, registry, defs, ctx, progress)?;
    for f in &files {
        validate_output_filename(&f.name)?;
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let written = par_items(&files, ctx, |_, f, _| {
        let p = dir.join(&f.name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        match write_if_changed(&p, &f.bytes) {
            Ok(()) => Ok(p),
            Err(e) => Err(format!("{}: {e}", p.display())),
        }
    })
    .map_err(|_| "fabrication export was cancelled".to_string())?;
    written.into_iter().collect()
}

/// Natural order for references: R2 before R10.
pub(crate) fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

/// One file of the fabrication set, rendered in memory.
pub struct FabFile {
    pub name: String,
    pub text: String,
}

/// The whole fabrication set as text, in the order `write_fab` lists it, produced through the
/// generator registry.
pub fn fab_files(b: &Board, name: &str) -> Vec<FabFile> {
    let snap = Snapshot::new(Arc::new(b.clone()), name.to_string());
    let reg = Registry::with_defaults();
    let defs = default_outputs();
    run_outputs(&snap, &reg, &defs, None)
        .expect("default fabrication outputs")
        .into_iter()
        .map(|f| FabFile {
            name: f.name,
            text: String::from_utf8(f.bytes).expect("default fabrication output is UTF-8"),
        })
        .collect()
}

/// Gerbers, drill files and the KiCad-format position file, then the user-defined outputs of
/// `outputs` (BOMs, placement lists; see [`outputs`](crate::outputs)).
pub fn write_fab(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    write_fab_with(b, dir, name, &[]).map_err(std::io::Error::other)
}

pub fn write_fab_with(
    b: &Board,
    dir: &Path,
    name: &str,
    outputs: &[crate::outputs::OutputSpec],
) -> Result<Vec<PathBuf>, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut out = write_fab_core(b, dir, name).map_err(io)?;
    for spec in outputs {
        let (file, text) = crate::outputs::render_output(b, name, spec)?;
        let p = dir.join(file);
        write_if_changed(&p, text.as_bytes()).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(p);
    }
    Ok(out)
}

fn write_fab_core(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let files = fab_files(b, name);
    let mut seen = HashSet::new();
    if let Some(dup) = files.iter().find(|f| !seen.insert(f.name.as_str())) {
        return Err(std::io::Error::other(format!("duplicate fabrication file name {}", dup.name)));
    }
    let written = par_items(&files, &NoCtx, |_, f, _| {
        let p = dir.join(&f.name);
        write_if_changed(&p, f.text.as_bytes()).map(|()| p)
    })
    .expect("no cancellation");
    written.into_iter().collect()
}

/// Writes `bytes` unless the file already holds exactly those bytes, so an unchanged output keeps
/// its timestamp and downstream tools see no change.
pub(crate) fn write_if_changed(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(p).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(p, bytes)
}
