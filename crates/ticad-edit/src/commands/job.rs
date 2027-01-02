//! Output job commands (T4.005, REQ_OUT_144, REQ_OUT_145): `job.new`, `job.add_step`,
//! `job.remove_step`, `job.move_step` and `job.set`. They edit `<name>.ticad_job` files beside the
//! open board. `job.run` (T4.062, REQ_OUT_152, REQ_OUT_153) generates a job's outputs, and
//! `job.import` (T4.064, REQ_OUT_146) copies a job from another project. `job.explain` (T4.065,
//! REQ_OUT_163) prints what a step generates with: the board's `ticad.toml` settings under the
//! job's and the step's overrides. None of them changes the board, so they make no history entry.
//! `job.run NAME step=N` runs one step of the job, for the Output Jobs panel's Run Step (T4.144).

use crate::commands::script::PluginState;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::jobs::{JobCtx as TaskCtx, JobTasks};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_fab::framework::{OutputSink, Registry as Generators, SettingKind, Settings, Snapshot};
use ticad_model::{Board, LayerId};
use ticad_model::par::TaskCtx as _;
use ticad_model::annot::vars::{GivenVars, variable_value};
use ticad_project::{
    BoardSettings, GeneratedFile, Job, JobCtx, JobDate, JobError, JobMonitor, JobSchemas, JobSource, JobStep, JobTemplates, OutputItem, ParamKind, ParamRule,
    PathTemplateError, StepProblem, StepResult, StepRunner, StepState, TemplateCtx, JobTarget, default_output_dir, import_job, parse_job_param,
    path_from, run_job, step_problems,
};

/// The generators' settings. One that the board's settings hold is not required of a step.
struct Schemas(Generators, BoardSettings);

impl JobSchemas for Schemas {
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>> {
        let fields = self.0.get(generator)?.settings().fields;
        let stored = |name: &str| self.1.get(generator).is_some_and(|entries| entries.iter().any(|t| t.contains_key(name)));
        Some(
            fields
                .into_iter()
                .map(|f| ParamRule {
                    name: f.name.to_owned(),
                    kind: match f.kind {
                        SettingKind::Text => ParamKind::Text,
                        SettingKind::Bool => ParamKind::Bool,
                        SettingKind::Int => ParamKind::Int,
                        SettingKind::Float => ParamKind::Float,
                        SettingKind::TextList => ParamKind::TextList,
                        SettingKind::Any => ParamKind::Any,
                    },
                    required: f.required && !stored(f.name),
                })
                .collect(),
        )
    }
}

/// What the open board and its project have, to check another project's job against.
struct Target {
    schemas: Schemas,
    board: Arc<Board>,
}

impl JobSchemas for Target {
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>> {
        self.schemas.rules(generator)
    }
}

impl JobTarget for Target {
    fn has_variant(&self, name: &str) -> bool {
        self.board.variants.iter().any(|v| v.name == name)
    }
    fn has_layer(&self, name: &str) -> bool {
        ticad_fab::compose::parse_layer(name).is_ok_and(|l| {
            if l.is_copper() {
                self.board.copper_stack().contains(&l)
            } else {
                // A user layer is there only once the board defines it.
                l.0 <= LayerId::RESCUE.0 || self.board.layers.iter().any(|d| d.id == l)
            }
        })
    }
}

fn target(e: &Engine, plugins: &PluginState) -> Result<Target, String> {
    Ok(Target { schemas: schemas(e, plugins)?, board: Arc::new(e.board().map_err(|x| x.0)?.clone()) })
}

fn import(e: &Engine, p: &Params, plugins: &PluginState) -> Result<String, String> {
    let dir = project_dir(e)?;
    // A relative file starts beside the board.
    let file = dir.join(name(p, "file"));
    let new = name(p, "as");
    // `job.import FILE as NAME` gives both words to the one trailing parameter.
    let new = new.strip_prefix("as ").unwrap_or(new).trim();
    let target = target(e, plugins)?;
    let report = import_job(&file, &dir, Some(new).filter(|n| !n.is_empty()), &target).map_err(|x| match x {
        JobError::Exists(_) => format!("{x}; import it under another name with job.import FILE as NAME"),
        x => x.to_string(),
    })?;
    Ok(report.to_string())
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Output jobs".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["output", "job", "manufacturing"])
        .map(str::to_lowercase)
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn job_param() -> ParamSpec {
    ParamSpec::required("job", ParamType::Text).doc("Job name: the file <name>.ticad_job beside the board.")
}

fn step_param() -> ParamSpec {
    ParamSpec::required("step", ParamType::Int).doc("Step number, counted from 1.")
}

/// The directory of the open board, where its job files live.
fn project_dir(e: &Engine) -> Result<PathBuf, String> {
    let board = e.board_path().ok_or("no open board with a project directory for output jobs")?;
    Ok(match board.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_owned(),
        _ => PathBuf::from("."),
    })
}

fn schemas(e: &Engine, plugins: &PluginState) -> Result<Schemas, String> {
    let registry = e.output_registry(&plugins.exporter_generators()).map_err(|x| x.0)?;
    let board = board_settings(e, &registry)?;
    Ok(Schemas(registry, board))
}

fn name<'a>(p: &'a Params, key: &str) -> &'a str {
    p.str(key).unwrap_or_default()
}

fn number(p: &Params, key: &str) -> Result<usize, String> {
    match p.get(key) {
        Some(Value::Int(n)) => usize::try_from(*n).map_err(|_| format!("`{key}` must not be negative")),
        _ => Err(format!("`{key}` must be a whole number")),
    }
}

/// A variant of the open board; `base` (the board without a variant) is always one.
fn variant(e: &Engine, v: &str) -> Result<String, String> {
    if v.eq_ignore_ascii_case("base") {
        return Ok("base".into());
    }
    let b = e.board().map_err(|x| x.0)?;
    if b.variants.iter().any(|x| x.name == v) { Ok(v.to_owned()) } else { Err(format!("no variant named '{v}'")) }
}

fn source(s: &str) -> Result<JobSource, String> {
    JobSource::parse(s).ok_or_else(|| format!("unknown data source `{s}`: use board, panel or drawing"))
}

/// Read the job a call names, change it and write it back.
fn change(e: &Engine, p: &Params, f: impl FnOnce(&mut Job) -> Result<String, String>) -> Result<String, String> {
    let dir = project_dir(e)?;
    let mut job = Job::load(&dir, name(p, "job")).map_err(|x| x.to_string())?;
    let done = f(&mut job)?;
    let path = job.save(&dir).map_err(|x| x.to_string())?;
    Ok(format!("{done} in {}", path.display()))
}

/// The `key=value` words of `job.add_step`. A word that does not start a new `key=` belongs to the
/// value before it, so a value may hold spaces.
fn pairs(words: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    // Split at single spaces so that a run of spaces inside a value is kept.
    for w in words.trim().split(' ') {
        let new = w.split_once('=').filter(|(k, _)| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        match (new, out.last_mut()) {
            (Some((k, v)), _) => out.push((k.to_owned(), v.to_owned())),
            (None, Some((_, v))) => {
                v.push(' ');
                v.push_str(w);
            }
            (None, None) if w.is_empty() => {}
            (None, None) => return Err(format!("'{w}' is not key=value")),
        }
    }
    for (_, v) in &mut out {
        v.truncate(v.trim_end().len());
    }
    Ok(out)
}

fn add_step(e: &Engine, p: &Params, plugins: &PluginState) -> Result<String, String> {
    let schemas = schemas(e, plugins)?;
    let generator = name(p, "generator");
    let rules = schemas.rules(generator).ok_or_else(|| {
        let known: Vec<&str> = schemas.0.ids().collect();
        format!("unknown generator `{generator}` (known: {})", known.join(", "))
    })?;
    let mut params = toml::Table::new();
    for (k, text) in pairs(name(p, "settings"))? {
        // An unknown key is kept as text here; `add_step` names it in its error.
        let kind = rules.iter().find(|r| r.name == k).map_or(ParamKind::Text, |r| r.kind);
        let value = parse_job_param(kind, &text).map_err(|x| format!("{k}: {x}"))?;
        if params.insert(k.clone(), value).is_some() {
            return Err(format!("parameter `{k}` given twice"));
        }
    }
    let step = JobStep {
        generator: generator.to_owned(),
        source: match p.str("source").filter(|s| !s.is_empty()) {
            Some(s) => source(s)?,
            None => JobSource::Board,
        },
        variant: p.str("variant").filter(|v| !v.is_empty()).map(|v| variant(e, v)).transpose()?,
        params,
    };
    let at = p.get("at").map(|_| number(p, "at")).transpose()?;
    let mut problem = None;
    let done = change(e, p, |job| {
        job.add_step(step, at, &schemas).map_err(|x| x.to_string())?;
        let n = at.unwrap_or_else(|| job.steps().len());
        // Say now what `job.run` would refuse, such as board settings the step cannot choose from.
        problem = job.effective_settings(n, &schemas.1).err();
        Ok(format!("added {generator} as step {n}"))
    })?;
    Ok(match problem {
        Some(why) => format!("{done}\nwarning: the step cannot run yet: {why}"),
        None => done,
    })
}

/// The output settings stored with the board: the `[[output]]` entries of its `ticad.toml`.
pub fn board_settings(e: &Engine, registry: &Generators) -> Result<BoardSettings, String> {
    let beside = || e.board_path().and_then(|p| ticad_fab::outputs::project_config_path(&p));
    let mut out = BoardSettings::new();
    if let Some(path) = e.config_path.clone().or_else(beside) {
        for d in ticad_fab::framework::load_outputs(&path, registry)? {
            out.entry(d.generator).or_default().push(d.settings.to_toml_table());
        }
    }
    Ok(out)
}

fn explain(e: &Engine, p: &Params, plugins: &PluginState) -> Result<String, String> {
    let dir = project_dir(e)?;
    let job = Job::load(&dir, name(p, "job")).map_err(|x| x.to_string())?;
    let n = number(p, "step")?;
    let schemas = schemas(e, plugins)?;
    let active = e.board().map_err(|x| x.0)?.active_variant().map(|v| v.name.clone());
    // As the board has them: a required setting stays marked as one.
    let rules = Schemas(schemas.0, BoardSettings::new());
    job.explain(n, &schemas.1, &rules, active.as_deref()).map_err(|x| x.to_string())
}

/// `job.set` on step 0: a job-level override, named `GENERATOR.SETTING`.
fn set_override(e: &Engine, p: &Params, plugins: &PluginState) -> Result<String, String> {
    let (key, text) = (name(p, "key"), name(p, "value"));
    let (generator, setting) = key
        .rsplit_once('.')
        .ok_or_else(|| format!("step 0 is the job itself: name the setting GENERATOR.SETTING, for example gerber.{key}"))?;
    let schemas = schemas(e, plugins)?;
    let value = if text.is_empty() {
        None
    } else {
        let kind = schemas.rules(generator).and_then(|r| r.into_iter().find(|r| r.name == setting)).map_or(ParamKind::Text, |r| r.kind);
        Some(parse_job_param(kind, text).map_err(|x| format!("{key}: {x}"))?)
    };
    change(e, p, |job| {
        job.set_override(generator, setting, value, &schemas).map_err(|x| x.to_string())?;
        Ok(if text.is_empty() { format!("removed job-level {key}") } else { format!("set job-level {key}") })
    })
}

fn set(e: &Engine, p: &Params, plugins: &PluginState) -> Result<String, String> {
    let n = number(p, "step")?;
    if n == 0 {
        return set_override(e, p, plugins);
    }
    let (key, text) = (name(p, "key"), name(p, "value"));
    change(e, p, |job| {
        match key {
            "variant" => {
                let v = if text.is_empty() { None } else { Some(variant(e, text)?) };
                job.set_variant(n, v.as_deref()).map_err(|x| x.to_string())?;
            }
            "source" => job.set_source(n, source(text)?).map_err(|x| x.to_string())?,
            "enabled" => {
                let on = match text {
                    "" | "true" => true,
                    "false" => false,
                    _ => return Err(format!("`{text}` is not true or false")),
                };
                // Only a step that fits the board may be turned on.
                if on && !job.enabled(n) {
                    let step = job.step_with_overrides(n).map_err(|x| x.to_string())?;
                    let problems = step_problems(&step, &target(e, plugins)?);
                    if !problems.is_empty() {
                        let why: Vec<String> = problems.iter().map(StepProblem::what).collect();
                        return Err(format!("step {n} cannot be enabled: {}; change the step first", why.join("; ")));
                    }
                }
                job.set_enabled(n, on).map_err(|x| x.to_string())?;
            }
            _ if text.is_empty() => {
                job.set_param(n, key, None, &schemas(e, plugins)?).map_err(|x| x.to_string())?;
            }
            _ => {
                let schemas = schemas(e, plugins)?;
                let generator = job.steps().into_iter().nth(n.wrapping_sub(1)).map(|s| s.generator).unwrap_or_default();
                let kind = schemas.rules(&generator).and_then(|r| r.into_iter().find(|r| r.name == key)).map_or(ParamKind::Text, |r| r.kind);
                let value = parse_job_param(kind, text).map_err(|x| format!("{key}: {x}"))?;
                job.set_param(n, key, Some(value), &schemas).map_err(|x| x.to_string())?;
            }
        }
        Ok(if text.is_empty() { format!("removed {key} from step {n}") } else { format!("set {key} of step {n}") })
    })
}

/// The generators, run on one snapshot of the board.
struct Generate {
    registry: Generators,
    snapshot: Snapshot,
    tasks: JobTasks,
    /// The job and the board's output settings, which its steps override.
    job: Job,
    board: BoardSettings,
    /// The job's path and name templates.
    templates: Result<JobTemplates, PathTemplateError>,
    /// When the run started, the same for every name of it.
    date: JobDate,
    out_dir: PathBuf,
    /// The enabled steps above the one step being run, with their numbers; empty when the whole
    /// job runs.
    above: Vec<(usize, JobStep)>,
}

impl StepRunner for Generate {
    fn generate(&self, number: usize, step: &JobStep, earlier: &[GeneratedFile]) -> Result<Vec<GeneratedFile>, String> {
        // Run alone, the Gerber job file still describes what the steps above it make; their
        // files are generated for that only, and not written.
        let mut described = Vec::new();
        if step.generator == "gerber_job" {
            for (n, above) in self.above.iter().filter(|(_, s)| s.generator != "gerber_job") {
                let made = self.generate(*n, above, &described);
                if self.tasks.cancelled() {
                    return Err("cancelled".into());
                }
                // As in a run of the whole job, a step that fails, or that writes a file a step
                // above it writes, is left out.
                let taken = |f: &GeneratedFile| described.iter().any(|d| d.name.to_lowercase() == f.name.to_lowercase());
                if let Ok(made) = made
                    && !made.iter().any(taken)
                {
                    described.extend(made);
                }
            }
        }
        let earlier = if described.is_empty() { earlier } else { &described };
        if step.source != JobSource::Board {
            return Err(format!("there is no {} data to generate from yet", step.source.as_str()));
        }
        let generator = self.registry.get(&step.generator).ok_or_else(|| format!("unknown generator `{}`", step.generator))?;
        let effective = self.job.effective_settings(number, &self.board).map_err(|e| e.to_string())?;
        let settings = Settings::from_map(effective.into_iter().map(|(k, s)| (k, s.value)).collect());
        generator.settings().validate(&settings)?;
        let snapshot = match &step.variant {
            Some(v) => Snapshot::new(with_variant(&self.snapshot.board, v)?, self.snapshot.name.clone()),
            None => self.snapshot.clone(),
        };
        let templates = self.templates.as_ref().map_err(ToString::to_string)?;
        let board = &snapshot.board;
        let variant = settings.get_str("variant").map(str::to_owned).or_else(|| board.active_variant().map(|v| v.name.clone()));
        let vars = |name: &str, given: GivenVars<'_>| variable_value(board, name, given);
        let ctx = TemplateCtx { project: &snapshot.name, date: self.date, root: &self.out_dir, vars: &vars };
        let variant = variant.as_deref();
        let mut sink = OutputSink::new();
        // The Gerber job file describes the files already there, by their paths from its own
        // folder; they are not its own output.
        let given = if generator.id() == "gerber_job" { earlier } else { &[] };
        if !given.is_empty() {
            let own = format!("{}-job.gbrjob", snapshot.name);
            let item = OutputItem { step: number, variant, layer: None, default_name: &own };
            let path = templates.output_paths(&[item], &ctx).map_err(|e| e.to_string())?;
            let folder = path.first().and_then(|p| p.parent()).unwrap_or(Path::new(""));
            for f in given {
                sink.push_bytes(path_from(&self.out_dir, folder, &f.name), f.bytes.clone());
            }
        }
        generator.generate_ctx(&snapshot, &settings, &mut sink, &self.tasks)?;
        let layers: Vec<Option<String>> = sink.files().iter().skip(given.len()).map(|f| sink.layer(&f.name).map(|l| board.layer_name(l))).collect();
        let made: Vec<_> = sink.into_files().into_iter().skip(given.len()).collect();
        let items: Vec<OutputItem> = made
            .iter()
            .zip(&layers)
            .map(|(f, layer)| OutputItem { step: number, variant, layer: layer.as_deref(), default_name: &f.name })
            .collect();
        let paths = templates.output_paths(&items, &ctx).map_err(|e| e.to_string())?;
        Ok(paths.into_iter().zip(made).map(|(path, f)| GeneratedFile { name: path.to_string_lossy().into_owned(), bytes: f.bytes }).collect())
    }
}

/// `board` with the variant `name` active, or none for `base`.
fn with_variant(board: &Board, name: &str) -> Result<Arc<Board>, String> {
    let id = if name.eq_ignore_ascii_case("base") {
        None
    } else {
        Some(board.variants.iter().find(|v| v.name == name).ok_or_else(|| format!("no variant named '{name}'"))?.uuid.clone())
    };
    let mut board = board.clone();
    board.set_active_variant(id.as_deref());
    Ok(Arc::new(board))
}

struct Monitor<'a>(&'a TaskCtx);

impl JobMonitor for Monitor<'_> {
    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }
    fn progress(&self, done: usize, total: usize) {
        self.0.progress(done, total);
    }
}

/// The reply of a run: how each step went, then the zone warnings. An error unless all succeeded.
fn report(name: &str, dir: &Path, results: &[StepResult], warnings: &[String]) -> Reply {
    if results.iter().any(|r| r.state == StepState::Cancelled) {
        return Reply::error(format!("output job `{name}` was cancelled: nothing was written"));
    }
    let done = results.iter().filter(|r| r.state == StepState::Done).count();
    let disabled = results.iter().filter(|r| r.state == StepState::Disabled).count();
    let ran = results.len() - disabled;
    let skipped = if disabled == 0 { String::new() } else { format!(", {disabled} disabled") };
    let mut out = format!("output job `{name}`: {done} of {ran} steps succeeded{skipped}, output in {}", dir.display());
    for r in results {
        let files: Vec<String> = r.files.iter().map(|f| f.strip_prefix(dir).unwrap_or(f).display().to_string()).collect();
        let how = match r.state {
            StepState::Done => format!("done: {}", if files.is_empty() { "no files".into() } else { files.join(", ") }),
            StepState::Disabled => "disabled, not run".into(),
            _ => format!("failed: {}", r.message),
        };
        out.push_str(&format!("\nstep {} {}: {how}", r.step, r.generator));
    }
    for w in warnings {
        out.push('\n');
        out.push_str(w);
    }
    if done == ran { Reply::text(out) } else { Reply::error(out) }
}

/// Run the job as one foreground job, on a snapshot of the board as it is now.
fn run(e: &mut Engine, p: &Params, plugins: &PluginState) -> Result<Reply, String> {
    let project = project_dir(e)?;
    let mut job = Job::load(&project, name(p, "job")).map_err(|x| x.to_string())?;
    let only = p.get("step").map(|_| number(p, "step")).transpose()?;
    if job.steps().is_empty() {
        return Err(format!("output job `{}` has no steps", job.name()));
    }
    if !(1..=job.steps().len()).any(|n| job.enabled(n)) {
        let name = job.name();
        return Err(format!("output job `{name}` has no enabled step; enable one with job.set {name} STEP enabled true"));
    }
    // The templates are of the job as written, so read them before it is narrowed to one step.
    let templates = JobTemplates::of(&job);
    let mut above = Vec::new();
    if let Some(n) = only {
        let (name, steps) = (job.name().to_owned(), job.steps());
        if !(1..=steps.len()).contains(&n) {
            return Err(JobError::NoStep(n, steps.len()).to_string());
        }
        if !job.enabled(n) {
            return Err(format!("step {n} of output job `{name}` is disabled; enable it with job.set {name} {n} enabled true"));
        }
        above = (1..n).zip(steps).filter(|(i, _)| job.enabled(*i)).collect();
        // Only in memory: the file is not written.
        for i in (1..=job.steps().len()).filter(|i| *i != n) {
            job.set_enabled(i, false).map_err(|x| x.to_string())?;
        }
    }
    let dir = match p.str("dir").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d),
        None => default_output_dir(&project, job.name()),
    };
    let run_variant = p.str("variant").filter(|v| !v.is_empty()).map(|v| variant(e, v)).transpose()?;
    let registry = e.output_registry(&plugins.exporter_generators()).map_err(|x| x.0)?;
    let board_settings = board_settings(e, &registry)?;
    let (source, board_name) = e.output_source().map_err(|x| x.0)?;
    // The revision of the design as it would be saved, before any refill for output.
    let text = e.s().map_err(|x| x.0)?.to_kicad_string();
    let uuids = ticad_core::capture_uuid_sequence();
    let date = JobDate::from_unix(e.eco_now_ms() / 1000);
    let title = format!("Run output job {}", job.name());
    let (job_name, out_dir) = (job.name().to_owned(), dir.clone());
    Ok(e.run_job(
        "job.run",
        &title,
        move |ctx| {
            ticad_core::with_captured_uuid_sequence(uuids, || {
                let revision: String = ticad_project::board_hash(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                let (mut board, warnings) = ticad_engine::refill_for_output(&source, ctx)?;
                // For the steps that name none; the saved design and its revision stay as they are.
                if let Some(v) = &run_variant {
                    board = with_variant(&board, v)?;
                }
                let snapshot = Snapshot::new(board, board_name);
                let runner = Generate {
                    registry,
                    snapshot,
                    tasks: ctx.tasks(),
                    job: job.clone(),
                    board: board_settings,
                    templates,
                    date,
                    out_dir: dir.clone(),
                    above,
                };
                let mut results = run_job(&job, &JobCtx { out_dir: &dir, revision: &revision, runner: &runner, monitor: &Monitor(ctx) });
                results.retain(|r| only.is_none_or(|n| r.step == n));
                Ok::<_, String>((results, warnings))
            })
        },
        move |_, out| match out.and_then(|r| r) {
            Ok((results, warnings)) => report(&job_name, &out_dir, &results, &warnings),
            Err(e) => Reply::error(format!("output job `{job_name}`: {e}")),
        },
    ))
}

fn reply(r: Result<String, String>) -> Reply {
    r.map_or_else(Reply::error, Reply::text)
}

pub fn register(reg: &mut Registry, plugins: Arc<PluginState>) -> Result<(), String> {
    reg.register(
        spec(
            "job.new",
            "New Output Job",
            "Create an empty output job file beside the board.",
            vec![job_param()],
            "job.new release",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply((|| {
                let dir = project_dir(e)?;
                let path = Job::new(name(p, "job")).and_then(|j| j.create(&dir)).map_err(|x| x.to_string())?;
                Ok(format!("created {}", path.display()))
            })())
        }),
    )?;

    let add_plugins = Arc::clone(&plugins);
    reg.register(
        spec(
            "job.add_step",
            "Add Output Job Step",
            "Add a generator to an output job, with its parameters as key=value words checked against the generator's settings.",
            vec![
                job_param(),
                ParamSpec::required("generator", ParamType::Text).doc("Generator ID, for example gerber or excellon."),
                ParamSpec::optional("settings", ParamType::Text, Value::Text(String::new()))
                    .rest()
                    .doc("Generator settings as key=value words. A list is comma-separated words or a TOML array; write texts inside it in single quotes."),
                ParamSpec::optional("variant", ParamType::Text, Value::Text(String::new()))
                    .doc("Assembly variant, or base; empty leaves the active variant of the run."),
                ParamSpec::optional("source", ParamType::Text, Value::Text("board".into()))
                    .doc("Data source of the step.")
                    .choices(["board", "panel", "drawing"]),
                ParamSpec::optional_keep("at", ParamType::Int).doc("Step number of the new step; the end by default."),
            ],
            "job.add_step release gerber",
        ),
        Box::new(move |e: &mut Engine, p: &Params| reply(add_step(e, p, &add_plugins))),
    )?;

    reg.register(
        spec(
            "job.remove_step",
            "Remove Output Job Step",
            "Remove one step from an output job.",
            vec![job_param(), step_param()],
            "job.remove_step release 1",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(number(p, "step").and_then(|n| {
                change(e, p, |job| {
                    job.remove_step(n).map_err(|x| x.to_string())?;
                    Ok(format!("removed step {n}"))
                })
            }))
        }),
    )?;

    reg.register(
        spec(
            "job.move_step",
            "Move Output Job Step",
            "Move a step of an output job to another place in the run order.",
            vec![job_param(), step_param(), ParamSpec::required("to", ParamType::Int).doc("New step number.")],
            "job.move_step release 2 1",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(number(p, "step").and_then(|from| {
                let to = number(p, "to")?;
                change(e, p, |job| {
                    job.move_step(from, to).map_err(|x| x.to_string())?;
                    Ok(format!("moved step {from} to {to}"))
                })
            }))
        }),
    )?;

    let import_plugins = Arc::clone(&plugins);
    reg.register(
        spec(
            "job.import",
            "Import Output Job",
            "Copy an output job from another project beside this board, re-basing its output paths and listing each step kept disabled because its generator, variant, layers or settings are not available here.",
            vec![
                ParamSpec::required("file", ParamType::Text).doc("The other project's <name>.ticad_job file; a relative path starts beside the board."),
                ParamSpec::optional("as", ParamType::Text, Value::Text(String::new()))
                    .rest()
                    .doc("Name of the imported job; the source file's name by default."),
            ],
            "job.import ../other/release.ticad_job",
        ),
        Box::new(move |e: &mut Engine, p: &Params| reply(import(e, p, &import_plugins))),
    )?;

    let set_plugins = Arc::clone(&plugins);
    reg.register(
        spec(
            "job.set",
            "Set Output Job Step Value",
            "Set the variant, data source, enabled state or one generator parameter of an output job step, or with step 0 a job-level override of the board's output settings; an empty value removes it.",
            vec![
                job_param(),
                ParamSpec::required("step", ParamType::Int).doc("Step number, counted from 1; 0 for a setting of the whole job."),
                ParamSpec::required("key", ParamType::Text)
                    .doc("variant, source, enabled or a setting of the step's generator; with step 0, GENERATOR.SETTING."),
                ParamSpec::optional("value", ParamType::Text, Value::Text(String::new()))
                    .rest()
                    .doc("New value; empty removes the variant or parameter. A list is comma-separated words or a TOML array; write texts inside it in single quotes."),
            ],
            "job.set release 1 units inch",
        ),
        Box::new(move |e: &mut Engine, p: &Params| reply(set(e, p, &set_plugins))),
    )?;

    let explain_plugins = Arc::clone(&plugins);
    let mut s = spec(
        "job.explain",
        "Explain Output Job Step",
        "Print the settings a step of an output job generates with, and for each whether it comes from the board's ticad.toml, the job's overrides or the step, or is the generator's default.",
        vec![job_param(), step_param()],
        "job.explain release 1",
    );
    s.read_only = true;
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| reply(explain(e, p, &explain_plugins))))?;

    let mut s = spec(
        "job.run",
        "Run Output Job",
        "Generate all outputs of an output job from one snapshot of the board with the board's output settings and the job's overrides of them, name them by the job's path and file-name templates, report each step's success or failure, and record the written files in outputs.lock.",
        vec![
            job_param(),
            ParamSpec::optional("dir", ParamType::Text, Value::Text(String::new()))
                .doc("Output folder; outputs/<job> beside the board by default."),
            ParamSpec::optional_keep("step", ParamType::Int).doc("Run only this step, counted from 1; every enabled step by default."),
            ParamSpec::optional("variant", ParamType::Text, Value::Text(String::new()))
                .doc("Assembly variant, or base, for the steps that name none; the board's active variant by default."),
        ],
        "job.run release",
    );
    s.long = true;
    reg.register(s, Box::new(move |e: &mut Engine, p: &Params| run(e, p, &plugins).unwrap_or_else(Reply::error)))
}
