//! Bulk remapping of 3D model paths (T4.034, REQ_BRD_192, REQ_LIB_119, ARCH_3D_002).
//!
//! A footprint names its 3D models by path, usually relative to a variable
//! (`${KICAD10_3DMODEL_DIR}/...`). [`board_refs`] and [`library_refs`] list those paths and say
//! whether each resolves; [`plan`] turns a list of [`Rule`]s into the changes to make. A dry run
//! reports the plan, and [`apply_to_board`] or [`apply_to_library`] writes the same plan. Rules
//! rewrite the path as written, so a variable stays a variable. No model file is read, moved or
//! fetched: only its existence is tested.

use crate::library::{user_vars, LibError};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_model::netclass::Regex;
use ticad_model::Board;
use ticad_project::{vars_from_table, PathVars, Project};
use ticad_sexpr::{FormatMode, Sexpr};

/// The scheme of a model stored inside the board or footprint file.
const EMBEDDED: &str = "kicad-embed://";

/// One rewrite rule, matched against the path as written in the file.
#[derive(Clone, Debug)]
pub enum Rule {
    /// Replace a leading piece of text.
    Prefix { from: String, to: String },
    /// Replace the first match of a regular expression; `$1`..`$9` in `to` are its groups.
    Pattern { re: Regex, to: String },
    /// Move everything under one library directory to another. Matches whole path components.
    Library { from: String, to: String },
    /// Replace references to the variable `from` (`${from}` or `$(from)`). `to` is another
    /// variable's name, or a path when it is not a bare name.
    Variable { from: String, to: String },
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn slashes(s: &str) -> String {
    s.replace('\\', "/")
}

impl Rule {
    /// Parse `kind:OLD=NEW`, where kind is `prefix`, `pattern`, `library` or `var`. OLD ends at
    /// the first `=`.
    pub fn parse(text: &str) -> Result<Rule, String> {
        let bad = |why: &str| format!("bad rule `{}`: {why}", text.trim());
        let (kind, rest) = text.trim().split_once(':').ok_or_else(|| bad("write kind:OLD=NEW"))?;
        let (from, to) = rest.split_once('=').ok_or_else(|| bad("write kind:OLD=NEW"))?;
        let (from, to) = (from.to_owned(), to.to_owned());
        if from.is_empty() {
            return Err(bad("OLD is empty"));
        }
        match kind {
            "prefix" => Ok(Rule::Prefix { from, to }),
            "pattern" => Ok(Rule::Pattern { re: Regex::new(&from).map_err(|e| bad(&e))?, to }),
            "library" => Ok(Rule::Library { from, to }),
            "var" => {
                if !is_name(&from) {
                    return Err(bad("OLD is a variable name, without ${}"));
                }
                Ok(Rule::Variable { from, to })
            }
            _ => Err(bad("the kind is prefix, pattern, library or var")),
        }
    }

    /// The rewritten path, or `None` when the rule does not match, would change nothing or would
    /// leave no path at all.
    pub fn apply(&self, path: &str) -> Option<String> {
        let new = match self {
            Rule::Prefix { from, to } => format!("{to}{}", path.strip_prefix(from.as_str())?),
            Rule::Pattern { re, to } => replace_first(re, path, to)?,
            Rule::Library { from, to } => {
                let norm = slashes(path);
                let rest = norm.strip_prefix(slashes(from).trim_end_matches('/'))?.strip_prefix('/')?;
                format!("{}/{rest}", to.trim_end_matches(['/', '\\']))
            }
            Rule::Variable { from, to } => {
                let new = if is_name(to) { format!("${{{to}}}") } else { to.clone() };
                path.replace(&format!("${{{from}}}"), &new).replace(&format!("$({from})"), &new)
            }
        };
        (new != path && !new.is_empty()).then_some(new)
    }
}

fn replace_first(re: &Regex, text: &str, to: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let caps = re.find_at(&chars, 0)?;
    let (start, end) = caps[0]?;
    let mut out: String = chars[..start].iter().collect();
    let mut rest = to.chars().peekable();
    while let Some(c) = rest.next() {
        match (c, rest.peek().and_then(|d| d.to_digit(10))) {
            ('$', Some(n)) => {
                rest.next();
                if let Some((a, b)) = caps[n as usize] {
                    out.extend(&chars[a..b]);
                }
            }
            _ => out.push(c),
        }
    }
    out.extend(&chars[end..]);
    Some(out)
}

/// Parse a `;`-separated list of rules (see [`Rule::parse`]).
pub fn parse_rules(text: &str) -> Result<Vec<Rule>, String> {
    text.split(';').map(str::trim).filter(|r| !r.is_empty()).map(Rule::parse).collect()
}

/// Whether a model path leads to a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Found(PathBuf),
    /// Stored inside the board or footprint file.
    Embedded,
    /// The path expands, but no file is there.
    Missing(PathBuf),
    /// A variable in the path is undefined or refers to itself.
    Unresolved(String),
}

impl Status {
    pub fn resolves(&self) -> bool {
        matches!(self, Status::Found(_) | Status::Embedded)
    }
}

/// KiCad's 3D model directory variables default to the system's share directory when unset.
fn model_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .or_else(|| (name.starts_with("KICAD") && name.ends_with("_3DMODEL_DIR")).then(|| ticad_platform::kicad_3dmodel_dir().to_string_lossy().into_owned()))
}

/// Expands model paths with the project's, the user's and the environment's variables.
pub struct ModelPathResolver {
    vars: PathVars,
    base: PathBuf,
}

impl ModelPathResolver {
    /// The resolver of a board: relative paths and `${KIPRJMOD}` are taken from its directory.
    pub fn for_board(board: Option<&Path>) -> ModelPathResolver {
        let base = board
            .and_then(|b| std::fs::canonicalize(b).ok())
            .and_then(|b| b.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        let project = board.and_then(|b| Project::open_lenient(b).ok()).map(|p| vars_from_table(p.config())).unwrap_or_default();
        ModelPathResolver { vars: PathVars::new(base.clone(), project, user_vars().0), base }
    }

    /// `path` with its variables expanded; a relative result is under the board's directory.
    pub fn expand(&self, path: &str) -> Result<PathBuf, String> {
        // KiCad's older `$(VAR)` form means `${VAR}`.
        let mut text = path.to_owned();
        while let Some(i) = text.find("$(") {
            let Some(j) = text[i..].find(')') else { break };
            text.replace_range(i + j..=i + j, "}");
            text.replace_range(i + 1..i + 2, "{");
        }
        let p = self.vars.resolve_path_with_env(&text, model_env).map_err(|e| e.to_string())?;
        Ok(if p.is_relative() { self.base.join(p) } else { p })
    }

    pub fn status(&self, path: &str) -> Status {
        if path.starts_with(EMBEDDED) {
            return Status::Embedded;
        }
        match self.expand(path) {
            Ok(p) if p.is_file() => Status::Found(p),
            Ok(p) => Status::Missing(p),
            Err(e) => Status::Unresolved(e),
        }
    }
}

/// One 3D model reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRef {
    /// The footprint's reference designator, or the library item's name.
    pub owner: String,
    /// The footprint's uuid, or the library item's name.
    pub key: String,
    /// Which of the footprint's models this is, from 0.
    pub index: usize,
    pub path: String,
    pub status: Status,
}

/// One rewrite of one model reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub owner: String,
    pub key: String,
    pub index: usize,
    pub old: String,
    pub new: String,
    /// Whether the new path resolves.
    pub status: Status,
}

fn refs_of<'a>(owner: &'a str, key: &'a str, paths: &'a [String], resolver: &'a ModelPathResolver) -> impl Iterator<Item = ModelRef> + 'a {
    paths.iter().enumerate().filter(|(_, p)| !p.is_empty()).map(move |(index, p)| ModelRef {
        owner: owner.to_owned(),
        key: key.to_owned(),
        index,
        path: p.clone(),
        status: resolver.status(p),
    })
}

/// Every 3D model reference of the board's footprints, in footprint order.
pub fn board_refs(board: &Board, resolver: &ModelPathResolver) -> Vec<ModelRef> {
    board
        .footprints
        .iter()
        .filter_map(|f| Some((f, board.model_paths.get(&f.uuid)?)))
        .flat_map(|(f, paths)| refs_of(&f.reference, &f.uuid, paths, resolver))
        .collect()
}

/// The changes `rules` make to `refs`. The first rule that changes a path is the only one applied
/// to it. With `missing_only`, paths that resolve are left alone. An embedded model is named by
/// the file that holds it, so its reference is never rewritten.
pub fn plan(refs: &[ModelRef], rules: &[Rule], missing_only: bool, resolver: &ModelPathResolver) -> Vec<Change> {
    refs.iter()
        .filter(|r| r.status != Status::Embedded && !(missing_only && r.status.resolves()))
        .filter_map(|r| {
            let new = rules.iter().find_map(|rule| rule.apply(&r.path))?;
            Some(Change { owner: r.owner.clone(), key: r.key.clone(), index: r.index, old: r.path.clone(), status: resolver.status(&new), new })
        })
        .collect()
}

/// The board's model paths with `changes` made, for `BoardPart::ModelPaths`.
pub fn apply_to_board(board: &Board, changes: &[Change]) -> BTreeMap<String, Vec<String>> {
    let mut map = board.model_paths.clone();
    for c in changes {
        if let Some(p) = map.get_mut(&c.key).and_then(|v| v.get_mut(c.index)) {
            p.clone_from(&c.new);
        }
    }
    map
}

fn read_item(dir: &Path, name: &str) -> Result<Sexpr, LibError> {
    let path = dir.join(format!("{name}.kicad_mod"));
    let src = std::fs::read_to_string(&path).map_err(|e| LibError::Io(e).in_file(&path))?;
    ticad_sexpr::parse(&src).map_err(|e| LibError::Parse(e.to_string()).in_file(&path))
}

/// Every 3D model reference of the footprints in the `.pretty` directory `dir`, by item name.
pub fn library_refs(dir: &Path, resolver: &ModelPathResolver) -> Result<Vec<ModelRef>, LibError> {
    if !dir.is_dir() {
        return Err(LibError::NotFound(dir.display().to_string()));
    }
    let mut names = Vec::new();
    let read = |e| LibError::Io(e).in_file(dir);
    for entry in std::fs::read_dir(dir).map_err(read)? {
        let path = entry.map_err(read)?.path();
        if path.is_file()
            && path.extension().is_some_and(|e| e == "kicad_mod")
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
        {
            names.push(stem.to_owned());
        }
    }
    names.sort();
    let mut out = Vec::new();
    for name in &names {
        let paths = ticad_model::footprint::model_paths_of(&read_item(dir, name)?);
        out.extend(refs_of(name, name, &paths, resolver));
    }
    Ok(out)
}

/// Rewrite the library files `changes` name. Every file is read before any is written, and each is
/// replaced whole, so a file that cannot be read leaves the library as it was.
pub fn apply_to_library(dir: &Path, changes: &[Change]) -> Result<(), LibError> {
    let mut by_item: BTreeMap<&str, Vec<&Change>> = BTreeMap::new();
    for c in changes {
        by_item.entry(&c.key).or_default().push(c);
    }
    let mut files = Vec::new();
    for (name, list) in by_item {
        let mut tree = read_item(dir, name)?;
        let mut paths = ticad_model::footprint::model_paths_of(&tree);
        for c in list {
            if let Some(p) = paths.get_mut(c.index) {
                p.clone_from(&c.new);
            }
        }
        ticad_model::footprint::write_model_paths(&mut tree, &paths);
        files.push((dir.join(format!("{name}.kicad_mod")), ticad_sexpr::to_kicad_string(&tree, FormatMode::Normal)));
    }
    for (path, text) in files {
        let tmp = path.with_extension("kicad_mod.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(())
}
