//! T2.403: board set-up commands, drawing sheet size, board extents and drill/placement origins.
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_model::layerdefs::Origins;
use ticad_model::units::{Point, Rect};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_setup_{}_{tag}", std::process::id()));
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

fn open_board(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    (dir, path, e)
}

fn reopen(e: &mut Engine, path: &Path) -> Engine {
    e.save(Some(path)).unwrap();
    let mut again = Engine::new();
    again.open(path).unwrap();
    again
}

// req: REQ_BRD_061
#[test]
fn req_brd_061_sheet_size_set_saved_and_reloaded() {
    let (_dir, path, mut e) = open_board("061");
    assert_eq!(e.setup_get("sheet.size").unwrap(), "A4");

    // Standard size with portrait orientation.
    e.setup_set("sheet.size", "A3 portrait").unwrap();
    assert_eq!(e.setup_get("sheet.size").unwrap(), "A3 portrait");
    let b = e.board().unwrap();
    assert_eq!(b.sheet.kind, "A3");
    assert!(b.sheet.portrait);
    assert_eq!(b.sheet.effective_size(), (297_000_000, 420_000_000));

    // Board extents.
    e.setup_set("board.extents", "-10 -5 120 85").unwrap();
    assert_eq!(e.setup_get("board.extents").unwrap(), "-10 -5 120 85");
    assert_eq!(
        e.board().unwrap().extents,
        Some(Rect::from_points(Point::mm(-10.0, -5.0), Point::mm(120.0, 85.0)))
    );

    // Save and reload: both KiCad's (paper ...) and board extents survive round trip.
    let again = reopen(&mut e, &path);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("(paper \"A3\" portrait)"), "saved file missing paper node: {text}");
    assert_eq!(again.setup_get("sheet.size").unwrap(), "A3 portrait");
    assert_eq!(again.setup_get("board.extents").unwrap(), "-10 -5 120 85");

    // Custom User sheet size also round-trips through KiCad's (paper "User" W H).
    e.setup_set("sheet.size", "User 300 200").unwrap();
    let again2 = reopen(&mut e, &path);
    let text2 = std::fs::read_to_string(&path).unwrap();
    assert!(text2.contains("(paper \"User\" 300 200)"), "saved file missing custom paper node: {text2}");
    assert_eq!(again2.setup_get("sheet.size").unwrap(), "User 300 200");
    assert_eq!(again2.board().unwrap().sheet.effective_size(), (300_000_000, 200_000_000));
}

// req: REQ_BRD_066
#[test]
fn req_brd_066_origin_set_and_undone() {
    let (_dir, path, mut e) = open_board("066");
    assert_eq!(e.board().unwrap().origins, Origins::default());

    e.setup_origin("drill", "12.5,25").unwrap();
    assert_eq!(e.board().unwrap().origins.drill, Point::mm(12.5, 25.0));

    e.setup_origin("placement", "-5,7.5").unwrap();
    assert_eq!(e.board().unwrap().origins.aux, Point::mm(-5.0, 7.5));

    // Survives save and reload (placement -> KiCad aux_axis_origin, drill -> ticad:origins).
    let again = reopen(&mut e, &path);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("(aux_axis_origin -5 7.5)"), "{text}");
    assert_eq!(again.board().unwrap().origins.drill, Point::mm(12.5, 25.0));
    assert_eq!(again.board().unwrap().origins.aux, Point::mm(-5.0, 7.5));

    // One undo step per origin change restores the previous state.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().origins.aux, Point::ZERO);
    assert_eq!(e.board().unwrap().origins.drill, Point::mm(12.5, 25.0));

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().origins, Origins::default());

    // Absolute origin cannot be moved.
    assert!(e.setup_origin("absolute", "1,2").is_err());
}

#[test]
fn setup_change_names_setting_in_change_set() {
    let (_dir, _path, mut e) = open_board("cs");
    let rx = e.session.as_mut().unwrap().subscribe();

    e.setup_set("sheet.size", "A2").unwrap();
    let cs_sheet = rx.try_recv().expect("sheet.size commit emits ChangeSet");
    assert!(cs_sheet.settings.contains("sheet.size"), "settings: {:?}", cs_sheet.settings);
    assert!(!cs_sheet.is_whole_board(), "sheet.size must not invalidate whole-board copper/connectivity");

    e.setup_set("board.extents", "0 0 100 80").unwrap();
    let cs_ext = rx.try_recv().expect("board.extents commit emits ChangeSet");
    assert!(cs_ext.settings.contains("board.extents"), "settings: {:?}", cs_ext.settings);
    assert!(!cs_ext.is_whole_board(), "board.extents must not invalidate whole-board copper/connectivity");

    e.setup_origin("drill", "5,10").unwrap();
    let cs_orig = rx.try_recv().expect("setup.origin commit emits ChangeSet");
    assert!(cs_orig.settings.contains("origins"), "settings: {:?}", cs_orig.settings);
    assert!(!cs_orig.is_whole_board(), "origin change must not invalidate whole-board copper/connectivity");

    // Undo also emits a ChangeSet naming the setting.
    e.undo().unwrap();
    let cs_undo = rx.try_recv().expect("undo emits ChangeSet");
    assert!(cs_undo.settings.contains("origins"));
}
