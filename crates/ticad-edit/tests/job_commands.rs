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
