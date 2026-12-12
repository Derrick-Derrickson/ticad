//! KiCad keeps a board's clearance, track width and via size in the Default net class. ticad
//! holds them in the board rules too: an edit of either keeps the other the same, so a save
//! writes the one value and a later save of something else does not undo it.

use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_engine::structure::NetclassSettings;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_board_default_class_{}_{tag}", std::process::id()));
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

/// A temp copy of the RoyalBlue54L board (which has a Default class) and its project.
fn board_copy(dir: &Path) -> PathBuf {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/RoyalBlue54L-NFC-Antenna");
    for ext in ["kicad_pcb", "kicad_pro"] {
        let f = format!("RoyalBlue54L-NFC-Antenna.{ext}");
        std::fs::copy(src.join(&f), dir.join(&f)).unwrap();
    }
    dir.join("RoyalBlue54L-NFC-Antenna.kicad_pcb")
}

fn reopen(path: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(path).unwrap();
    e
}

fn clearances(e: &Engine) -> (i64, Option<i64>) {
    let r = &e.board().unwrap().rules;
    let d = r.netclasses().iter().find(|c| c.name == "Default").expect("Default class");
    (r.clearance, d.clearance)
}

#[test]
fn board_clearance_survives_a_later_netclass_save() {
    let dir = TempDir::new("a");
    let path = board_copy(&dir.0);
    let mut e = reopen(&path);
    assert!(e.board().unwrap().rules.netclasses().iter().any(|c| c.name == "Default"));
    e.setup_set("rules.clearance", "0.311").unwrap();
    assert_eq!(clearances(&e), (311_000, Some(311_000)));
    e.save(None).unwrap();

    let mut e = reopen(&path);
    assert_eq!(clearances(&e), (311_000, Some(311_000)));
    e.set_netclass("Unrelated", &NetclassSettings::parse(&["clearance=0.4"]).unwrap()).unwrap();
    e.save(None).unwrap();
    assert_eq!(clearances(&reopen(&path)), (311_000, Some(311_000)));
}

#[test]
fn default_class_clearance_survives_a_later_rule_save() {
    let dir = TempDir::new("b");
    let path = board_copy(&dir.0);
    let mut e = reopen(&path);
    e.set_netclass("Default", &NetclassSettings::parse(&["clearance=0.277"]).unwrap()).unwrap();
    assert_eq!(clearances(&e), (277_000, Some(277_000)));
    e.save(None).unwrap();

    let mut e = reopen(&path);
    assert_eq!(clearances(&e), (277_000, Some(277_000)));
    e.setup_set("rules.track_width", "0.33").unwrap();
    e.save(None).unwrap();
    let e = reopen(&path);
    assert_eq!(clearances(&e), (277_000, Some(277_000)));
    assert_eq!(e.board().unwrap().rules.track_width, 330_000);
}

#[test]
fn undo_restores_both_the_rule_and_the_default_class() {
    let dir = TempDir::new("undo");
    let path = board_copy(&dir.0);
    let mut e = reopen(&path);
    let before = clearances(&e);
    e.setup_set("rules.clearance", "0.311").unwrap();
    e.undo().unwrap();
    assert_eq!(clearances(&e), before);
    e.set_netclass("Default", &NetclassSettings::parse(&["clearance=0.277"]).unwrap()).unwrap();
    e.undo().unwrap();
    assert_eq!(clearances(&e), before);
}
