//! The `job.*` commands against the real generators' settings (T4.005, REQ_OUT_144).

use std::path::PathBuf;
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_edit::Registry;
use ticad_engine::{Engine, Reply};
use ticad_project::{Job, JobSource};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(reg: &Registry, e: &mut Engine, line: &str) -> Reply {
    let (id, params) = parse_line(reg, line).unwrap().unwrap_or_else(|| panic!("not a command: {line}"));
    reg.invoke(e, &id, params)
}

#[test]
fn job_commands_write_a_checked_job_beside_the_board() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-job-commands-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let reg = registry();
    let mut e = Engine::new();
    let refused = run(&reg, &mut e, "job.new release");
    assert!(refused.is_error, "a job needs a board: {}", refused.text);
    let board = dir.0.join("b.kicad_pcb");
    let made = run(&reg, &mut e, &format!("board.new \"{}\"", board.display()));
    assert!(!made.is_error, "{}", made.text);

    for line in [
        "variant.add Lite",
        "job.new release",
        "job.add_step release excellon units=inch merge_pth_npth=true",
        "job.add_step release gerber variant=Lite source=panel layers=F.Cu,B.Cu name=\"Top and bottom\" at=1",
        "job.add_step release position",
        "job.move_step release 3 2",
        "job.remove_step release 2",
        "job.set release 2 units mm",
        "job.set release 2 merge_pth_npth",
        "job.set release 2 variant base",
        "job.set release 2 source drawing",
        "job.add_step release bom file=bom.csv columns=[['Ref','{refs}']] name=\"Parts  list\"",
    ] {
        let r = run(&reg, &mut e, line);
        assert!(!r.is_error, "{line}: {}", r.text);
    }

    let job = Job::load(&dir.0, "release").unwrap();
    let steps = job.steps();
    assert_eq!(steps.len(), 3);
    assert!(steps[2].params["columns"].is_array(), "{:?}", steps[2].params);
    assert_eq!(steps[2].params["name"].as_str(), Some("Parts  list"));
    assert_eq!((steps[0].generator.as_str(), steps[0].source, steps[0].variant.as_deref()), ("gerber", JobSource::Panel, Some("Lite")));
    assert_eq!(steps[0].params["layers"].as_array().map(Vec::len), Some(2));
    assert_eq!(steps[0].params["name"].as_str(), Some("Top and bottom"));
    assert_eq!((steps[1].generator.as_str(), steps[1].source, steps[1].variant.as_deref()), ("excellon", JobSource::Drawing, Some("base")));
    assert_eq!(steps[1].params.len(), 1);
    assert_eq!(steps[1].params["units"].as_str(), Some("mm"));

    let text = job.to_text();
    for line in [
        "job.new release",
        "job.new ../x",
        "job.add_step absent gerber",
        "job.add_step release plotter",
        "job.add_step release bom file=bom.csv columns=[[\"Ref\",\"{refs}\"]]",
        "job.set release 3 columns [[\"Ref\",\"{refs}\"]]",
        "job.add_step release gerber colour=red",
        "job.add_step release excellon merge_pth_npth=maybe",
        "job.add_step release gerber variant=Nope",
        "job.add_step release gerber at=9",
        "job.set release 9 units mm",
        "job.set release 2 colour red",
        "job.set release 2 source moon",
        "job.remove_step release 0",
    ] {
        let r = run(&reg, &mut e, line);
        assert!(r.is_error, "{line} should be refused: {}", r.text);
    }
    assert_eq!(Job::load(&dir.0, "release").unwrap().to_text(), text, "a refused command writes nothing");
}

// req: REQ_OUT_155
#[test]
fn req_out_155_job_run_variant_covers_the_steps_that_name_none() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-job-variant-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let reg = registry();
    let mut e = Engine::new();
    let ok = |e: &mut Engine, line: &str| {
        let r = run(&reg, e, line);
        assert!(!r.is_error, "{line}: {}", r.text);
    };
    ok(&mut e, &format!("board.new \"{}\"", dir.0.join("amp.kicad_pcb").display()));
    ok(&mut e, "variant.add Lite");
    ok(&mut e, "variant.add Full");
    ok(&mut e, "variant.select Full");
    // The folder of each step's file shows the variant it was generated for.
    let job = "version = 1\noutput_path = \"${VARIANT}\"\n\n[[step]]\ngenerator = \"excellon\"\n\n[[step]]\ngenerator = \"position\"\nvariant = \"Full\"\n";
    std::fs::write(Job::path(&dir.0, "release").unwrap(), job).unwrap();

    for (out, variant, unnamed) in [("active", "", "Full"), ("named", "Lite", "Lite"), ("base", "base", "base")] {
        let out = dir.0.join(out);
        let variant = if variant.is_empty() { String::new() } else { format!(" variant={variant}") };
        ok(&mut e, &format!("job.run release \"{}\"{variant}", out.display()));
        let records = ticad_project::read_lock(&out).unwrap();
        let folders = |extension: &str| -> Vec<&str> {
            records.iter().filter(|r| r.path.ends_with(extension)).map(|r| r.path.split('/').next().unwrap()).collect()
        };
        let drills = folders(".drl");
        assert!(!drills.is_empty() && drills.iter().all(|f| *f == unnamed), "{variant}: {drills:?}");
        // A step that names its own variant keeps it.
        let positions = folders(".csv");
        assert!(!positions.is_empty() && positions.iter().all(|f| *f == "Full"), "{variant}: {positions:?}");
    }
    // With a step, only that step runs, for the run's variant.
    let out = dir.0.join("one-step");
    ok(&mut e, &format!("job.run release \"{}\" step=1 variant=Lite", out.display()));
    let records = ticad_project::read_lock(&out).unwrap();
    assert!(!records.is_empty() && records.iter().all(|r| r.step == Some(1) && r.path.starts_with("Lite/")), "{records:?}");
    // The run's variant is not left selected on the board.
    assert_eq!(e.board().unwrap().active_variant().map(|v| v.name.as_str()), Some("Full"));

    let out = dir.0.join("unknown");
    let r = run(&reg, &mut e, &format!("job.run release \"{}\" variant=Nope", out.display()));
    assert!(r.is_error && r.text.contains("no variant named 'Nope'"), "{}", r.text);
    assert!(!out.exists(), "an unknown variant wrote output");
}

// req: REQ_OUT_147
#[test]
fn req_out_147_job_run_names_its_files_from_the_templates() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-job-templates-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let reg = registry();
    let board = dir.0.join("amp.kicad_pcb");
    let ok = |e: &mut Engine, line: &str| {
        let r = run(&reg, e, line);
        assert!(!r.is_error, "{line}: {}", r.text);
        r
    };
    let mut e = Engine::new();
    ok(&mut e, &format!("board.new \"{}\"", board.display()));
    ok(&mut e, "variant.add Lite");
    ok(&mut e, "variant.select Lite");
    ok(&mut e, "board.save");
    // A project variable that uses a job placeholder.
    let text = std::fs::read_to_string(&board).unwrap();
    let end = text.rfind(')').unwrap();
    std::fs::write(&board, format!("{}(property \"ticad:vars.user.SUFFIX\" \"${{LAYER}}\")\n)\n", &text[..end])).unwrap();
    let mut e = Engine::new();
    e.set_eco_clock(|| 1_773_039_902_000);
    ok(&mut e, &format!("board.open \"{}\"", board.display()));

    let job = r#"version = 1
output_path = "fab/${VARIANT}"

[[step]]
generator = "gerber"
file_name = "${PROJECTNAME}-${SUFFIX}-${DATE:YYYYMMDD-hhmmss}.gbr"
params = { layers = ["F_Cu", "B_Cu"] }

[[step]]
generator = "gerber_job"
output_path = "job"

[[step]]
generator = "excellon"
variant = "base"

[[step]]
generator = "position"
file_name = "${NOPE}.csv"

[[step]]
generator = "position"
output_path = "../../../../elsewhere"
"#;
    std::fs::write(Job::path(&dir.0, "release").unwrap(), job).unwrap();
    let out = dir.0.join("out");
    let reply = run(&reg, &mut e, &format!("job.run release \"{}\"", out.display()));
    assert!(reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("3 of 5 steps succeeded"), "{}", reply.text);
    let line = |start: &str| reply.text.lines().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("no {start}: {}", reply.text));
    assert!(line("step 4 position:").contains("unknown placeholder ${NOPE}"), "{}", reply.text);
    assert!(line("step 5 position:").contains("leaves the output root"), "{}", reply.text);

    // The board's active variant where the step names none.
    let front = "amp-F.Cu-20260309-070502.gbr";
    let back = "amp-B.Cu-20260309-070502.gbr";
    for name in [front, back] {
        assert!(out.join("fab/Lite").join(name).is_file(), "{name}: {}", reply.text);
    }
    // The Gerber job file lists the final names, from its own folder.
    let described = std::fs::read_to_string(out.join("fab/Lite/job/amp-job.gbrjob")).unwrap();
    for name in [front, back] {
        assert!(described.contains(&format!("\"../{name}\"")), "{name}: {described}");
    }
    let records: Vec<String> = ticad_project::read_lock(&out).unwrap().into_iter().map(|r| r.path).collect();
    for name in [format!("fab/Lite/{front}"), format!("fab/Lite/{back}"), "fab/Lite/job/amp-job.gbrjob".into()] {
        assert!(records.contains(&name), "{name}: {records:?}");
    }
    assert!(records.iter().any(|r| r.starts_with("fab/base/") && r.ends_with(".drl")), "{records:?}");
    assert!(records.iter().all(|r| out.join(r).is_file()), "{records:?}");

    // A job may write outside its output folder.
    let job = "version = 1\nallow_outside_output_root = true\noutput_path = \"../shared\"\n\n[[step]]\ngenerator = \"excellon\"\n";
    std::fs::write(Job::path(&dir.0, "shared").unwrap(), job).unwrap();
    ok(&mut e, &format!("job.run shared \"{}\"", dir.0.join("out2").display()));
    let records = ticad_project::read_lock(&dir.0.join("out2")).unwrap();
    assert!(!records.is_empty());
    for r in records {
        assert!(r.path.starts_with("../shared/"), "{}", r.path);
        assert!(dir.0.join("out2").join(&r.path).is_file() || dir.0.join(&r.path[3..]).is_file(), "{}", r.path);
    }
}

/// `job.run NAME step=N` (T4.144): that step alone runs, and the Gerber job file still lists the
/// files of the steps above it.
#[test]
fn job_run_with_a_step_runs_that_step_alone() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-job-one-step-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let reg = registry();
    let mut e = Engine::new();
    let board = dir.0.join("b.kicad_pcb");
    let made = run(&reg, &mut e, &format!("board.new \"{}\"", board.display()));
    assert!(!made.is_error, "{}", made.text);
    let job = "version = 1\n\n[[step]]\ngenerator = \"gerber\"\n\n[[step]]\ngenerator = \"gerber_job\"\n\n\
        [[step]]\ngenerator = \"excellon\"\nenabled = false\n";
    std::fs::write(Job::path(&dir.0, "release").unwrap(), job).unwrap();

    let out = dir.0.join("out");
    let reply = run(&reg, &mut e, &format!("job.run release dir=\"{}\" step=2", out.display()));
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("1 of 1 steps succeeded"), "{}", reply.text);
    let steps: Vec<&str> = reply.text.lines().filter(|l| l.starts_with("step ")).collect();
    assert!(steps.len() == 1 && steps[0].starts_with("step 2 gerber_job: done: "), "{}", reply.text);
    let records = ticad_project::read_lock(&out).unwrap();
    assert!(records.len() == 1 && records[0].generator == "gerber_job", "{records:?}");
    let described = std::fs::read_to_string(out.join(&records[0].path)).unwrap();
    assert!(described.contains(".gbr"), "{described}");

    for (step, why) in [("3", "disabled"), ("9", "no step 9")] {
        let reply = run(&reg, &mut e, &format!("job.run release step={step}"));
        assert!(reply.is_error && reply.text.contains(why), "step {step}: {}", reply.text);
    }
    assert_eq!(std::fs::read_to_string(Job::path(&dir.0, "release").unwrap()).unwrap(), job, "the job file is not written");

    // A step above that fails is left out, as in a run of the whole job: there is no panel data.
    let job = "version = 1\n\n[[step]]\ngenerator = \"gerber\"\n\n\
        [[step]]\ngenerator = \"excellon\"\nsource = \"panel\"\n\n[[step]]\ngenerator = \"gerber_job\"\n";
    std::fs::write(Job::path(&dir.0, "partial").unwrap(), job).unwrap();
    let out = dir.0.join("partial");
    let reply = run(&reg, &mut e, &format!("job.run partial dir=\"{}\" step=3", out.display()));
    assert!(!reply.is_error, "{}", reply.text);
    assert!(reply.text.contains("1 of 1 steps succeeded"), "{}", reply.text);
    let records = ticad_project::read_lock(&out).unwrap();
    assert!(records.len() == 1 && records[0].step == Some(3), "{records:?}");
    let described = std::fs::read_to_string(out.join(&records[0].path)).unwrap();
    assert!(described.contains(".gbr"), "{described}");
}
