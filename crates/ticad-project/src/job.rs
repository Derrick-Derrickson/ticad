//! Output job definitions (REQ_OUT_144, REQ_OUT_145, ARCH_OUT_009): a named, ordered list of
//! generator steps kept as a TOML file, `<name>.ticad_job`, beside the board.
//!
//! ```toml
//! version = 1
//!
//! [[step]]
//! generator = "gerber"
//! source = "board"
//! variant = "Production"
//!
//! [step.params]
//! units = "mm"
//! ```
//!
//! A step with `enabled = false` is kept in the job but not run. `[overrides.<generator>]` tables
//! hold the job's own settings (see `job_settings`).
//!
//! The document itself is the store, so comments, layout and keys ticad does not know survive a
//! rewrite, and changing one parameter changes one line. The generators live above this crate, so
//! the caller describes their settings through [`JobSchemas`].

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

/// The file name extension of a job.
pub const JOB_EXT: &str = "ticad_job";

#[derive(Debug)]
pub enum JobError {
    Io(PathBuf, std::io::Error),
    /// The job file is not valid: the job's name and what is wrong.
    Format(String, String),
    BadName(String),
    Exists(PathBuf),
    Missing(PathBuf),
    /// There is no step at this position: the position and the number of steps.
    NoStep(usize, usize),
    /// A step or parameter that the generator's settings do not allow.
    Param(String),
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            JobError::Format(name, m) => write!(f, "output job `{name}`: {m}"),
            JobError::BadName(n) => write!(f, "`{n}` cannot be used as an output job name"),
            JobError::Exists(p) => write!(f, "{}: the output job exists already", p.display()),
            JobError::Missing(p) => write!(f, "{}: no such output job", p.display()),
            JobError::NoStep(n, len) => write!(f, "no step {n}: the job has {len} steps"),
            JobError::Param(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for JobError {}

/// What a step's generator reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobSource {
    #[default]
    Board,
    Panel,
    Drawing,
}

impl JobSource {
    pub fn as_str(self) -> &'static str {
        match self {
            JobSource::Board => "board",
            JobSource::Panel => "panel",
            JobSource::Drawing => "drawing",
        }
    }

    pub fn parse(s: &str) -> Option<JobSource> {
        [JobSource::Board, JobSource::Panel, JobSource::Drawing].into_iter().find(|v| v.as_str() == s)
    }
}

/// One step of a job.
#[derive(Clone, Debug, PartialEq)]
pub struct JobStep {
    /// Generator ID.
    pub generator: String,
    pub source: JobSource,
    /// Assembly variant; `None` leaves the choice to the generator (the board's active variant).
    pub variant: Option<String>,
    /// The generator's settings.
    pub params: toml::Table,
}

/// The value type of a generator setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Text,
    Bool,
    Int,
    Float,
    TextList,
    Any,
}

impl ParamKind {
    fn label(self) -> &'static str {
        match self {
            ParamKind::Text => "text",
            ParamKind::Bool => "true or false",
            ParamKind::Int => "a whole number",
            ParamKind::Float => "a number",
            ParamKind::TextList => "a list of texts",
            ParamKind::Any => "a TOML value",
        }
    }

    fn matches(self, v: &toml::Value) -> bool {
        match self {
            ParamKind::Text => v.is_str(),
            ParamKind::Bool => v.is_bool(),
            ParamKind::Int => v.is_integer(),
            ParamKind::Float => v.is_float() || v.is_integer(),
            ParamKind::TextList => v.as_array().is_some_and(|a| a.iter().all(toml::Value::is_str)),
            ParamKind::Any => true,
        }
    }
}

/// One setting a generator accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamRule {
    pub name: String,
    pub kind: ParamKind,
    pub required: bool,
}

/// The settings schemas of the available generators (ARCH_OUT_001).
pub trait JobSchemas {
    /// The settings of `generator`, or `None` if there is no such generator.
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>>;
}

/// Read typed text (a command argument) as a value of `kind`. A list is a TOML array or
/// comma-separated words; `Any` is a TOML value, or else the text itself.
pub fn parse_job_param(kind: ParamKind, text: &str) -> Result<toml::Value, JobError> {
    let value = match kind {
        ParamKind::Text => Some(toml::Value::String(text.to_owned())),
        ParamKind::Bool => text.trim().parse().ok().map(toml::Value::Boolean),
        ParamKind::Int => text.trim().parse().ok().map(toml::Value::Integer),
        ParamKind::Float => text.trim().parse::<f64>().ok().filter(|f| f.is_finite()).map(toml::Value::Float),
        ParamKind::TextList if text.trim_start().starts_with('[') => toml_literal(text).filter(|v| kind.matches(v)),
        ParamKind::TextList => Some(toml::Value::Array(
            text.split(',').map(str::trim).filter(|w| !w.is_empty()).map(|w| toml::Value::String(w.to_owned())).collect(),
        )),
        // A broken list or table must not be stored as a text: a command line that drops the
        // double quotes of `[["Ref", "{refs}"]]` would otherwise pass unnoticed.
        ParamKind::Any if text.trim_start().starts_with(['[', '{']) => toml_literal(text),
        ParamKind::Any => Some(toml_literal(text).unwrap_or_else(|| toml::Value::String(text.to_owned()))),
    };
    value.ok_or_else(|| JobError::Param(format!("`{text}` is not {}", kind.label())))
}

fn toml_literal(text: &str) -> Option<toml::Value> {
    let mut t = format!("v = {text}").parse::<toml::Table>().ok()?;
    if t.len() == 1 { t.remove("v") } else { None }
}

pub(crate) fn check_value(rules: &[ParamRule], generator: &str, key: &str, value: &toml::Value) -> Result<(), JobError> {
    let fail = |m| Err(JobError::Param(m));
    if key == "variant" {
        return fail("give the variant as the step's variant, not as a parameter".into());
    }
    match rules.iter().find(|r| r.name == key) {
        None => fail(format!("unknown parameter `{key}` for generator `{generator}`")),
        Some(r) if !r.kind.matches(value) => fail(format!("parameter `{key}` expects {}", r.kind.label())),
        Some(_) => Ok(()),
    }
}

pub(crate) fn rules_of(schemas: &dyn JobSchemas, generator: &str) -> Result<Vec<ParamRule>, JobError> {
    schemas.rules(generator).ok_or_else(|| JobError::Param(format!("unknown generator `{generator}`")))
}

/// Check a whole new step. A required setting may also be one of the job's `overrides`.
fn check_step(step: &JobStep, schemas: &dyn JobSchemas, overrides: &toml::Table) -> Result<(), JobError> {
    let rules = rules_of(schemas, &step.generator)?;
    for (k, v) in &step.params {
        check_value(&rules, &step.generator, k, v)?;
    }
    match rules.iter().find(|r| r.required && !step.params.contains_key(&r.name) && !overrides.contains_key(&r.name)) {
        Some(r) => Err(JobError::Param(format!("missing required parameter `{}` for generator `{}`", r.name, step.generator))),
        None => Ok(()),
    }
}

pub(crate) fn edit_value(v: &toml::Value) -> Result<toml_edit::Value, JobError> {
    v.to_string().parse().map_err(|e: toml_edit::TomlError| JobError::Param(e.to_string()))
}

/// Set `key`, keeping the comment and spacing of a value it replaces. A new key goes in sorted
/// place when the table is sorted, and at the end of a table someone ordered by hand.
pub(crate) fn put(table: &mut dyn TableLike, key: &str, mut value: toml_edit::Value) {
    if let Some(item) = table.get_mut(key) {
        if let Some(old) = item.as_value() {
            *value.decor_mut() = old.decor().clone();
        }
        *item = Item::Value(value);
        return;
    }
    let sorted = table.iter().map(|(k, _)| k).is_sorted();
    table.insert(key, Item::Value(value));
    if sorted {
        table.sort_values();
    }
}

/// The place of the first table in `item`. An implicit table (`[a.b]` without `[a]`) has no place of
/// its own: it is where its first child is.
fn first_place(item: &Item) -> usize {
    match item {
        Item::Table(t) => t.position().unwrap_or_else(|| t.iter().map(|(_, i)| first_place(i)).min().unwrap_or(usize::MAX)),
        Item::ArrayOfTables(a) => a.iter().filter_map(Table::position).min().unwrap_or(usize::MAX),
        _ => usize::MAX,
    }
}

/// Give every table its place in the file, following the order of the document tree: the writer
/// orders tables by these places, not by their order in an array.
fn renumber(table: &mut Table, next: &mut usize) {
    let mut children: Vec<(usize, String)> = table
        .iter()
        .filter(|(_, i)| i.is_table() || i.is_array_of_tables())
        .map(|(k, i)| (first_place(i), k.to_owned()))
        .collect();
    children.sort_by_key(|c| c.0);
    for (_, key) in children {
        match table.get_mut(&key) {
            Some(Item::Table(t)) => {
                t.set_position(*next);
                *next += 1;
                renumber(t, next);
            }
            Some(Item::ArrayOfTables(a)) => {
                for t in a.iter_mut() {
                    t.set_position(*next);
                    *next += 1;
                    renumber(t, next);
                }
            }
            _ => {}
        }
    }
}

/// Check the parts of a step that ticad reads; everything else is left alone.
fn check_shape(t: &Table) -> Result<(), String> {
    if t.get("generator").and_then(Item::as_str).is_none_or(str::is_empty) {
        return Err("a step needs a `generator` text".into());
    }
    if let Some(s) = t.get("source")
        && s.as_str().and_then(JobSource::parse).is_none()
    {
        return Err("`source` must be \"board\", \"panel\" or \"drawing\"".into());
    }
    if t.get("variant").is_some_and(|v| v.as_str().is_none()) {
        return Err("`variant` must be a text".into());
    }
    if t.get("params").is_some_and(|p| p.as_table_like().is_none()) {
        return Err("`params` must be a table".into());
    }
    if t.get("enabled").is_some_and(|v| v.as_bool().is_none()) {
        return Err("`enabled` must be true or false".into());
    }
    Ok(())
}

/// The values of `table`, without their layout.
pub(crate) fn plain_table(table: &dyn TableLike) -> toml::Table {
    table
        .iter()
        .filter_map(|(k, item)| {
            let v = item.clone().into_value().ok()?;
            Some((k.to_owned(), toml_literal(&v.to_string())?))
        })
        .collect()
}

fn read_step(t: &Table) -> JobStep {
    let text = |k: &str| t.get(k).and_then(Item::as_str);
    let params = t.get("params").and_then(Item::as_table_like).map(plain_table).unwrap_or_default();
    JobStep {
        generator: text("generator").unwrap_or_default().to_owned(),
        source: text("source").and_then(JobSource::parse).unwrap_or_default(),
        variant: text("variant").map(str::to_owned),
        params,
    }
}

/// `v` written the same way whatever order its tables keep their keys in.
fn canonical(v: &toml::Value, out: &mut String) {
    match v {
        toml::Value::Table(t) => {
            let mut entries: Vec<_> = t.iter().collect();
            entries.sort_by_key(|e| e.0);
            out.push('{');
            for (key, value) in entries {
                out.push_str(&format!("{key:?}="));
                canonical(value, out);
                out.push(',');
            }
            out.push('}');
        }
        toml::Value::Array(a) => {
            out.push('[');
            for value in a {
                canonical(value, out);
                out.push(',');
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

fn check_name(name: &str) -> Result<(), JobError> {
    let bad = name.trim() != name
        || name.is_empty()
        || name.starts_with('.')
        || name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c));
    if bad { Err(JobError::BadName(name.to_owned())) } else { Ok(()) }
}

/// An output job. Steps are numbered from 1, in the order they run.
#[derive(Clone, Debug)]
pub struct Job {
    name: String,
    pub(crate) doc: DocumentMut,
    /// The file as read, written back byte for byte while nothing has changed.
    original: Option<String>,
    crlf: bool,
}

impl Job {
    /// An empty job.
    pub fn new(name: &str) -> Result<Job, JobError> {
        check_name(name)?;
        let mut doc = DocumentMut::new();
        doc.insert("version", toml_edit::value(1));
        Ok(Job { name: name.to_owned(), doc, original: None, crlf: false })
    }

    /// The job `name` from the text of its file.
    pub fn parse(name: &str, text: &str) -> Result<Job, JobError> {
        check_name(name)?;
        let bad = |m: String| JobError::Format(name.to_owned(), m);
        let doc: DocumentMut = text.replace("\r\n", "\n").parse().map_err(|e: toml_edit::TomlError| bad(e.to_string()))?;
        // A later format must not be read, and then rewritten, under the rules of this one.
        if let Some(v) = doc.get("version").filter(|v| v.as_integer() != Some(1)) {
            let v = v.clone().into_value().map(|v| v.decorated("", "").to_string()).unwrap_or_default();
            return Err(bad(format!("unsupported job file version {v}")));
        }
        match doc.get("step") {
            None => {}
            Some(Item::ArrayOfTables(a)) => a.iter().try_for_each(check_shape).map_err(bad)?,
            Some(_) => return Err(bad("write each step as a [[step]] table".into())),
        }
        crate::job_settings::check_overrides(&doc).map_err(|m| bad(m.into()))?;
        Ok(Job { name: name.to_owned(), doc, original: Some(text.to_owned()), crlf: text.contains("\r\n") })
    }

    /// The file of the job `name` in the project directory `dir`.
    pub fn path(dir: &Path, name: &str) -> Result<PathBuf, JobError> {
        check_name(name)?;
        Ok(dir.join(format!("{name}.{JOB_EXT}")))
    }

    pub fn load(dir: &Path, name: &str) -> Result<Job, JobError> {
        let path = Job::path(dir, name)?;
        match std::fs::read_to_string(&path) {
            Ok(text) => Job::parse(name, &text).map_err(|e| match e {
                JobError::Format(name, m) => JobError::Format(name, format!("{}: {m}", path.display())),
                other => other,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(JobError::Missing(path)),
            Err(e) => Err(JobError::Io(path, e)),
        }
    }

    /// Write the job into `dir`, replacing its file in one step.
    pub fn save(&self, dir: &Path) -> Result<PathBuf, JobError> {
        let path = Job::path(dir, &self.name)?;
        match crate::project::write_atomic(&path, &self.to_text()) {
            Ok(()) => Ok(path),
            Err(e) => Err(JobError::Io(path, std::io::Error::other(e.to_string()))),
        }
    }

    /// Like [`Job::save`], but refuses to replace an existing file.
    pub fn create(&self, dir: &Path) -> Result<PathBuf, JobError> {
        let path = Job::path(dir, &self.name)?;
        if path.exists() {
            return Err(JobError::Exists(path));
        }
        self.save(dir)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The text of the job file.
    pub fn to_text(&self) -> String {
        match &self.original {
            Some(t) => t.clone(),
            None if self.crlf => self.doc.to_string().replace('\n', "\r\n"),
            None => self.doc.to_string(),
        }
    }

    pub fn steps(&self) -> Vec<JobStep> {
        self.tables().map(read_step).collect()
    }

    fn tables(&self) -> impl Iterator<Item = &Table> {
        self.doc.get("step").and_then(Item::as_array_of_tables).into_iter().flat_map(ArrayOfTables::iter)
    }

    /// The index of step `n`, counting from 1.
    fn index(&self, n: usize) -> Result<usize, JobError> {
        let len = self.tables().count();
        if (1..=len).contains(&n) { Ok(n - 1) } else { Err(JobError::NoStep(n, len)) }
    }

    fn table_mut(&mut self, n: usize) -> Result<&mut Table, JobError> {
        let i = self.index(n)?;
        let len = self.tables().count();
        self.doc
            .get_mut("step")
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|a| a.get_mut(i))
            .ok_or(JobError::NoStep(n, len))
    }

    /// Note a change: the text is written from the document from now on.
    pub(crate) fn changed(&mut self) {
        self.original = None;
    }

    /// Replace the list of steps with `tables`, in this order.
    fn set_tables(&mut self, tables: Vec<Table>) {
        // The array keeps its place among the other top level tables; a new one goes at the end.
        let place = self.tables().filter_map(Table::position).min().unwrap_or(usize::MAX / 2);
        // The first table of a file has no blank line above it; every other table has one.
        let at_top = !self.doc.iter().any(|(k, i)| i.is_value() || (k != "step" && first_place(i) < place));
        let mut array = ArrayOfTables::new();
        for (i, mut t) in tables.into_iter().enumerate() {
            let prefix = t.decor().prefix().and_then(|p| p.as_str()).map(str::to_owned);
            if let Some(p) = prefix {
                let p = p.trim_start_matches('\n');
                let gap = if i == 0 && at_top { "" } else { "\n" };
                t.decor_mut().set_prefix(format!("{gap}{p}"));
            }
            t.set_position(place + i);
            array.push(t);
        }
        self.doc.insert("step", Item::ArrayOfTables(array));
        // Only a change to the list moves tables; other changes leave the layout as it is.
        renumber(self.doc.as_table_mut(), &mut 0);
        self.changed();
    }

    /// Add `step` as step number `at`, or at the end. It is checked against its generator's
    /// settings first.
    pub fn add_step(&mut self, step: JobStep, at: Option<usize>, schemas: &dyn JobSchemas) -> Result<(), JobError> {
        check_step(&step, schemas, &self.overrides(&step.generator))?;
        let mut tables: Vec<Table> = self.tables().cloned().collect();
        let at = at.unwrap_or(tables.len() + 1);
        if !(1..=tables.len() + 1).contains(&at) {
            return Err(JobError::NoStep(at, tables.len()));
        }
        let mut t = Table::new();
        t.insert("generator", toml_edit::value(step.generator));
        t.insert("source", toml_edit::value(step.source.as_str()));
        if let Some(v) = step.variant {
            t.insert("variant", toml_edit::value(v));
        }
        if !step.params.is_empty() {
            let mut keys: Vec<&String> = step.params.keys().collect();
            keys.sort();
            let mut params = Table::new();
            for k in keys {
                params.insert(k, Item::Value(edit_value(&step.params[k])?));
            }
            t.insert("params", Item::Table(params));
        }
        t.decor_mut().set_prefix("\n");
        tables.insert(at - 1, t);
        self.set_tables(tables);
        Ok(())
    }

    pub fn remove_step(&mut self, n: usize) -> Result<(), JobError> {
        let i = self.index(n)?;
        let mut tables: Vec<Table> = self.tables().cloned().collect();
        tables.remove(i);
        self.set_tables(tables);
        Ok(())
    }

    /// Move step `from` so that it becomes step `to`.
    pub fn move_step(&mut self, from: usize, to: usize) -> Result<(), JobError> {
        let (i, j) = (self.index(from)?, self.index(to)?);
        if i != j {
            let mut tables: Vec<Table> = self.tables().cloned().collect();
            let t = tables.remove(i);
            tables.insert(j, t);
            self.set_tables(tables);
        }
        Ok(())
    }

    /// Whether step `n`, counted from 1, is run.
    pub fn enabled(&self, n: usize) -> bool {
        n.checked_sub(1).and_then(|i| self.tables().nth(i)).and_then(|t| t.get("enabled")).and_then(Item::as_bool).unwrap_or(true)
    }

    /// A mark of what step `n` generates and under which names: its generator, source, variant,
    /// parameters and templates, and the job's overrides and templates, but not its place in the
    /// job or whether it is enabled. The output record keeps it, to tell which step wrote a file.
    pub fn step_fingerprint(&self, n: usize) -> Option<String> {
        let step = read_step(self.tables().nth(n.checked_sub(1)?)?);
        let mut of = format!("{:?}\n{}\n{:?}\n", step.generator, step.source.as_str(), step.variant);
        canonical(&toml::Value::Table(step.params), &mut of);
        canonical(&toml::Value::Table(self.overrides(&step.generator)), &mut of);
        for at in [Some(n), None] {
            for key in ["output_path", "file_name"] {
                of.push_str(&format!("\n{:?}", self.text_at(at, key)));
            }
        }
        Some(Sha256::digest(of.as_bytes()).iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn set_enabled(&mut self, n: usize, enabled: bool) -> Result<(), JobError> {
        let t = self.table_mut(n)?;
        if !enabled {
            put(t, "enabled", false.into());
        } else if t.remove("enabled").is_none() {
            return Ok(());
        }
        self.changed();
        Ok(())
    }

    /// The text `key` of step `step`, or with `None` of the job itself.
    pub(crate) fn text_at(&self, step: Option<usize>, key: &str) -> Option<String> {
        let item = match step {
            Some(n) => n.checked_sub(1).and_then(|i| self.tables().nth(i))?.get(key),
            None => self.doc.get(key),
        };
        item.and_then(Item::as_str).map(str::to_owned)
    }

    pub(crate) fn set_text_at(&mut self, step: Option<usize>, key: &str, value: &str) -> Result<(), JobError> {
        let table = match step {
            Some(n) => self.table_mut(n)?,
            None => self.doc.as_table_mut(),
        };
        put(table, key, value.into());
        self.changed();
        Ok(())
    }

    /// Give the job another name: its file is `<name>.ticad_job`.
    pub(crate) fn rename(&mut self, name: &str) -> Result<(), JobError> {
        check_name(name)?;
        name.clone_into(&mut self.name);
        Ok(())
    }

    pub fn set_source(&mut self, n: usize, source: JobSource) -> Result<(), JobError> {
        put(self.table_mut(n)?, "source", source.as_str().into());
        self.changed();
        Ok(())
    }

    pub fn set_variant(&mut self, n: usize, variant: Option<&str>) -> Result<(), JobError> {
        let t = self.table_mut(n)?;
        match variant {
            Some(v) => put(t, "variant", v.into()),
            None => {
                t.remove("variant");
            }
        }
        self.changed();
        Ok(())
    }

    /// Set one parameter of step `n`, or with `None` remove it. Only that parameter is checked,
    /// so keys ticad does not know stay usable beside it.
    pub fn set_param(&mut self, n: usize, key: &str, value: Option<toml::Value>, schemas: &dyn JobSchemas) -> Result<(), JobError> {
        let generator = read_step(self.table_mut(n)?).generator;
        match value {
            Some(v) => {
                check_value(&rules_of(schemas, &generator)?, &generator, key, &v)?;
                let v = edit_value(&v)?;
                let t = self.table_mut(n)?;
                let params = t.entry("params").or_insert_with(|| Item::Table(Table::new()));
                if let Some(p) = params.as_table_like_mut() {
                    put(p, key, v);
                }
            }
            None => {
                let required = schemas.rules(&generator).is_some_and(|r| r.iter().any(|r| r.required && r.name == key));
                if required && !self.overrides(&generator).contains_key(key) {
                    return Err(JobError::Param(format!("parameter `{key}` is required by generator `{generator}`")));
                }
                let t = self.table_mut(n)?;
                let Some(p) = t.get_mut("params").and_then(Item::as_table_like_mut) else {
                    return Err(JobError::Param(format!("step {n} has no parameter `{key}`")));
                };
                if p.remove(key).is_none() {
                    return Err(JobError::Param(format!("step {n} has no parameter `{key}`")));
                }
                if p.is_empty() {
                    t.remove("params");
                }
            }
        }
        self.changed();
        Ok(())
    }
}
