//! A session on an in-memory board (a foreign import) has nothing in a project or rule file
//! yet: its first save writes the rules and project settings, so they survive a reopen. A
//! board opened from its files and saved unchanged leaves the project files alone.
use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::*;
use ticad_model::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_from_board_save_{}_{tag}", std::process::id()));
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

fn imported_board() -> Board {
    let mut b = Board::new();
    Arc::make_mut(&mut b.nets).push("CLK".into());
    b.custom_rules = "(version 1)\n(rule \"wide\" (condition \"A.NetName == 'CLK'\") (constraint track_width (min 0.4mm)))\n".into();
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 127_000;
    r.track_width = 254_000;
    r.min_hole_to_hole = 300_000;
    r.min_copper_edge_clearance = 400_000;
    r.min_mask_web = 92_075;
    r.netclasses_mut().push(NetClass {
        name: "FAST".into(),
        clearance: Some(150_000),
        track_width: Some(300_000),
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: Some(0),
        patterns: Vec::new(),
    });
    r.net_to_class_mut().insert("CLK".into(), vec![0]);
    b.sizes.track_widths = vec![200_000, 400_000];
    b
}

#[test]
fn first_save_of_an_imported_board_writes_its_rules_and_project() {
    let dir = TempDir::new("import");
    let path = dir.0.join("imported.kicad_pcb");
    let before = imported_board();
    let mut s = Session::from_board(before.clone());
    s.save(Some(&path)).unwrap();
    assert!(path.with_extension("kicad_pro").exists() && path.with_extension("kicad_dru").exists());

    let after = Session::open(&path).unwrap();
    let after = &after.board;
    assert_eq!(after.custom_rules, before.custom_rules);
    let class = after.rules.netclasses().iter().find(|c| c.name == "FAST").expect("FAST class");
    assert_eq!((class.clearance, class.track_width), (Some(150_000), Some(300_000)));
    let fast = after.rules.netclasses().iter().position(|c| c.name == "FAST");
    assert_eq!(after.rules.net_to_class().get("CLK").map(|v| v[0]), fast);
    let r = &after.rules;
    assert_eq!((r.clearance, r.track_width), (127_000, 254_000));
    assert_eq!((r.min_hole_to_hole, r.min_copper_edge_clearance, r.min_mask_web), (300_000, 400_000, 92_075));
    assert_eq!(after.sizes.track_widths, before.sizes.track_widths);
}

#[test]
fn unchanged_save_of_an_opened_board_leaves_project_files() {
    let dir = TempDir::new("native");
    let path = dir.0.join("imported.kicad_pcb");
    Session::from_board(imported_board()).save(Some(&path)).unwrap();
    let pro = path.with_extension("kicad_pro");
    let dru = path.with_extension("kicad_dru");
    std::fs::write(&pro, std::fs::read_to_string(&pro).unwrap() + " ").unwrap();
    std::fs::write(&dru, std::fs::read_to_string(&dru).unwrap() + " ").unwrap();
    let (pro_text, dru_text) = (std::fs::read_to_string(&pro).unwrap(), std::fs::read_to_string(&dru).unwrap());

    let mut s = Session::open(&path).unwrap();
    s.save(None).unwrap();
    assert_eq!(std::fs::read_to_string(&pro).unwrap(), pro_text);
    assert_eq!(std::fs::read_to_string(&dru).unwrap(), dru_text);
}
