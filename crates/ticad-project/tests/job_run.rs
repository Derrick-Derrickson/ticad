//! Running output jobs (T4.062, REQ_OUT_152, REQ_OUT_153).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sha2::{Digest, Sha256};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_edit::Registry;
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Reply};
use ticad_project::{
    GeneratedFile, Job, JobCtx, JobMonitor, JobSchemas, JobSource, JobStep, LOCK_FILE, OutputRecord, ParamKind, ParamRule,
    StepRecords, StepRunner, StepState, read_lock, run_job, step_records,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-job-run-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir` by its path relative to it.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(name, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A copy of a corpus board and the files beside it, never the corpus itself.
fn board_copy(dir: &Path) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board pic_programmer");
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if entry.file_type().unwrap().is_file() && !name.to_string_lossy().starts_with('~') {
            std::fs::write(dir.join(&name), std::fs::read(entry.path()).unwrap()).unwrap();
        }
    }
    dir.join("pic_programmer.kicad_pcb")
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap_or_else(|| panic!("not a command: {line}"));
    reg.invoke(e, &id, params)
}

fn ok(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
    r
}

fn open(reg: &Registry, dir: &Path) -> Engine {
    let board = board_copy(dir);
    let mut e = Engine::new();
    ok(reg, &mut e, &format!("board.open \"{}\"", board.display()));
    e
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

const BOM_SETTINGS: &str = "columns=[['Refs','{refs}'],['Value','{value}'],['Qty','{qty}']] group_by=['{value}']";

// req: REQ_OUT_152
#[test]
fn req_out_152_one_action_generates_all_outputs_of_a_job() {
    let dir = TempDir::new("all");
    // The single exports: `fab.export` writes Gerber, drill and placement files, and the BOM the
    // project's `ticad.toml` defines.
    std::fs::write(
        dir.0.join("ticad.toml"),
        "[[output]]\ngenerator = \"bom\"\nfile = \"{board}-bom.csv\"\ncolumns = [[\"Refs\", \"{refs}\"], [\"Value\", \"{value}\"], [\"Qty\", \"{qty}\"]]\ngroup_by = [\"{value}\"]\n\n[[output]]\ngenerator = \"gerber_job\"\n",
    )
    .unwrap();
    let reg = registry();
    let mut e = open(&reg, &dir.0);
    // A moved part leaves zone fills out of date: both routes must refill them.
    ok(&reg, &mut e, "place.move C1 x=100 y=100");

    ok(&reg, &mut e, "job.new release");
    for line in ["gerber", "excellon", "position"] {
        ok(&reg, &mut e, &format!("job.add_step release {line}"));
    }
    ok(&reg, &mut e, &format!("job.add_step release bom file={{board}}-bom.csv {BOM_SETTINGS}"));

    // Last, so that it describes all the files before it.
    ok(&reg, &mut e, "job.add_step release gerber_job");

    let single = dir.0.join("single");
    ok(&reg, &mut e, &format!("fab.export \"{}\"", single.display()));
    let out = dir.0.join("out");
    let reply = ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert!(reply.text.contains("5 of 5 steps succeeded"), "{}", reply.text);

    let mut made = tree(&out);
    let lock = made.remove(LOCK_FILE).expect("the output record");
    let expected = tree(&single);
    assert!(expected.len() > 5, "{:?}", expected.keys());
    assert_eq!(made.keys().collect::<Vec<_>>(), expected.keys().collect::<Vec<_>>());
    for (name, bytes) in &made {
        assert!(*bytes == expected[name], "{name} differs from the single export");
        assert!(reply.text.contains(name.as_str()), "{name} is not reported: {}", reply.text);
    }

    // The record names every file with the board revision and its checksum.
    let records = read_lock(&out).unwrap();
    assert_eq!(records.iter().map(|r| &r.path).collect::<Vec<_>>(), made.keys().collect::<Vec<_>>());
    for r in &records {
        assert_eq!(r.sha256, hex(&made[&r.path]), "{}", r.path);
        assert_eq!(r.revision.len(), 64);
        assert_eq!(r.revision, records[0].revision);
    }
    ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert_eq!(std::fs::read(out.join(LOCK_FILE)).unwrap(), lock, "the record is deterministic");

    // A changed design has another revision.
    ok(&reg, &mut e, "place.move C1 x=101 y=100");
    ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert_ne!(read_lock(&out).unwrap()[0].revision, records[0].revision);

    // Without a directory the outputs go beside the board.
    ok(&reg, &mut e, "job.run release");
    assert!(dir.0.join("outputs/release").join(LOCK_FILE).is_file());
}

// req: REQ_OUT_153
#[test]
fn req_out_153_success_or_failure_reported_per_output() {
    let dir = TempDir::new("status");
    let reg = registry();
    let mut e = open(&reg, &dir.0);
    ok(&reg, &mut e, "job.new release");
    for line in ["gerber", "excellon", "position"] {
        ok(&reg, &mut e, &format!("job.add_step release {line}"));
    }
    // `job.add_step` refuses a bad parameter, so put one into the file.
    let path = Job::path(&dir.0, "release").unwrap();
    let text = std::fs::read_to_string(&path).unwrap().replace(
        "generator = \"excellon\"\nsource = \"board\"\n",
        "generator = \"excellon\"\nsource = \"board\"\nparams = { colour = \"red\" }\n",
    );
    assert!(text.contains("colour"), "{text}");
    std::fs::write(&path, text).unwrap();

    let out = dir.0.join("out");
    let reply = run(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert!(reply.is_error, "a failed output makes the run fail: {}", reply.text);
    assert!(reply.text.contains("2 of 3 steps succeeded"), "{}", reply.text);
    let line = |start: &str| reply.text.lines().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("no {start}: {}", reply.text));
    assert!(line("step 1 gerber:").contains("done"), "{}", reply.text);
    assert!(line("step 2 excellon:").contains("failed") && line("step 2 excellon:").contains("colour"), "{}", reply.text);
    assert!(line("step 3 position:").contains("done"), "{}", reply.text);

    let files = tree(&out);
    assert!(files.keys().any(|f| f.ends_with(".gbr")), "{:?}", files.keys());
    assert!(files.keys().any(|f| f.ends_with("-pos.csv")), "{:?}", files.keys());
    assert!(!files.keys().any(|f| f.ends_with(".drl")), "{:?}", files.keys());
}

#[test]
fn job_step_variant_is_applied_to_its_outputs() {
    let dir = TempDir::new("variant");
    let reg = registry();
    let mut e = open(&reg, &dir.0);
    for line in ["variant.add Lite", "variant.set C1 fitted=no variant=Lite", "job.new release"] {
        ok(&reg, &mut e, line);
    }
    for (file, variant) in [("lite.csv", "Lite"), ("base.csv", "base")] {
        ok(&reg, &mut e, &format!("job.add_step release bom file={file} not_fitted=omit {BOM_SETTINGS} variant={variant}"));
    }
    let out = dir.0.join("out");
    ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    let has_c1 = |f: &str| std::fs::read_to_string(out.join(f)).unwrap().split([',', '"', ' ', '\n']).any(|w| w == "C1");
    assert!(has_c1("base.csv"));
    assert!(!has_c1("lite.csv"));
}

struct Schemas;

impl JobSchemas for Schemas {
    fn rules(&self, _: &str) -> Option<Vec<ParamRule>> {
        Some(vec![ParamRule { name: "file".into(), kind: ParamKind::Text, required: false }])
    }
}

/// A job whose step `n` writes what its `file` parameter names.
fn job(files: &[&str]) -> Job {
    let mut job = Job::new("release").unwrap();
    for f in files {
        let mut params = toml::Table::new();
        params.insert("file".into(), (*f).into());
        let step = JobStep { generator: "fake".into(), source: JobSource::Board, variant: None, params };
        job.add_step(step, None, &Schemas).unwrap();
    }
    job
}

/// Writes the comma-separated files of the step, each holding its own name; `fail` is an error.
struct Fake<F: Fn(&str)>(F);

impl<F: Fn(&str)> StepRunner for Fake<F> {
    fn generate(&self, _: usize, step: &JobStep, _: &[GeneratedFile]) -> Result<Vec<GeneratedFile>, String> {
        let file = step.params["file"].as_str().unwrap();
        (self.0)(file);
        if file == "fail" {
            return Err("no such thing".into());
        }
        Ok(file.split(',').map(|n| GeneratedFile { name: n.into(), bytes: n.as_bytes().to_vec() }).collect())
    }
}

/// Cancels from the `at`th time it is asked.
struct CancelAt {
    at: usize,
    asked: Cell<usize>,
}

impl JobMonitor for CancelAt {
    fn cancelled(&self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.asked.get() >= self.at
    }
    fn progress(&self, _: usize, _: usize) {}
}

struct Real<'a>(&'a ticad_core::jobs::JobCtx);

impl JobMonitor for Real<'_> {
    fn cancelled(&self) -> bool {
        self.0.cancelled()
    }
    fn progress(&self, done: usize, total: usize) {
        self.0.progress(done, total);
    }
}

#[test]
fn job_run_is_cancellable_and_leaves_no_partial_files() {
    let dir = TempDir::new("cancel");
    let out = dir.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("a.txt"), "from the last run").unwrap();
    let before = tree(&out);
    let job = job(&["a.txt,sub/b.txt", "c.txt", "d.txt"]);

    // Cancelled through the job system while the second step generates.
    let jobs = Arc::new(Jobs::new(2));
    let (handle_jobs, job2, out2) = (jobs.clone(), job.clone(), out.clone());
    let handle = jobs.spawn(JobClass::Foreground, "job.run", move |ctx| {
        let runner = Fake(|file: &str| {
            if file == "c.txt" {
                assert!(handle_jobs.cancel("job.run"));
            }
        });
        run_job(&job2, &JobCtx { out_dir: &out2, revision: "r", runner: &runner, monitor: &Real(ctx) })
    });
    let results = handle.recv().unwrap().unwrap();
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|r| r.state == StepState::Cancelled && r.files.is_empty()), "{results:?}");
    assert_eq!(tree(&out), before);

    // Cancelled at every point where the run looks, staging the files included.
    for at in 1.. {
        let runner = Fake(|_: &str| {});
        let monitor = CancelAt { at, asked: Cell::new(0) };
        let results = run_job(&job, &JobCtx { out_dir: &out, revision: "r", runner: &runner, monitor: &monitor });
        if results.iter().all(|r| r.state == StepState::Done) {
            assert!(at > 8, "the run looked only {at} times");
            break;
        }
        assert!(results.iter().all(|r| r.state == StepState::Cancelled), "at {at}: {results:?}");
        assert_eq!(tree(&out), before, "at {at}");
        assert!(!out.join("sub").exists(), "at {at}: a folder made for the run remains");
    }
    let after = tree(&out);
    assert_eq!(after.keys().collect::<Vec<_>>(), ["a.txt", "c.txt", "d.txt", LOCK_FILE, "sub/b.txt"]);
    assert_eq!(after["a.txt"], b"a.txt");
}

#[test]
fn job_run_refuses_unsafe_and_duplicate_file_names_and_keeps_other_records() {
    let dir = TempDir::new("names");
    let out = dir.0.join("out");
    let run = |files: &[&str]| {
        let runner = Fake(|_: &str| {});
        let monitor = CancelAt { at: usize::MAX, asked: Cell::new(0) };
        run_job(&job(files), &JobCtx { out_dir: &out, revision: "r1", runner: &runner, monitor: &monitor })
    };
    run(&["old.txt"]);
    std::fs::create_dir_all(out.join("taken")).unwrap();
    let results = run(&["a.txt", "../x.txt", "/abs.txt", "ok.txt,a.txt", LOCK_FILE, "fail", "taken", "b.txt,b.txt", "c.txt"]);
    let states: Vec<StepState> = results.iter().map(|r| r.state).collect();
    use StepState::{Done, Failed};
    assert_eq!(states, [Done, Failed, Failed, Failed, Failed, Failed, Failed, Failed, Done], "{results:?}");
    assert!(results.iter().enumerate().all(|(i, r)| r.step == i + 1 && r.generator == "fake"));
    assert!(results[3].message.contains("step 1"), "{}", results[3].message);
    assert_eq!(results[5].message, "no such thing");
    assert_eq!(results[0].files, [out.join("a.txt")]);
    assert_eq!(tree(&out).keys().collect::<Vec<_>>(), ["a.txt", "c.txt", "old.txt", LOCK_FILE]);
    assert!(!dir.0.join("x.txt").exists());
    let records = read_lock(&out).unwrap();
    assert_eq!(records.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["a.txt", "c.txt", "old.txt"]);
}

#[test]
fn job_run_writes_outside_the_output_folder_only_if_the_job_allows_it() {
    let dir = TempDir::new("outside");
    let out = dir.0.join("out");
    let absolute = dir.0.join("abs/b.txt").to_string_lossy().replace('\\', "/");
    let run = |allow: bool, files: &[&str]| {
        let mut text = format!("version = 1\nallow_outside_output_root = {allow}\n");
        for f in files {
            text.push_str(&format!("[[step]]\ngenerator = \"fake\"\nparams = {{ file = '{f}' }}\n"));
        }
        let runner = Fake(|_: &str| {});
        let monitor = CancelAt { at: usize::MAX, asked: Cell::new(0) };
        let job = Job::parse("release", &text).unwrap();
        let results = run_job(&job, &JobCtx { out_dir: &out, revision: "r1", runner: &runner, monitor: &monitor });
        results.into_iter().map(|r| r.state).collect::<Vec<_>>()
    };
    use StepState::{Done, Failed};
    assert_eq!(run(false, &["../acme/a.txt", &absolute]), [Failed, Failed]);
    assert!(!dir.0.join("acme").exists());
    // All files outside: the output folder is still made for the record.
    assert_eq!(run(true, &["../acme/a.txt", &absolute]), [Done, Done]);
    assert_eq!(std::fs::read(dir.0.join("acme/a.txt")).unwrap(), b"../acme/a.txt");
    assert!(dir.0.join("abs/b.txt").is_file());
    let recorded: Vec<String> = read_lock(&out).unwrap().into_iter().map(|r| r.path).collect();
    assert!(recorded.len() == 2 && recorded.contains(&"../acme/a.txt".to_string()) && recorded.contains(&absolute), "{recorded:?}");
    // One file under two names, and the record, are not overwritten.
    assert_eq!(run(true, &["c.txt", "../out/c.txt", "C.TXT", "../out/outputs.lock"]), [Done, Failed, Failed, Failed]);
    assert_eq!(std::fs::read(out.join("c.txt")).unwrap(), b"c.txt");
}

/// Each recorded file belongs to the step that wrote it, not to every step of its generator
/// (T4.144).
#[test]
fn recorded_files_are_told_apart_by_step() {
    let job = |steps: &[&str]| {
        let text: String = steps.iter().map(|s| format!("\n[[step]]\ngenerator = \"position\"\n{s}\n")).collect();
        Job::parse("release", &format!("version = 1\n{text}")).unwrap()
    };
    let (a, b) = ("output_path = \"a\"", "output_path = \"b\"");
    let two = job(&[a, b]);
    let record = |step: Option<usize>, definition: Option<String>| OutputRecord {
        path: "a/pos.csv".into(),
        generator: "position".into(),
        revision: String::new(),
        sha256: String::new(),
        step,
        definition,
    };
    let files = |files: &[usize]| StepRecords { files: files.to_vec(), ..Default::default() };
    let none = StepRecords::default();
    let unsure = StepRecords { unsure: true, ..Default::default() };

    let first = [record(Some(1), two.step_fingerprint(1))];
    assert_eq!(step_records(&two, &first), [files(&[0]), none.clone()]);
    // The mark is of what the step makes, so it follows the step when it is moved or disabled.
    assert_eq!(step_records(&job(&[b, a]), &first), [none.clone(), files(&[0])]);
    assert_eq!(step_records(&job(&[&format!("enabled = false\n{a}"), b]), &first), [files(&[0]), none.clone()]);
    // A step changed since it wrote a file still has it, as outdated.
    let changed = StepRecords { outdated: true, ..files(&[0]) };
    assert_eq!(step_records(&job(&["output_path = \"c\"", b]), &first), [changed.clone(), none.clone()]);
    // So does one whose settings the job now overrides.
    let overridden = format!("{}\n[overrides.position]\nunits = \"inch\"\n", two.to_text());
    assert_eq!(step_records(&Job::parse("release", &overridden).unwrap(), &first), [changed, none.clone()]);
    // Equal steps are told apart by the number.
    let twins = job(&[a, a]);
    assert_eq!(step_records(&twins, &[record(Some(2), twins.step_fingerprint(2))]), [none.clone(), files(&[0])]);
    // An older record names no step: only a sole step of its generator can claim it.
    let older = [record(None, None)];
    assert_eq!(step_records(&two, &older), [unsure.clone(), unsure]);
    assert_eq!(step_records(&job(&[a]), &older), [files(&[0])]);
}
