//! Importing an output job from another project (T4.064, REQ_OUT_146).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ticad_edit::Registry;
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Reply};
use ticad_project::{Job, JobError, JobSchemas, JobTarget, ParamKind, ParamRule, StepProblem, import_job};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-job-import-{tag}-{}", std::process::id()));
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
        for entry in std::fs::read_dir(dir).unwrap() {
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

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap_or_else(|| panic!("not a command: {line}"));
    reg.invoke(e, &id, params)
}

fn ok(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let r = run(reg, e, line);
    assert!(!r.is_error, "{line}: {}", r.text);
    r
}

/// A saved board with `copper` copper layers in `dir`.
fn project(reg: &Registry, dir: &Path, copper: usize, variants: &[&str]) -> Engine {
    std::fs::create_dir_all(dir).unwrap();
    let mut e = Engine::new();
    ok(reg, &mut e, &format!("board.new \"{}\"", dir.join("amp.kicad_pcb").display()));
    ok(reg, &mut e, &format!("stack.set_copper_count {copper}"));
    for v in variants {
        ok(reg, &mut e, &format!("variant.add {v}"));
    }
    ok(reg, &mut e, "board.save");
    e
}

/// The job of the 4-layer project: comments, a step that fits anywhere and three that do not.
const FOUR_LAYER_JOB: &str = r#"# Release outputs.
version = 1

[[step]]
generator = "gerber"
params = { layers = ["F_Cu", "In1_Cu", "In2_Cu", "B_Cu"], include_vias = { "In1.Cu" = false } }

[[step]]
generator = "excellon"  # drills

[[step]]
generator = "position"
variant = "Pro"

[[step]]
generator = "vendor_plot"
"#;

// req: REQ_OUT_146
#[test]
fn req_out_146_import_job_from_another_project() {
    let dir = TempDir::new("layers");
    let reg = registry();
    let (four, two) = (dir.0.join("four"), dir.0.join("two"));
    drop(project(&reg, &four, 4, &["Pro"]));
    std::fs::write(Job::path(&four, "release").unwrap(), FOUR_LAYER_JOB).unwrap();
    let before = tree(&four);
    let mut e = project(&reg, &two, 2, &[]);

    let file = Job::path(&four, "release").unwrap();
    let reply = ok(&reg, &mut e, &format!("job.import \"{}\"", file.display()));
    let line = |start: &str| reply.text.lines().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("no {start}: {}", reply.text));
    assert!(reply.text.contains("4 steps, 3 disabled"), "{}", reply.text);
    assert!(line("step 1 gerber").contains("the board has no layer In1_Cu, In2_Cu"), "{}", reply.text);
    assert!(line("step 1 gerber").contains("the board has no layer In1.Cu"), "{}", reply.text);
    assert!(line("step 3 position").contains("no variant `Pro`"), "{}", reply.text);
    assert!(line("step 4 vendor_plot").contains("no generator `vendor_plot`"), "{}", reply.text);
    // Each says what to do about it.
    for n in ["step 1 gerber", "step 3 position", "step 4 vendor_plot"] {
        assert!(line(n).contains("job."), "{}", reply.text);
    }
    assert!(!reply.text.contains("step 2"), "{}", reply.text);

    // Every step is kept, in order and with its settings; the source is left alone.
    let job = Job::load(&two, "release").unwrap();
    let source = Job::parse("release", FOUR_LAYER_JOB).unwrap();
    assert_eq!(job.steps(), source.steps());
    assert_eq!((1..=4).map(|n| job.enabled(n)).collect::<Vec<_>>(), [false, true, false, false]);
    let text = job.to_text();
    assert!(text.starts_with("# Release outputs.\n") && text.contains("# drills"), "{text}");
    assert_eq!(tree(&four), before);

    // A run generates the enabled steps only.
    let out = dir.0.join("out");
    let ran = ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert!(ran.text.contains("1 of 1 steps succeeded, 3 disabled"), "{}", ran.text);
    assert!(ran.text.contains("step 1 gerber: disabled, not run"), "{}", ran.text);
    let written = tree(&out);
    assert!(written.keys().any(|k| k.ends_with(".drl")) && !written.keys().any(|k| k.ends_with(".gbr")), "{:?}", written.keys());

    // A step is enabled again only once it fits the board.
    let refused = run(&reg, &mut e, "job.set release 1 enabled true");
    assert!(refused.is_error && refused.text.contains("In1_Cu"), "{}", refused.text);
    ok(&reg, &mut e, "job.set release 1 layers F_Cu,B_Cu");
    ok(&reg, &mut e, "job.set release 1 include_vias");
    ok(&reg, &mut e, "job.set release 1 enabled true");
    assert!(Job::load(&two, "release").unwrap().enabled(1));
    let ran = ok(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert!(ran.text.contains("2 of 2 steps succeeded, 2 disabled"), "{}", ran.text);

    // Nothing enabled is nothing to run.
    ok(&reg, &mut e, "job.set release 1 enabled false");
    ok(&reg, &mut e, "job.set release 2 enabled false");
    let ran = run(&reg, &mut e, "job.run release");
    assert!(ran.is_error && ran.text.contains("enabled"), "{}", ran.text);

    // An existing job is not replaced; another name is.
    let again = run(&reg, &mut e, &format!("job.import \"{}\"", file.display()));
    assert!(again.is_error && again.text.contains("as NAME"), "{}", again.text);
    ok(&reg, &mut e, &format!("job.import \"{}\" as second", file.display()));
    assert_eq!(Job::load(&two, "second").unwrap().steps().len(), 4);
    assert_eq!(tree(&four), before);
}

/// A board with front and back copper, and the generator `plot`.
struct Target;

impl JobSchemas for Target {
    fn rules(&self, generator: &str) -> Option<Vec<ParamRule>> {
        let rule = |name: &str, kind| ParamRule { name: name.into(), kind, required: false };
        (generator == "plot").then(|| vec![rule("layers", ParamKind::TextList), rule("digits", ParamKind::Int), rule("files", ParamKind::Any)])
    }
}

impl JobTarget for Target {
    fn has_variant(&self, _: &str) -> bool {
        false
    }
    fn has_layer(&self, name: &str) -> bool {
        ["F_Cu", "B_Cu"].contains(&name)
    }
}

#[test]
fn job_import_rebases_paths_and_keeps_disabled_steps() {
    let dir = TempDir::new("paths");
    let (from, to) = (dir.0.join("a/proj"), dir.0.join("b/c/proj"));
    std::fs::create_dir_all(&from).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    let job = format!(
        r#"version = 1
allow_outside_output_root = true
output_path = "{from}/fab/rev-${{REVISION}}"

[[step]]
generator = "plot"
output_path = "../../../shared"  # for the whole office
base = 1

[[step]]
generator = "plot"
enabled = false
output_path = "gerbers/${{VARIANT}}"

[[step]]
generator = "plot"
variant = "base"
output_path = "{elsewhere}"
params = {{ files = [{{ name = "assy", layers = ["F_Cu", "User_1"] }}], digits = "four", colour = 1 }}
"#,
        from = from.display().to_string().replace('\\', "/"),
        elsewhere = dir.0.join("elsewhere").display().to_string().replace('\\', "/"),
    );
    let file = Job::path(&from, "fab").unwrap();
    std::fs::write(&file, &job).unwrap();

    let report = import_job(&file, &to, Some("release"), &Target).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), job);
    let imported = Job::load(&to, "release").unwrap();
    let text = imported.to_text();
    // Inside the source project: the same place in this one, with the variable kept.
    assert!(text.contains("output_path = \"../../fab/rev-${REVISION}\""), "{text}");
    // Out of the source project: still the same folder, `a/shared`. The job's path is
    // `b/c/proj/fab/rev-…` now.
    assert!(text.contains("output_path = \"../../../../../a/shared\"  # for the whole office"), "{text}");
    // Unchanged: a path inside the project, and an absolute one outside the source project.
    assert!(text.contains("output_path = \"gerbers/${VARIANT}\""), "{text}");
    assert!(text.contains("elsewhere\"\n"), "{text}");
    assert_eq!(report.rebased.len(), 2, "{report}");

    assert_eq!((1..=3).map(|n| imported.enabled(n)).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!(report.disabled.len(), 2, "{report}");
    assert!(report.disabled[0].problems.is_empty());
    let problems = &report.disabled[1].problems;
    assert!(problems.contains(&StepProblem::Layers { key: "files".into(), names: vec!["User_1".into()] }), "{problems:?}");
    let shown = report.to_string();
    assert!(shown.contains("`digits` expects a whole number") && shown.contains("unknown parameter `colour`"), "{shown}");
    assert!(shown.contains("disabled in the source job"), "{shown}");

    assert!(matches!(import_job(&file, &to, Some("release"), &Target), Err(JobError::Exists(_))));
    assert!(matches!(import_job(&from.join("no.ticad_job"), &to, None, &Target), Err(JobError::Missing(_))));
    assert!(matches!(import_job(&file, &to, Some("../x"), &Target), Err(JobError::BadName(_))));
    let other = from.join("release.kicad_jobset");
    std::fs::write(&other, "{}").unwrap();
    let refused = import_job(&other, &to, None, &Target).unwrap_err().to_string();
    assert!(refused.contains(".ticad_job") && refused.contains("release.kicad_jobset"), "{refused}");
}
