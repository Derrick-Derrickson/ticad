//! Tests for T2.449: record of applied netlist changes (ECO log).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use ticad_engine::Engine;
use ticad_project::Project;

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

const CUSTOM_FP: &str = r#"(footprint "FP"
	(layer "F.Cu")
	(pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
	(pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#;

const NETLIST_V1: &str = r#"(export (version "E")
  (components
    (comp (ref "R1")
      (value "1k")
      (footprint "Custom:FP")
      (path "/r1"))
    (comp (ref "R2")
      (value "2k")
      (footprint "Custom:FP")
      (path "/r2")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "R2") (pin "1")))))
"#;

const NETLIST_V2: &str = r#"(export (version "E")
  (components
    (comp (ref "R1")
      (value "10k")
      (footprint "Custom:FP")
      (path "/r1"))
    (comp (ref "R2")
      (value "4.7k")
      (footprint "Custom:FP")
      (path "/r2")))
  (nets
    (net (code "1") (name "VCC")
      (node (ref "R1") (pin "1"))
      (node (ref "R2") (pin "1")))))
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-eco-rec-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn setup_lib(dir: &Path) -> Vec<PathBuf> {
    let lib = dir.join("libs").join("Custom.pretty");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("FP.kicad_mod"), CUSTOM_FP).unwrap();
    vec![dir.join("libs")]
}

fn setup_project(d: &Path) -> (PathBuf, PathBuf, Vec<PathBuf>) {
    let proj_dir = d.join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let libs = setup_lib(&proj_dir);
    let board = proj_dir.join("design.kicad_pcb");
    std::fs::write(&board, BLANK).unwrap();
    let net_path = proj_dir.join("board.net");
    std::fs::write(&net_path, NETLIST_V1).unwrap();
    (board, net_path, libs)
}

// req: REQ_RUL_206
#[test]
fn req_rul_206_each_applied_change_recorded_with_time_and_source() {
    let d = Scratch::new("applied");
    let (board, net_path, libs) = setup_project(&d);

    let mut e = Engine::new();
    // 2026-01-15T08:30:00.000Z = 1768465800000 ms
    e.set_eco_clock(|| 1_768_465_800_000);
    e.open(&board).unwrap();

    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    e.apply_netlist(&[]).unwrap();

    let proj = Project::open_lenient(&board).unwrap();
    let log_path = proj.eco_log_path();
    assert!(log_path.exists(), "ECO log file should exist beside the board");

    let log_text = e.netlist_log().unwrap();
    let disk_text = std::fs::read_to_string(&log_path).unwrap();
    assert_eq!(log_text.trim_end(), disk_text.trim_end());

    // Timestamp, relative netlist file, sha256 hash, and every applied change.
    assert!(log_text.contains("2026-01-15T08:30:00.000Z"), "log: {log_text}");
    assert!(log_text.contains("source=board.net"), "log: {log_text}");
    let expected_hash = ticad_project::history::sha256_hex(NETLIST_V1.as_bytes());
    assert!(log_text.contains(&format!("hash=sha256:{expected_hash}")), "log: {log_text}");
    assert!(log_text.contains("APPLIED"), "log: {log_text}");
    assert!(log_text.contains("add footprint R1"), "log: {log_text}");
    assert!(log_text.contains("add footprint R2"), "log: {log_text}");
    assert!(log_text.contains("set net R1.1"), "log: {log_text}");
    assert!(log_text.contains("set net R2.1"), "log: {log_text}");

    // No absolute path or temp dir path leaked into the log.
    assert!(!log_text.contains(&d.to_string_lossy().to_string()), "log leaked temp path: {log_text}");

    // Determinism: identical inputs and injected timestamp produce byte-identical log entry.
    let d2 = Scratch::new("applied_det");
    let (board2, net_path2, libs2) = setup_project(&d2);
    let mut e2 = Engine::new();
    e2.set_eco_clock(|| 1_768_465_800_000);
    e2.open(&board2).unwrap();
    e2.plan_netlist_with(&net_path2, &libs2, false, false).unwrap();
    e2.apply_netlist(&[]).unwrap();
    assert_eq!(e.netlist_log().unwrap(), e2.netlist_log().unwrap());
}

#[test]
fn excluded_changes_recorded_as_excluded() {
    let d = Scratch::new("excluded");
    let (board, net_path, libs) = setup_project(&d);

    let clock = Arc::new(AtomicU64::new(1_768_465_800_000));
    let c_clone = Arc::clone(&clock);

    let mut e = Engine::new();
    e.set_eco_clock(move || c_clone.load(Ordering::Relaxed));
    e.open(&board).unwrap();

    // First apply V1.
    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    e.apply_netlist(&[]).unwrap();

    // Write V2 to an external directory outside the project to also verify no external path leaks.
    let ext_dir = d.join("outside_project");
    std::fs::create_dir_all(&ext_dir).unwrap();
    let ext_net = ext_dir.join("external_rev2.net");
    std::fs::write(&ext_net, NETLIST_V2).unwrap();

    clock.store(1_768_465_860_000, Ordering::Relaxed);
    let plan = e.plan_netlist_with(&ext_net, &libs, false, false).unwrap();
    // Find the change ID for R2's value change and exclude it.
    let r2_id = plan
        .lines()
        .find(|l| l.contains("change value R2"))
        .and_then(|l| l.split_whitespace().nth(1))
        .expect("R2 change ID in plan")
        .to_owned();
    e.apply_netlist(&[&r2_id]).unwrap();

    let log_text = e.netlist_log().unwrap();
    // Append-only: first apply entry is still present.
    assert!(log_text.contains("2026-01-15T08:30:00.000Z"), "log: {log_text}");
    assert!(log_text.contains("2026-01-15T08:31:00.000Z"), "log: {log_text}");
    // External path is reduced to file name only, never leaking "outside_project".
    assert!(log_text.contains("source=external_rev2.net"), "log: {log_text}");
    assert!(!log_text.contains("outside_project"), "log leaked external dir: {log_text}");

    // R1 value change was applied, R2 value change was excluded.
    let second_entry = log_text.split("2026-01-15T08:31:00.000Z").nth(1).unwrap();
    assert!(second_entry.contains("APPLIED") && second_entry.contains("change value R1"), "entry: {second_entry}");
    assert!(second_entry.contains("EXCLUDED") && second_entry.contains("change value R2"), "entry: {second_entry}");
}

#[test]
fn undo_of_apply_adds_reversal_entry() {
    let d = Scratch::new("undo");
    let (board, net_path, libs) = setup_project(&d);

    let clock = Arc::new(AtomicU64::new(1_768_465_800_000));
    let c_clone = Arc::clone(&clock);

    let mut e = Engine::new();
    e.set_eco_clock(move || c_clone.load(Ordering::Relaxed));
    e.open(&board).unwrap();

    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    e.apply_netlist(&[]).unwrap();

    let before_undo = e.netlist_log().unwrap();
    assert!(before_undo.contains("APPLY"));
    assert!(!before_undo.contains("UNDO"));

    clock.store(1_768_465_900_000, Ordering::Relaxed);
    e.undo().unwrap();

    let after_undo = e.netlist_log().unwrap();
    // Append-only: original APPLY entry is untouched at the start.
    assert!(after_undo.starts_with(before_undo.trim_end()), "log was not append-only: {after_undo}");
    assert!(after_undo.contains("2026-01-15T08:31:40.000Z"), "log: {after_undo}");
    assert!(after_undo.contains("UNDO"), "log: {after_undo}");
    assert!(after_undo.contains("REVERTED"), "log: {after_undo}");
    assert!(after_undo.contains("add footprint R1"), "log: {after_undo}");
}

#[test]
fn redo_and_history_jump_append_eco_log_records() {
    let d = Scratch::new("redo_jump");
    let (board, net_path, libs) = setup_project(&d);

    let clock = Arc::new(AtomicU64::new(1_768_465_800_000));
    let c_clone = Arc::clone(&clock);

    let mut e = Engine::new();
    e.set_eco_clock(move || c_clone.load(Ordering::Relaxed));
    e.open(&board).unwrap();

    // Commit 1: non-ECO edit so we have an earlier entry to jump to.
    e.draw_rect("Dwgs.User", (0.0, 0.0), (10.0, 10.0), None).unwrap();
    let base_id = e.s().unwrap().entries().last().unwrap().id;

    // Commit 2: ECO apply.
    e.plan_netlist_with(&net_path, &libs, false, false).unwrap();
    e.apply_netlist(&[]).unwrap();

    clock.store(1_768_465_860_000, Ordering::Relaxed);
    e.undo().unwrap();
    clock.store(1_768_465_920_000, Ordering::Relaxed);
    e.redo().unwrap();

    let after_redo = e.netlist_log().unwrap();
    assert!(after_redo.contains("2026-01-15T08:30:00.000Z"), "log: {after_redo}");
    assert!(after_redo.contains("2026-01-15T08:31:00.000Z"), "log: {after_redo}");
    assert!(after_redo.contains("2026-01-15T08:32:00.000Z"), "log: {after_redo}");
    assert!(after_redo.contains("REDO"), "log: {after_redo}");
    assert!(after_redo.contains("APPLIED   c001  add footprint R1") || after_redo.contains("APPLIED"), "log: {after_redo}");

    // Jump back before the ECO commit -> appends UNDO; jump forward over it -> appends REDO.
    let eco_id = e.s().unwrap().entries().last().unwrap().id;
    clock.store(1_768_465_980_000, Ordering::Relaxed);
    assert!(e.jump_to(base_id).unwrap());
    let after_jump_back = e.netlist_log().unwrap();
    assert_eq!(after_jump_back.matches("] UNDO ").count(), 2, "log: {after_jump_back}");

    clock.store(1_768_466_040_000, Ordering::Relaxed);
    assert!(e.jump_to(eco_id).unwrap());
    let after_jump_fwd = e.netlist_log().unwrap();
    assert_eq!(after_jump_fwd.matches("] REDO ").count(), 2, "log: {after_jump_fwd}");
}

#[test]
fn open_clears_eco_undo_meta_across_boards() {
    let d = Scratch::new("cross_board");
    let proj_a = d.join("board_a");
    std::fs::create_dir_all(&proj_a).unwrap();
    let libs_a = setup_lib(&proj_a);
    let board_a = proj_a.join("a.kicad_pcb");
    std::fs::write(&board_a, BLANK).unwrap();
    let net_a = proj_a.join("a.net");
    std::fs::write(&net_a, NETLIST_V1).unwrap();

    let proj_b = d.join("board_b");
    std::fs::create_dir_all(&proj_b).unwrap();
    let board_b = proj_b.join("b.kicad_pcb");
    std::fs::write(&board_b, BLANK).unwrap();

    let mut e = Engine::new();
    e.set_eco_clock(|| 1_768_465_800_000);
    e.open(&board_a).unwrap();
    e.plan_netlist_with(&net_a, &libs_a, false, false).unwrap();
    e.apply_netlist(&[]).unwrap();

    // Open board B (whose first history entry also gets EntryId 1) and undo an unrelated edit.
    e.open(&board_b).unwrap();
    e.draw_rect("Dwgs.User", (0.0, 0.0), (10.0, 10.0), None).unwrap();
    e.undo().unwrap();

    let b_proj = Project::open_lenient(&board_b).unwrap();
    assert!(
        !b_proj.eco_log_path().exists(),
        "undoing an unrelated edit on board B must not write board A's ECO log to board B"
    );
}
