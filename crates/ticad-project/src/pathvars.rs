//! Path variables (REQ_UI_223, ARCH_IO_002). A library or model path may start with `${NAME}`;
//! the name is looked up in this order: `KIPRJMOD` (the project directory, fixed), the
//! project's `[paths]` table in `ticad.toml`, the user configuration's `[paths]` table, then the
//! environment. Writing a path back does the reverse for the project and user variables, so a
//! design file never holds this machine's absolute path for a path under a variable.

use crate::{Project, ProjectError};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The variable that always names the project directory.
pub const PROJECT_DIR_VAR: &str = "KIPRJMOD";

/// Nesting limit for variables whose values use other variables.
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathVarError {
    /// `${name}` is defined by none of the project, the user configuration or the environment.
    Undefined { name: String, path: String },
    /// A variable's value refers back to variables in a loop or too deeply.
    Cycle { name: String, path: String },
}

impl std::fmt::Display for PathVarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PathVarError::Undefined { name, path } => write!(f, "path variable ${{{name}}} is not defined (in {path})"),
            PathVarError::Cycle { name, path } => write!(f, "path variable ${{{name}}} refers to itself (in {path})"),
        }
    }
}
impl std::error::Error for PathVarError {}

/// Internal failure: the variable name only; the caller adds the whole path.
enum Fail {
    Undefined(String),
    Cycle(String),
}

/// The variables visible to one design on one machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathVars {
    /// Project directory for `${KIPRJMOD}`; an empty path leaves that variable undefined.
    project_dir: PathBuf,
    /// `[paths]` of the design's `ticad.toml`.
    project: BTreeMap<String, String>,
    /// `[paths]` of the user configuration.
    user: BTreeMap<String, String>,
}

/// The `[paths]` string values of a `ticad.toml` table; other values are ignored.
pub fn vars_from_table(t: &toml::Table) -> BTreeMap<String, String> {
    t.get("paths").and_then(toml::Value::as_table).into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned()))).collect()
}

/// The `[paths]` table of a user configuration file. A missing file means no variables.
pub fn read_user_vars(path: &Path) -> Result<BTreeMap<String, String>, ProjectError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(ProjectError::Io(path.to_owned(), e)),
    };
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| ProjectError::Toml(path.to_owned(), e.to_string()))?;
    Ok(vars_from_table(&table))
}

impl PathVars {
    pub fn new(project_dir: impl Into<PathBuf>, project: BTreeMap<String, String>, user: BTreeMap<String, String>) -> PathVars {
        PathVars { project_dir: project_dir.into(), project, user }
    }

    /// The variables of an open design, with the user configuration's.
    pub fn for_project(project: &Project, user: BTreeMap<String, String>) -> PathVars {
        PathVars::new(project.dir(), vars_from_table(project.config()), user)
    }

    /// Expand `${NAME}` in `s` with the process environment as the last source.
    pub fn resolve_path(&self, s: &str) -> Result<PathBuf, PathVarError> {
        self.resolve_path_with_env(s, |n| std::env::var(n).ok())
    }

    /// Expand `${NAME}` in `s`; `env` supplies the environment (tests and callers with a
    /// fallback of their own). An unclosed `${` is kept as text.
    pub fn resolve_path_with_env(&self, s: &str, env: impl Fn(&str) -> Option<String>) -> Result<PathBuf, PathVarError> {
        self.expand(s, &env, 0).map(PathBuf::from).map_err(|f| match f {
            Fail::Undefined(name) => PathVarError::Undefined { name, path: s.to_owned() },
            Fail::Cycle(name) => PathVarError::Cycle { name, path: s.to_owned() },
        })
    }

    fn expand(&self, s: &str, env: &dyn Fn(&str) -> Option<String>, depth: usize) -> Result<String, Fail> {
        let mut out = String::new();
        let mut rest = s;
        while let Some(i) = rest.find("${") {
            out.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('}') else { break };
            out.push_str(&self.value(&rest[i + 2..i + j], env, depth)?);
            rest = &rest[i + j + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn value(&self, name: &str, env: &dyn Fn(&str) -> Option<String>, depth: usize) -> Result<String, Fail> {
        if name == PROJECT_DIR_VAR {
            return match self.project_dir.as_os_str().is_empty() {
                true => Err(Fail::Undefined(name.to_owned())),
                false => Ok(self.project_dir.display().to_string()),
            };
        }
        if depth >= MAX_DEPTH {
            return Err(Fail::Cycle(name.to_owned()));
        }
        if let Some(v) = self.project.get(name).or_else(|| self.user.get(name)) {
            return self.expand(v, env, depth + 1);
        }
        env(name).ok_or_else(|| Fail::Undefined(name.to_owned()))
    }

    /// Write `p` in variable form: the longest `KIPRJMOD`, project or user value that is a
    /// leading part of `p` is replaced by its `${NAME}`. Environment variables are not used,
    /// since they differ between machines. A path under no such value is returned unchanged.
    pub fn unresolve_path(&self, p: &Path) -> String {
        // Candidates in precedence order; on equal length the earlier one wins.
        let mut anchors: Vec<(String, PathBuf)> = Vec::new();
        if !self.project_dir.as_os_str().is_empty() {
            anchors.push((PROJECT_DIR_VAR.to_owned(), self.project_dir.clone()));
        }
        let no_env = |_: &str| -> Option<String> { None };
        // The names `resolve_path` would actually look up in the tables: `KIPRJMOD` never is, and
        // a project entry hides a user entry of the same name.
        let project_entries = self.project.iter().filter(|(name, _)| name.as_str() != PROJECT_DIR_VAR);
        let user_entries = self.user.iter().filter(|(name, _)| name.as_str() != PROJECT_DIR_VAR && !self.project.contains_key(name.as_str()));
        for (name, v) in project_entries.chain(user_entries) {
            if let Ok(base) = self.expand(v, &no_env, 1) {
                if !base.is_empty() {
                    anchors.push((name.clone(), PathBuf::from(base)));
                }
            }
        }
        let mut best: Option<(usize, String, PathBuf)> = None;
        for (name, base) in anchors {
            let Ok(rest) = p.strip_prefix(&base) else { continue };
            let n = base.components().count();
            if best.as_ref().is_none_or(|b| n > b.0) {
                best = Some((n, name, rest.to_path_buf()));
            }
        }
        match best {
            None => p.display().to_string(),
            Some((_, name, rest)) => {
                let tail: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                let mut s = format!("${{{name}}}");
                for part in tail {
                    s.push('/');
                    s.push_str(&part);
                }
                s
            }
        }
    }
}
