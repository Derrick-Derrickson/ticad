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
