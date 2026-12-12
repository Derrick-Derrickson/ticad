//! A board imported from a foreign format keeps its rules and project settings through its
//! first save: nothing of it is in a project or rule file yet.

use std::path::PathBuf;
use ticad_engine::Engine;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_import_save_{}_{tag}", std::process::id()));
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

#[test]
fn imported_altium_board_keeps_rules_and_settings_after_save() {
    let dir = TempDir::new("issue13750");
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium/issue13750/issue13750.altium-ascii.PcbDoc");
    let src = dir.0.join("issue13750.PcbDoc");
    std::fs::copy(&corpus, &src).unwrap();
    let mut e = Engine::new();
    e.import_board(&src, None, None).unwrap();
    let before = e.board().unwrap().clone();
    assert!(!before.custom_rules.trim().is_empty(), "issue13750 imports custom rules");

    let path = dir.0.join("issue13750.kicad_pcb");
    e.save(Some(&path)).unwrap();
    let mut e2 = Engine::new();
    e2.open(&path).unwrap();
    let after = e2.board().unwrap();
    assert_eq!(after.custom_rules, before.custom_rules);
    let r = |b: &ticad_model::Board| {
        let r = &b.rules;
        (r.clearance, r.track_width, r.via_size, r.via_drill, r.min_mask_web, r.mask_to_copper_clearance)
    };
    assert_eq!(r(after), r(&before));
    assert_eq!(after.sizes, before.sizes);
    let mins = |b: &ticad_model::Board| {
        let r = &b.rules;
        (r.min_track_width, r.min_via_diameter, r.min_through_hole, r.min_copper_edge_clearance, r.min_hole_to_hole, r.min_silk_clearance, r.min_resolved_spokes)
    };
    assert_eq!(mins(after), mins(&before));
}

/// The top-level node heads of a saved board, and whether they are in KiCad's order: the header
/// sections first, in their order, then the items.
fn header_order_ok(text: &str) -> (bool, Vec<String>) {
    const HEADER: [&str; 10] = ["version", "generator", "generator_version", "general", "paper", "title_block", "layers", "setup", "property", "net"];
    let root = ticad_sexpr::parse(text).unwrap();
    let heads: Vec<String> = root.args().iter().filter_map(|n| n.head().map(str::to_owned)).collect();
    let ranks: Vec<usize> = heads.iter().map(|h| HEADER.iter().position(|x| x == h).unwrap_or(HEADER.len())).collect();
    let mut dedup = heads.clone();
    dedup.dedup();
    (ranks.windows(2).all(|w| w[0] <= w[1]), dedup)
}

/// Load `path` with kicad-cli, when it is installed.
fn kicad_cli_loads(dir: &TempDir, path: &std::path::Path) {
    let report = dir.0.join("report.json");
    match std::process::Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "--output"]).arg(&report).arg(path).output() {
        Ok(o) => assert!(o.status.success() && report.exists(), "kicad-cli could not load {}: {}{}", path.display(), String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(e) => eprintln!("kicad-cli not available, skipping: {e}"),
    }
}

/// Open a skeleton board, import `src` into the session and save it: the file has the header
/// sections KiCad needs in KiCad's order, before the items, and KiCad loads it.
fn import_into_skeleton(dir: &TempDir, src: &std::path::Path) {
    let skeleton = dir.0.join("empty.kicad_pcb");
    std::fs::write(&skeleton, "(kicad_pcb (version 20240108) (generator \"ticad\"))\n").unwrap();
    let mut e = Engine::new();
    e.open(&skeleton).unwrap();
    e.import_board(src, None, None).unwrap();
    let out = dir.0.join("out.kicad_pcb");
    e.save(Some(&out)).unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    let (ok, heads) = header_order_ok(&text);
    assert!(ok, "top-level nodes out of KiCad's order: {heads:?}");
    for h in ["general", "paper", "layers", "setup"] {
        assert!(heads.iter().any(|x| x == h), "no ({h}) section: {heads:?}");
    }
    let root = ticad_sexpr::parse(&text).unwrap();
    assert!(root.child("general").and_then(|g| g.child("thickness")).is_some(), "no board thickness in (general)");
    kicad_cli_loads(dir, &out);
}

#[test]
fn altium_import_into_skeleton_saves_kicad_header_order() {
    let dir = TempDir::new("hifive1_skeleton");
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium/hifive1/hifive1.PcbDoc");
    let src = dir.0.join("hifive1.PcbDoc");
    std::fs::copy(&corpus, &src).unwrap();
    import_into_skeleton(&dir, &src);
}

#[test]
fn tiny_import_into_skeleton_saves_kicad_header_order() {
    let dir = TempDir::new("tiny_skeleton");
    let src = dir.0.join("board.tiny");
    std::fs::write(&src, "#!ticad-test-board v1\nlayer TopLayer TopCopper\nlayer BottomLayer BottomCopper\nnet GND\ntrack TopLayer 0 0 10 0 0.25 GND\n").unwrap();
    import_into_skeleton(&dir, &src);
}
