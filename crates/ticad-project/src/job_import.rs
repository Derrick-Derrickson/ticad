//! Copying an output job from another project into this one (REQ_OUT_146, ARCH_OUT_009).
//!
//! The source file is only read. Every step is checked against this board: a step that names a
//! generator, a variant, a layer or a setting that is not there is kept, with `enabled = false`,
//! and listed in the [`ImportReport`].
//!
//! `output_path` templates start at the job's output folder, `outputs/<job>` in the project. One
//! that leads into the source project names the same place in this project, and one that leads
//! out of it still names the folder it named before.

use std::path::{Path, PathBuf};

use crate::job::{JOB_EXT, Job, JobError, JobSchemas, JobStep, check_value};
use crate::job_template::{absolute_in, path_from};

const PATH_KEY: &str = "output_path";

/// The output folder of the job `job` of the project in `project`, unless a run names another.
pub fn default_output_dir(project: &Path, job: &str) -> PathBuf {
    project.join("outputs").join(job)
}

/// What the board and the project a job is imported into have.
pub trait JobTarget: JobSchemas {
    /// Whether the board has the assembly variant `name`; `base` is not asked about.
    fn has_variant(&self, name: &str) -> bool;
    /// Whether the board has the layer a generator setting calls `name`.
    fn has_layer(&self, name: &str) -> bool;
}

/// Why a step cannot run on this board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepProblem {
    Generator(String),
    Variant(String),
    /// The setting and the layers it names that the board does not have.
    Layers { key: String, names: Vec<String> },
    /// A setting that the generator does not allow, and why.
    Setting { key: String, why: String },
}

impl StepProblem {
    /// What failed.
    pub fn what(&self) -> String {
        match self {
            Self::Generator(g) => format!("there is no generator `{g}` in this project"),
            Self::Variant(v) => format!("the board has no variant `{v}`"),
            Self::Layers { key, names } => format!("the board has no layer {} (setting `{key}`)", names.join(", ")),
            Self::Setting { why, .. } => why.clone(),
        }
    }

    /// What the user can do about it, for step `n` of the job `job`.
    fn remedy(&self, job: &str, n: usize) -> String {
        match self {
            Self::Generator(_) => format!("add its exporter to ticad.toml, or remove the step with job.remove_step {job} {n}"),
            Self::Variant(v) => format!("add it with variant.add {v}, or choose another with job.set {job} {n} variant base"),
            Self::Layers { key, .. } => format!("name layers of this board with job.set {job} {n} {key} VALUE"),
            Self::Setting { key, .. } => format!("set it with job.set {job} {n} {key} VALUE, or remove it with job.set {job} {n} {key}"),
        }
    }
}

/// The layer names a setting holds.
fn layer_names<'a>(key: &str, value: &'a toml::Value) -> Vec<&'a str> {
    let list = |v: &'a toml::Value| v.as_array().into_iter().flatten().filter_map(toml::Value::as_str);
    match (key, value) {
        ("layers" | "add_to_all", v) => list(v).collect(),
        // `[{ name, layers }]` or `{ name = [layers] }`.
        ("files", toml::Value::Array(files)) => files.iter().filter_map(|f| f.get("layers")).flat_map(list).collect(),
        ("files", toml::Value::Table(files)) => files.values().flat_map(list).collect(),
        ("include_vias" | "include_npth", toml::Value::Table(by_layer)) => by_layer.keys().map(String::as_str).collect(),
        _ => Vec::new(),
    }
}

/// Everything about `step` that the board and project of `target` do not have or allow.
pub fn step_problems(step: &JobStep, target: &dyn JobTarget) -> Vec<StepProblem> {
    let mut out = Vec::new();
    let rules = target.rules(&step.generator);
    if rules.is_none() {
        out.push(StepProblem::Generator(step.generator.clone()));
    }
    let missing_variant = |v: &str| !v.eq_ignore_ascii_case("base") && !target.has_variant(v);
    if let Some(v) = step.variant.as_deref().filter(|v| missing_variant(v)) {
        out.push(StepProblem::Variant(v.to_owned()));
    }
    let mut keys: Vec<&String> = step.params.keys().collect();
    keys.sort();
    for key in keys {
        let value = &step.params[key];
        let mut names: Vec<String> = layer_names(key, value).into_iter().filter(|l| !target.has_layer(l)).map(str::to_owned).collect();
        names.sort();
        names.dedup();
        if !names.is_empty() {
            out.push(StepProblem::Layers { key: key.clone(), names });
        }
        let Some(rules) = &rules else { continue };
        // A generator may take the variant as a setting of its own, in a file written by hand.
        if key == "variant" && step.variant.is_none() && rules.iter().any(|r| r.name == *key) {
            if let Some(v) = value.as_str().filter(|v| missing_variant(v)) {
                out.push(StepProblem::Variant(v.to_owned()));
            }
        } else if let Err(e) = check_value(rules, &step.generator, key, value) {
            out.push(StepProblem::Setting { key: key.clone(), why: e.to_string() });
        }
    }
    for r in rules.iter().flatten().filter(|r| r.required && !step.params.contains_key(&r.name)) {
        let why = format!("missing required parameter `{}` for generator `{}`", r.name, step.generator);
        out.push(StepProblem::Setting { key: r.name.clone(), why });
    }
    out
}

/// A step that is disabled in the imported job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisabledStep {
    /// The step's number, counted from 1.
    pub step: usize,
    pub generator: String,
    /// Empty for a step that was disabled in the source job and fits this board.
    pub problems: Vec<StepProblem>,
}

/// An `output_path` that was rewritten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebasedPath {
    /// The step, counted from 1; `None` for the job's own path.
    pub step: Option<usize>,
    pub from: String,
    pub to: String,
}

/// What an import did. Its text is the reply to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportReport {
    /// The imported job's name.
    pub job: String,
    pub source: PathBuf,
    pub path: PathBuf,
    pub steps: usize,
    pub disabled: Vec<DisabledStep>,
    pub rebased: Vec<RebasedPath>,
}

impl std::fmt::Display for ImportReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let job = if self.job.contains(char::is_whitespace) { format!("\"{}\"", self.job) } else { self.job.clone() };
        write!(f, "imported output job `{}` from {} to {}: {} steps", self.job, self.source.display(), self.path.display(), self.steps)?;
        if !self.disabled.is_empty() {
            write!(f, ", {} disabled", self.disabled.len())?;
        }
        for d in &self.disabled {
            let n = d.step;
            write!(f, "\nstep {n} {} disabled: ", d.generator)?;
            for (i, p) in d.problems.iter().enumerate() {
                let also = if i == 0 { "" } else { "Also, " };
                write!(f, "{also}{}; {}. ", p.what(), p.remedy(&job, n))?;
            }
            if d.problems.is_empty() {
                f.write_str("it was disabled in the source job. ")?;
            }
            write!(f, "Enable it with job.set {job} {n} enabled true")?;
        }
        for r in &self.rebased {
            let place = r.step.map_or_else(|| "the job's".to_owned(), |n| format!("step {n}'s"));
            write!(f, "\n{place} {PATH_KEY} `{}` is now `{}`", r.from, r.to)?;
        }
        Ok(())
    }
}

/// The template `text` that started at the folder `old_base`, rewritten to start at `new_base`;
/// `None` if it can stay as it is. A place in the project `from` becomes that place in `to`.
fn rebase(text: &str, old_base: &Path, new_base: &Path, from: &Path, to: &Path) -> Option<String> {
    // Only the folders before the first variable are a known place.
    let literal = match text.find("${") {
        Some(i) => text[..i].rfind(['/', '\\']).map_or(0, |s| s + 1),
        None => text.len(),
    };
    let (head, tail) = text.split_at(literal);
    if head.is_empty() {
        return None;
    }
    let head = head.replace('\\', "/");
    let old = absolute_in(old_base, &head);
    let wanted = old.strip_prefix(from).map_or_else(|_| old.clone(), |inside| absolute_in(to, &inside.to_string_lossy()));
    if absolute_in(new_base, &head) == wanted {
        return None;
    }
    let mut out = path_from(new_base, Path::new(""), &wanted.to_string_lossy());
    if !tail.is_empty() {
        if !out.is_empty() && !out.ends_with('/') {
            out.push('/');
        }
        out.push_str(tail);
    }
    Some(if out.is_empty() { ".".into() } else { out })
}

/// Rewrite the `output_path` templates of `job`, which was in the project `from` under the name
/// `old_name`, for the project `to`.
fn rebase_paths(job: &mut Job, old_name: &str, from: &Path, to: &Path) -> Result<Vec<RebasedPath>, JobError> {
    let old_root = default_output_dir(from, old_name);
    let new_root = default_output_dir(to, job.name());
    let mut out = Vec::new();
    let mut change = |job: &mut Job, step: Option<usize>, old_base: &Path, new_base: &Path| -> Result<(), JobError> {
        let Some(text) = job.text_at(step, PATH_KEY) else { return Ok(()) };
        if let Some(new) = rebase(&text, old_base, new_base, from, to) {
            job.set_text_at(step, PATH_KEY, &new)?;
            out.push(RebasedPath { step, from: text, to: new });
        }
        Ok(())
    };
    // A step's path is below the job's.
    let base = |root: &Path, path: Option<String>| absolute_in(root, &path.unwrap_or_default().replace('\\', "/"));
    let old_base = base(&old_root, job.text_at(None, PATH_KEY));
    change(job, None, &old_root, &new_root)?;
    let new_base = base(&new_root, job.text_at(None, PATH_KEY));
    for n in 1..=job.steps().len() {
        change(job, Some(n), &old_base, &new_base)?;
    }
    Ok(out)
}

/// Copy the job in `file` into the project folder `dir`, under `name` or its own name, checking
/// every step against `target`. An existing job is not replaced.
pub fn import_job(file: &Path, dir: &Path, name: Option<&str>, target: &dyn JobTarget) -> Result<ImportReport, JobError> {
    let shown = file.display().to_string();
    let old_name = file
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|_| file.extension().is_some_and(|e| e.eq_ignore_ascii_case(JOB_EXT)))
        .ok_or_else(|| JobError::Format(shown.clone(), format!("only ticad output jobs (.{JOB_EXT}) can be imported; choose such a file")))?;
    let text = std::fs::read_to_string(file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => JobError::Missing(file.to_owned()),
        _ => JobError::Io(file.to_owned(), e),
    })?;
    // A broken file is named with its path, not only by the job's name.
    let mut job = Job::parse(old_name, &text).map_err(|e| match e {
        JobError::Format(_, m) => JobError::Format(shown.clone(), m),
        e => e,
    })?;
    job.rename(name.unwrap_or(old_name))?;

    let source = absolute_in(Path::new(""), &shown);
    let from = source.parent().unwrap_or(Path::new(""));
    let rebased = rebase_paths(&mut job, old_name, from, &absolute_in(dir, ""))?;

    let steps = job.steps();
    let mut disabled = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let problems = step_problems(&job.step_with_overrides(i + 1)?, target);
        if !problems.is_empty() {
            job.set_enabled(i + 1, false)?;
        }
        if !job.enabled(i + 1) {
            disabled.push(DisabledStep { step: i + 1, generator: step.generator.clone(), problems });
        }
    }
    let path = job.create(dir)?;
    Ok(ImportReport { job: job.name().to_owned(), source, path, steps: steps.len(), disabled, rebased })
}
