//! `[[simulator]]` entries of `ticad.toml` (ARCH_SIG_005). A simulator is user configuration:
//! none is built in, so an empty configuration lists none.
//!
//! ```toml
//! [[simulator]]
//! name = "fake"
//! kind = "dc_drop"          # signal_integrity, dc_drop, plane_impedance or thermal
//! format = "ipc2581"        # export format
//! options = { units = "mm" }
//! command = ["fake-solver", "--in={export}", "--work={run_dir}"]
//! result = "{run_dir}/limits.csv"
//! ```
//!
//! `command` is an argument vector, never a shell line: each element stays one argument after
//! its placeholders are replaced. `{{` and `}}` are literal braces.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use serde::Deserialize;

/// What a simulator analyses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimKind {
    SignalIntegrity,
    DcDrop,
    PlaneImpedance,
    Thermal,
}

/// A value ticad supplies when it starts a simulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// `{export}`: the path of the exported data.
    Export,
    /// `{run_dir}`: the folder of this run.
    RunDir,
    /// `{project}`: the design name.
    Project,
    /// `{revision}`: the design revision.
    Revision,
}

impl Placeholder {
    fn from_name(name: &str) -> Option<Placeholder> {
        match name {
            "export" => Some(Placeholder::Export),
            "run_dir" => Some(Placeholder::RunDir),
            "project" => Some(Placeholder::Project),
            "revision" => Some(Placeholder::Revision),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Placeholder(Placeholder),
}

/// One argument (or path) with its placeholders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Template(Vec<Part>);

impl Template {
    pub fn parse(text: &str) -> Result<Template, String> {
        let mut parts = Vec::new();
        let mut plain = String::new();
        let mut rest = text;
        while let Some(i) = rest.find(['{', '}']) {
            plain.push_str(&rest[..i]);
            let tail = &rest[i..];
            if tail.starts_with("{{") || tail.starts_with("}}") {
                plain.push_str(&tail[..1]);
                rest = &tail[2..];
                continue;
            }
            let end = match tail.strip_prefix('{').and_then(|t| t.find(['{', '}']).map(|j| (t, j))) {
                Some((t, j)) if t[j..].starts_with('}') => j,
                _ => return Err(format!("unmatched brace in `{text}`")),
            };
            let name = &tail[1..=end];
            let p = Placeholder::from_name(name).ok_or_else(|| format!("unknown placeholder `{{{name}}}` in `{text}`"))?;
            if !plain.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut plain)));
            }
            parts.push(Part::Placeholder(p));
            rest = &tail[end + 2..];
        }
        plain.push_str(rest);
        if !plain.is_empty() {
            parts.push(Part::Text(plain));
        }
        Ok(Template(parts))
    }

    pub fn parts(&self) -> &[Part] {
        &self.0
    }

    /// The text with every placeholder replaced by `value`. Paths need not be UTF-8.
    pub fn expand(&self, value: impl Fn(Placeholder) -> OsString) -> OsString {
        let mut out = OsString::new();
        for part in &self.0 {
            match part {
                Part::Text(t) => out.push(OsStr::new(t)),
                Part::Placeholder(p) => out.push(value(*p)),
            }
        }
        out
    }
}

/// One configured simulator.
#[derive(Clone, Debug, PartialEq)]
pub struct Simulator {
    pub name: String,
    pub kind: SimKind,
    /// The export format the tool reads.
    pub format: String,
    /// Options passed to the exporter.
    pub options: toml::Table,
    /// The program and its arguments.
    pub command: Vec<Template>,
    /// A result file to load when the run ends.
    pub result: Option<Template>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

#[derive(Deserialize)]
struct Doc {
    #[serde(default)]
    simulator: Vec<Raw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: String,
    kind: SimKind,
    format: String,
    #[serde(default)]
    options: toml::Table,
    command: Vec<String>,
    result: Option<String>,
}

/// The simulators of a `ticad.toml` text, in file order. Other tables are ignored.
pub fn parse_simulators(src: &str) -> Result<Vec<Simulator>, ConfigError> {
    let doc: Doc = toml::from_str(src).map_err(|e| ConfigError(e.to_string()))?;
    let mut names = HashSet::new();
    let mut out = Vec::with_capacity(doc.simulator.len());
    for (i, raw) in doc.simulator.into_iter().enumerate() {
        let name = raw.name.trim().to_owned();
        if name.is_empty() {
            return Err(ConfigError(format!("[[simulator]] #{} has an empty name", i + 1)));
        }
        let bad = |what: String| ConfigError(format!("simulator `{name}`: {what}"));
        if !names.insert(name.clone()) {
            return Err(bad("the name is used twice".into()));
        }
        let format = raw.format.trim().to_owned();
        if format.is_empty() {
            return Err(bad("the export format is empty".into()));
        }
        if raw.command.first().is_none_or(|p| p.trim().is_empty()) {
            return Err(bad("`command` names no program".into()));
        }
        let command = raw.command.iter().map(|a| Template::parse(a)).collect::<Result<Vec<_>, _>>().map_err(bad)?;
        let result = raw.result.as_deref().map(Template::parse).transpose().map_err(bad)?;
        out.push(Simulator { name, kind: raw.kind, format, options: raw.options, command, result });
    }
    Ok(out)
}

/// The simulators of the `ticad.toml` at `path`; a missing file lists none.
pub fn load_simulators(path: &Path) -> Result<Vec<Simulator>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(src) => parse_simulators(&src).map_err(|e| ConfigError(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(ConfigError(format!("{}: {e}", path.display()))),
    }
}
