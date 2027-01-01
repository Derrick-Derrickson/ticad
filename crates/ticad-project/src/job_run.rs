//! Running an output job (REQ_OUT_152, REQ_OUT_153, ARCH_OUT_009): every enabled step in order,
//! one result per step, and a record of what was written.
//!
//! The generators live above this crate, so the caller runs them through a [`StepRunner`] and
//! hands over progress and cancellation of its background job through a [`JobMonitor`]. All files
//! are generated first, then staged under temporary names and renamed into place: a cancelled run
//! leaves the output folder as it was.
//!
//! The record, `outputs.lock` in the output folder, names each written file with the revision of
//! the board it was generated from and its SHA-256, sorted by path. It also names the step that
//! wrote the file, by its number and [`Job::step_fingerprint`]; [`step_records`] reads that back.
//!
//! A job with `allow_outside_output_root = true` may also write files outside the output folder.
//! The record names such a file by the `..` or absolute path it was written to.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::job::{Job, JobStep};
use crate::job_template::{JobTemplates, absolute_in, file_key};

/// The record of the generated files, in the output folder.
pub const LOCK_FILE: &str = "outputs.lock";

/// A file a step's generator made: the path it is written to, relative to the output folder, and
/// its contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Runs the generator of one step.
pub trait StepRunner {
    /// Generate the files of `step`, the job's step `number` counted from 1, from the snapshot
    /// of its data source, under the names they are written to. `earlier` holds the files of the
    /// steps before it, for generators that describe other outputs.
    fn generate(&self, number: usize, step: &JobStep, earlier: &[GeneratedFile]) -> Result<Vec<GeneratedFile>, String>;
}

/// The background job a run belongs to (ARCH_CORE_004).
pub trait JobMonitor {
    fn cancelled(&self) -> bool;
    fn progress(&self, done: usize, total: usize);
}

/// What a run needs beside the job.
pub struct JobCtx<'a> {
    /// The output folder.
    pub out_dir: &'a Path,
    /// The revision of the board the runner's snapshot was taken from.
    pub revision: &'a str,
    pub runner: &'a dyn StepRunner,
    pub monitor: &'a dyn JobMonitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Done,
    Failed,
    /// The step is disabled in the job and was not run.
    Disabled,
    /// The run was cancelled: nothing of any step was written.
    Cancelled,
}

/// How one step went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepResult {
    /// The step's number, counted from 1.
    pub step: usize,
    pub generator: String,
    pub state: StepState,
    /// Why the step failed; empty otherwise.
    pub message: String,
    /// The files now in the output folder from this step.
    pub files: Vec<PathBuf>,
}

/// One line of the record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputRecord {
    /// Relative to the output folder; `..` or absolute for a file outside it.
    pub path: String,
    pub generator: String,
    pub revision: String,
    pub sha256: String,
    /// The number the writing step had; absent in records made before steps were noted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// [`Job::step_fingerprint`] of the writing step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
}

/// The recorded files of one step of a job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepRecords {
    /// Positions in the record of the files the step wrote.
    pub files: Vec<usize>,
    /// The step has been changed since it wrote `files`.
    pub outdated: bool,
    /// The record holds files that may be the step's but cannot be told from another step's.
    pub unsure: bool,
}

/// Which of `records` each step of `job` wrote, in step order. A file goes to the step with the
/// writer's definition, the number deciding between equal ones; a record without a definition
/// goes to the only step of its generator. A step with no file of its present definition takes
/// those written under its number by an earlier one, as outdated.
pub fn step_records(job: &Job, records: &[OutputRecord]) -> Vec<StepRecords> {
    let steps = job.steps();
    let definitions: Vec<Option<String>> = (1..=steps.len()).map(|n| job.step_fingerprint(n)).collect();
    let mut out = vec![StepRecords::default(); steps.len()];
    let mut earlier = Vec::new();
    for (at, r) in records.iter().enumerate() {
        let may: Vec<usize> = (0..steps.len())
            .filter(|&i| match &r.definition {
                Some(_) => definitions[i] == r.definition,
                None => steps[i].generator == r.generator,
            })
            .collect();
        let numbered = r.step.and_then(|n| n.checked_sub(1));
        match (may.as_slice(), numbered.filter(|i| may.contains(i))) {
            (&[i], _) | (_, Some(i)) => out[i].files.push(at),
            ([], None) => {
                if let Some(i) = numbered.filter(|&i| steps.get(i).is_some_and(|s| s.generator == r.generator)) {
                    earlier.push((i, at));
                }
            }
            (_, None) => may.iter().for_each(|&i| out[i].unsure = true),
        }
    }
    let current: Vec<bool> = out.iter().map(|s| !s.files.is_empty()).collect();
    for (i, at) in earlier {
        if !current[i] {
            out[i].files.push(at);
            out[i].outdated = true;
        }
    }
    out
}

#[derive(Serialize, Deserialize)]
struct Lock {
    version: u32,
    #[serde(default)]
    file: Vec<OutputRecord>,
}

/// The record of the output folder `dir`, sorted by path; empty if nothing was generated there.
pub fn read_lock(dir: &Path) -> Result<Vec<OutputRecord>, String> {
    let path = dir.join(LOCK_FILE);
    let bad = |e: String| format!("{}: {e}", path.display());
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(bad(e.to_string())),
    };
    let lock: Lock = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
    if lock.version != 1 {
        return Err(bad(format!("unsupported record version {}", lock.version)));
    }
    Ok(lock.file)
}

/// Run all enabled steps of `job` in order. A failing step does not stop the others; its files are not
/// written. Call it from the background job `ctx.monitor` stands for.
pub fn run_job(job: &Job, ctx: &JobCtx) -> Vec<StepResult> {
    let steps = job.steps();
    let mut results: Vec<StepResult> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| StepResult { step: i + 1, generator: s.generator.clone(), state: StepState::Done, message: String::new(), files: Vec::new() })
        .collect();
    let mut files = Vec::new();
    // The step index of each of `files`, and of each name taken.
    let mut owners = Vec::new();
    let mut names = BTreeMap::new();
    let allow_outside = JobTemplates::of(job).is_ok_and(|t| t.allow_outside_root);
    for (i, step) in steps.iter().enumerate() {
        ctx.monitor.progress(i, steps.len());
        if ctx.monitor.cancelled() {
            return cancelled(results);
        }
        if !job.enabled(i + 1) {
            results[i].state = StepState::Disabled;
            continue;
        }
        let made = ctx.runner.generate(i + 1, step, &files);
        // A generator stopped by the cancellation reports an error that is not the step's.
        if ctx.monitor.cancelled() {
            return cancelled(results);
        }
        match made.and_then(|made| check_names(&made, &names, ctx.out_dir, allow_outside).map(|()| made)) {
            Ok(made) => {
                for f in made {
                    names.insert(file_key(ctx.out_dir, &f.name), i);
                    owners.push(i);
                    files.push(f);
                }
            }
            Err(e) => fail(&mut results[i], e),
        }
    }
    let definitions: Vec<Option<String>> = (1..=steps.len()).map(|n| job.step_fingerprint(n)).collect();
    if !publish(ctx, &files, &owners, &definitions, &mut results) {
        return cancelled(results);
    }
    ctx.monitor.progress(steps.len(), steps.len());
    results
}

fn fail(result: &mut StepResult, message: String) {
    result.state = StepState::Failed;
    result.message = message;
}

fn cancelled(mut results: Vec<StepResult>) -> Vec<StepResult> {
    for r in &mut results {
        r.state = StepState::Cancelled;
        r.message.clear();
        r.files.clear();
    }
    results
}

/// A path that stays inside the folder it is relative to.
fn is_plain(name: &str) -> bool {
    Path::new(name).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Every name must be a path inside the output folder, or one that leaves it if the job allows
/// that, and be no other file of the run nor the record.
fn check_names(files: &[GeneratedFile], taken: &BTreeMap<String, usize>, out_dir: &Path, allow_outside: bool) -> Result<(), String> {
    let lock = file_key(out_dir, LOCK_FILE);
    let mut own = BTreeSet::new();
    for f in files {
        let name = f.name.as_str();
        // A drive letter is an absolute path on some systems only.
        let foreign = matches!(name.as_bytes(), [d, b':', b'/', ..] if d.is_ascii_alphabetic()) && !Path::new(name).has_root();
        let leaves = Path::new(name).has_root() || name.starts_with("../");
        let usable = !name.is_empty()
            && !name.contains('\\')
            && !name.ends_with('/')
            && !foreign
            && (is_plain(name) || (allow_outside && leaves));
        let key = file_key(out_dir, name);
        if !usable || key == lock {
            return Err(format!("`{name}` cannot be used as an output file name"));
        }
        if let Some(i) = taken.get(&key) {
            return Err(format!("`{name}` is also written by step {}", i + 1));
        }
        if !own.insert(key) {
            return Err(format!("`{name}` is written twice"));
        }
    }
    Ok(())
}

/// Where the file `name` goes.
fn target(out_dir: &Path, name: &str) -> PathBuf {
    // Folders cannot be made through `..` of a folder that is not there yet.
    if is_plain(name) { out_dir.join(name) } else { absolute_in(out_dir, name) }
}

/// A file waiting to be put in place.
enum Staged {
    /// The file on disk has these bytes already, and is left alone.
    Unchanged,
    Temp(PathBuf),
    Not,
}

/// The temporary files and the folders made for them. Dropping it removes the temporary files not
/// renamed, and the folders that hold nothing.
#[derive(Default)]
struct Staging {
    files: Vec<Staged>,
    folders: Vec<PathBuf>,
}

impl Staging {
    fn stage(&mut self, path: &Path, bytes: &[u8]) -> std::io::Result<Staged> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        if std::fs::read(path).is_ok_and(|old| old == bytes) {
            return Ok(Staged::Unchanged);
        }
        if let Some(parent) = path.parent() {
            let mut missing: Vec<PathBuf> = parent.ancestors().take_while(|a| !a.as_os_str().is_empty() && !a.exists()).map(Path::to_owned).collect();
            missing.reverse();
            self.folders.append(&mut missing);
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".tmp{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        let tmp = PathBuf::from(tmp);
        let mut file = std::fs::File::create_new(&tmp)?;
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(Staged::Temp(tmp))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        for f in &self.files {
            // A renamed file is no longer there under its temporary name.
            if let Staged::Temp(tmp) = f {
                let _ = std::fs::remove_file(tmp);
            }
        }
        for folder in self.folders.iter().rev() {
            // Fails, as it should, for a folder that now holds an output.
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// Write the files of the steps that succeeded and record them. `false` if cancelled, with the
/// output folder untouched; once the renaming starts the run finishes.
fn publish(
    ctx: &JobCtx,
    files: &[GeneratedFile],
    owners: &[usize],
    definitions: &[Option<String>],
    results: &mut [StepResult],
) -> bool {
    let mut staging = Staging::default();
    for (f, &owner) in files.iter().zip(owners) {
        if ctx.monitor.cancelled() {
            return false;
        }
        let mut staged = Staged::Not;
        if results[owner].state != StepState::Failed {
            let path = target(ctx.out_dir, &f.name);
            match staging.stage(&path, &f.bytes) {
                Ok(s) => staged = s,
                Err(e) => fail(&mut results[owner], format!("{}: {e}", path.display())),
            }
        }
        staging.files.push(staged);
    }
    if ctx.monitor.cancelled() {
        return false;
    }

    let mut records = Vec::new();
    let mut renamed_in = BTreeSet::new();
    for ((f, &owner), staged) in files.iter().zip(owners).zip(&staging.files) {
        let path = target(ctx.out_dir, &f.name);
        match staged {
            Staged::Not => continue,
            Staged::Unchanged => {}
            Staged::Temp(tmp) => {
                if results[owner].state == StepState::Failed {
                    continue;
                }
                if let Err(e) = std::fs::rename(tmp, &path) {
                    fail(&mut results[owner], format!("{}: {e}", path.display()));
                    continue;
                }
                renamed_in.extend(path.parent().map(Path::to_owned));
            }
        }
        records.push(OutputRecord {
            path: f.name.clone(),
            generator: results[owner].generator.clone(),
            revision: ctx.revision.to_owned(),
            sha256: Sha256::digest(&f.bytes).iter().map(|b| format!("{b:02x}")).collect(),
            step: Some(owner + 1),
            definition: definitions[owner].clone(),
        });
        results[owner].files.push(path);
    }
    for dir in renamed_in {
        // The files are complete whether or not the folder can be flushed.
        let _ = ticad_platform::sync_dir(&dir);
    }
    if let Err(e) = record(ctx.out_dir, records) {
        for r in results.iter_mut().filter(|r| !r.files.is_empty()) {
            fail(r, format!("written, but not recorded: {e}"));
        }
    }
    true
}

/// Add `new` to the record of `dir`; files recorded before and not written now stay recorded.
fn record(dir: &Path, new: Vec<OutputRecord>) -> Result<(), String> {
    if new.is_empty() {
        return Ok(());
    }
    let mut all: BTreeMap<String, OutputRecord> = read_lock(dir)?.into_iter().map(|r| (r.path.clone(), r)).collect();
    all.extend(new.into_iter().map(|r| (r.path.clone(), r)));
    // Not there yet if every file of the run is outside it.
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = toml::to_string(&Lock { version: 1, file: all.into_values().collect() }).map_err(|e| e.to_string())?;
    crate::project::write_atomic(&dir.join(LOCK_FILE), &text).map_err(|e| e.to_string())
}
