//! Output path and name templates of jobs (REQ_OUT_147, ARCH_OUT_009). A job file may hold, at
//! the top level and in each step:
//!
//! ```toml
//! output_path = "${PROJECTNAME}/${REVISION}"    # folders below the output root
//! file_name = "${PROJECTNAME}-${LAYER}.gbr"     # the whole file name
//! ```
//!
//! A step's `output_path` is below the job's, and its `file_name` takes the place of the job's.
//! Without a `file_name` the generator's own name is kept. A path may leave the output root only
//! with `allow_outside_output_root = true` at the top level.
//!
//! `${PROJECTNAME}`, `${VARIANT}` (`base` without one), `${LAYER}` and `${DATE}` or
//! `${DATE:format}` (`YYYY YY MM DD hh mm ss`, `YYYY-MM-DD` by default) come from the job; the
//! date is the job context's, never the clock's. Every other name (`${REVISION}`, `${TITLE}`,
//! project variables) is looked up by the common variable resolver, which the caller passes in
//! (`ticad_model::annot::vars::variable_value`). Names are case-insensitive. A value never adds
//! or climbs a folder: characters that file names cannot hold are replaced by `_`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::job::Job;
use crate::job_run::LOCK_FILE;

const PATH_KEY: &str = "output_path";
const NAME_KEY: &str = "file_name";
const OUTSIDE_KEY: &str = "allow_outside_output_root";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathTemplateError {
    /// `${name}` is neither a job placeholder nor a defined variable.
    Unknown { name: String, template: String },
    Syntax { template: String, reason: &'static str },
    /// `${LAYER}` in the name of an output that belongs to no layer.
    NoLayer(String),
    /// The path leaves the output root and the job does not allow that.
    Escapes(String),
    /// A generator's own file name that is not a plain relative path, or the output record's.
    BadName(String),
    /// Two outputs would be one file: its path and the two steps.
    SameName { path: String, steps: (usize, usize) },
    /// A template setting of the job file that cannot be read.
    Setting(String),
}

impl std::fmt::Display for PathTemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown { name, template } => write!(f, "unknown placeholder ${{{name}}} in `{template}`"),
            Self::Syntax { template, reason } => write!(f, "`{template}`: {reason}"),
            Self::NoLayer(t) => write!(f, "`{t}`: ${{LAYER}} has no value, the output belongs to no layer"),
            Self::Escapes(p) => write!(f, "`{p}` leaves the output root; set {OUTSIDE_KEY} = true in the job to allow that"),
            Self::BadName(n) => write!(f, "`{n}` cannot be used as an output file name"),
            Self::SameName { path, steps: (a, b) } => write!(f, "steps {a} and {b} both write `{path}`"),
            Self::Setting(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for PathTemplateError {}

/// The date and time of a job run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl JobDate {
    fn format(&self, format: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = format;
        while let Some(c) = rest.chars().next() {
            let run = rest.len() - rest.trim_start_matches(c).len();
            let (token, tail) = rest.split_at(run);
            match token {
                "YYYY" => out += &format!("{:04}", self.year),
                "YY" => out += &format!("{:02}", self.year % 100),
                "MM" => out += &format!("{:02}", self.month),
                "DD" => out += &format!("{:02}", self.day),
                "hh" => out += &format!("{:02}", self.hour),
                "mm" => out += &format!("{:02}", self.minute),
                "ss" => out += &format!("{:02}", self.second),
                // A mistyped field (`MMM`, `dd`) must not pass as text.
                _ if "YMDHSyMdhms".contains(c) => return None,
                _ => out += token,
            }
            rest = tail;
        }
        Some(out)
    }
}

/// What a run gives the placeholders.
pub struct TemplateCtx<'a> {
    pub project: &'a str,
    pub date: JobDate,
    /// The common variable resolver: the value of a variable, or `None` if it is not defined.
    pub vars: &'a dyn Fn(&str) -> Option<String>,
}

/// One file a step is about to write.
#[derive(Clone, Copy, Debug)]
pub struct OutputItem<'a> {
    /// The step's number, counted from 1.
    pub step: usize,
    /// The step's variant; `None` for the board without one.
    pub variant: Option<&'a str>,
    /// The layer the file shows, if it shows one.
    pub layer: Option<&'a str>,
    /// The generator's own name for the file, relative and with `/` between folders.
    pub default_name: &'a str,
}

/// The templates of a job or of one step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputTemplates {
    pub path: Option<String>,
    pub file_name: Option<String>,
}

/// The templates of a job file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobTemplates {
    pub job: OutputTemplates,
    pub steps: Vec<OutputTemplates>,
    pub allow_outside_root: bool,
}

fn read_templates(table: &toml::Table, place: &str) -> Result<OutputTemplates, PathTemplateError> {
    let text = |key: &str| match table.get(key) {
        None => Ok(None),
        Some(toml::Value::String(s)) => Ok(Some(s.clone()).filter(|s| !s.is_empty())),
        Some(_) => Err(PathTemplateError::Setting(format!("{place}: `{key}` must be a text"))),
    };
    Ok(OutputTemplates { path: text(PATH_KEY)?, file_name: text(NAME_KEY)? })
}

/// One name of a path.
enum Part {
    Name(String),
    Up,
}

/// `c`, or `_` if file names cannot hold it.
fn valid(c: char) -> char {
    if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }
}

/// `name` made usable on every system: no trailing dot or space, no device name.
fn portable(name: &str) -> String {
    let kept = name.trim_end_matches(['.', ' ']).len();
    let mut out = name[..kept].to_owned() + &"_".repeat(name.len() - kept);
    let stem = out.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && ('1'..='9').any(|d| n.starts_with(d)));
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        out.insert(0, '_');
    }
    out
}

fn value(name: &str, template: &str, item: &OutputItem, ctx: &TemplateCtx) -> Result<String, PathTemplateError> {
    let syntax = |reason| PathTemplateError::Syntax { template: template.to_owned(), reason };
    if name.is_empty() {
        return Err(syntax("empty placeholder"));
    }
    let (head, format) = name.split_once(':').map_or((name, None), |(h, f)| (h, Some(f)));
    if head.eq_ignore_ascii_case("DATE") {
        return ctx.date.format(format.unwrap_or("YYYY-MM-DD")).ok_or_else(|| syntax("unknown date format"));
    }
    match name.to_ascii_uppercase().as_str() {
        "PROJECTNAME" => Ok(ctx.project.to_owned()),
        "VARIANT" => Ok(item.variant.unwrap_or("base").to_owned()),
        "LAYER" => item.layer.map(str::to_owned).ok_or_else(|| PathTemplateError::NoLayer(template.to_owned())),
        _ => (ctx.vars)(name).ok_or_else(|| PathTemplateError::Unknown { name: name.to_owned(), template: template.to_owned() }),
    }
}

/// A template with its values filled in.
struct Expanded {
    /// The root it starts at; empty for a relative path.
    root: String,
    parts: Vec<Part>,
    /// The template itself has a folder separator.
    separated: bool,
}

fn expand(template: &str, item: &OutputItem, ctx: &TemplateCtx) -> Result<Expanded, PathTemplateError> {
    const SEPARATORS: [char; 2] = ['/', '\\'];
    let mut rest = template;
    let mut root = String::new();
    if let [drive, b':', after @ ..] = rest.as_bytes()
        && drive.is_ascii_alphabetic()
        && matches!(after.first(), None | Some(b'/' | b'\\'))
    {
        root = format!("{}/", &rest[..2]);
        rest = &rest[2..];
    } else if rest.starts_with(SEPARATORS) {
        root = if rest[1..].starts_with(SEPARATORS) { "//".into() } else { "/".into() };
    }
    // Each name, and whether a value is part of it.
    let mut names = vec![(String::new(), false)];
    loop {
        let (text, tail) = rest.split_at(rest.find("${").unwrap_or(rest.len()));
        for (i, chunk) in text.split(SEPARATORS).enumerate() {
            if i > 0 {
                names.push((String::new(), false));
            }
            if let Some(last) = names.last_mut() {
                last.0.extend(chunk.chars().map(valid));
            }
        }
        if tail.is_empty() {
            break;
        }
        let end = tail.find('}').ok_or_else(|| PathTemplateError::Syntax { template: template.to_owned(), reason: "`${` without `}`" })?;
        let v = value(&tail[2..end], template, item, ctx)?;
        if let Some(last) = names.last_mut() {
            last.0.extend(v.chars().map(valid));
            last.1 = true;
        }
        rest = &tail[end + 1..];
    }
    let separated = names.len() > 1;
    // Only `.` and `..` written in the template move about; from a value they are a name.
    let parts = names
        .into_iter()
        .filter(|(n, from_value)| !n.is_empty() && (*from_value || n != "."))
        .map(|(n, from_value)| if !from_value && n == ".." { Part::Up } else { Part::Name(portable(&n)) })
        .collect();
    Ok(Expanded { root, parts, separated })
}

impl JobTemplates {
    /// Read the templates of `job`.
    pub fn of(job: &Job) -> Result<JobTemplates, PathTemplateError> {
        let doc: toml::Table = job.to_text().parse().map_err(|e: toml::de::Error| PathTemplateError::Setting(e.to_string()))?;
        let allow_outside_root = match doc.get(OUTSIDE_KEY) {
            None => false,
            Some(v) => v.as_bool().ok_or_else(|| PathTemplateError::Setting(format!("`{OUTSIDE_KEY}` must be true or false")))?,
        };
        let steps = doc
            .get("step")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .enumerate()
            .map(|(i, t)| read_templates(t, &format!("step {}", i + 1)))
            .collect::<Result<_, _>>()?;
        Ok(JobTemplates { job: read_templates(&doc, "job")?, steps, allow_outside_root })
    }

    /// The path of every output of a run, in the order of `items`: relative to the output root
    /// unless the job allows leaving it. Give all files of the run at once, so that two which
    /// resolve to one name (in any letter case) are refused and neither overwrites the other.
    pub fn output_paths(&self, items: &[OutputItem], ctx: &TemplateCtx) -> Result<Vec<PathBuf>, PathTemplateError> {
        let mut taken = BTreeMap::new();
        items
            .iter()
            .map(|item| {
                let path = self.output_path(item, ctx)?;
                match taken.insert(path.to_lowercase(), item.step) {
                    None => Ok(PathBuf::from(path)),
                    Some(first) => Err(PathTemplateError::SameName { path, steps: (first, item.step) }),
                }
            })
            .collect()
    }

    fn output_path(&self, item: &OutputItem, ctx: &TemplateCtx) -> Result<String, PathTemplateError> {
        let step = item
            .step
            .checked_sub(1)
            .and_then(|i| self.steps.get(i))
            .ok_or_else(|| PathTemplateError::Setting(format!("the job has no step {}", item.step)))?;
        let mut root = String::new();
        let mut parts = Vec::new();
        for template in [&self.job.path, &step.path].into_iter().flatten() {
            let path = expand(template, item, ctx)?;
            // A step's absolute path takes the place of the job's.
            if !path.root.is_empty() {
                root = path.root;
                parts.clear();
            }
            parts.extend(path.parts);
        }
        match step.file_name.as_ref().or(self.job.file_name.as_ref()) {
            Some(template) => {
                let mut file = expand(template, item, ctx)?;
                match (file.root.is_empty() && !file.separated, file.parts.pop()) {
                    (true, Some(name @ Part::Name(_))) => parts.push(name),
                    _ => return Err(PathTemplateError::Syntax { template: template.clone(), reason: "not a file name" }),
                }
            }
            None => {
                let name = item.default_name;
                if name.contains('\\') || name.split('/').any(|n| matches!(n, "" | "." | "..")) {
                    return Err(PathTemplateError::BadName(name.to_owned()));
                }
                parts.extend(name.split('/').map(|n| Part::Name(n.to_owned())));
            }
        }
        let mut names: Vec<String> = Vec::new();
        let mut outside = !root.is_empty();
        for part in parts {
            match part {
                Part::Name(n) => names.push(n),
                Part::Up if names.last().is_some_and(|n| n != "..") => {
                    names.pop();
                }
                Part::Up if root.is_empty() => {
                    names.push("..".into());
                    outside = true;
                }
                Part::Up => {}
            }
        }
        let path = root + &names.join("/");
        if outside && !self.allow_outside_root {
            return Err(PathTemplateError::Escapes(path));
        }
        if path.eq_ignore_ascii_case(LOCK_FILE) {
            return Err(PathTemplateError::BadName(path));
        }
        Ok(path)
    }
}
