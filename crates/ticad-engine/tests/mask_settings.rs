//! T2.423: board-level solder mask, paste and via tenting settings (`setup.set` / `setup.get`,
//! `ticad-rules::openings`). Each test writes only into a fresh temp directory and removes it on drop.

use std::path::{Path, PathBuf};
use ticad_engine::Engine;
use ticad_geom::ItemRef;
use ticad_rules::openings::{mask_opening, mask_to_copper_clearance, min_mask_web, paste_opening};
use ticad_rules::{Resolver, Side};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (2 "B.Cu" signal)
    (1 "F.Mask" user)
    (3 "B.Mask" user)
    (13 "F.Paste" user)
    (15 "B.Paste" user)
    (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "VCC")
  (footprint "lib:R" (layer "F.Cu") (at 10 10) (uuid "fp-u1")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "VCC") (uuid "pad-1"))
    (pad "2" smd rect (at 3 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "VCC") (solder_mask_margin 0.2) (solder_paste_margin -0.05) (solder_paste_margin_ratio 0.0) (uuid "pad-2"))
  )
  (via (at 20 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
  (via (at 25 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-2"))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_mask_settings_{}_{tag}", std::process::id()));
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

fn poly_size(p: &ticad_geom::poly::Polys) -> (i64, i64) {
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for ring in p.rings() {
        for pt in ring {
            let x = pt.x.round() as i64;
            let y = pt.y.round() as i64;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    assert!(min_x <= max_x && min_y <= max_y, "non-empty polygon");
    (max_x - min_x, max_y - min_y)
}

// req: REQ_BRD_075
#[test]
fn req_brd_075_board_mask_expansion_web_and_clearance_set_and_used() {
    let (_dir, path, mut e) = open_board("075");

    e.setup_set("rules.pad_to_mask", "0.05mm").unwrap();
    e.setup_set("rules.min_mask_web", "0.1mm").unwrap();
    e.setup_set("rules.mask_to_copper_clearance", "0.08mm").unwrap();

    assert_eq!(e.setup_get("rules.pad_to_mask").unwrap(), "0.05");
    assert_eq!(e.setup_get("rules.min_mask_web").unwrap(), "0.1");
    assert_eq!(e.setup_get("rules.mask_to_copper_clearance").unwrap(), "0.08");

    let b = e.board().unwrap();
    assert_eq!(min_mask_web(b), 100_000);
    assert_eq!(mask_to_copper_clearance(b), 80_000);

    // Pad 0 has no override, so it uses the board's 0.05mm expansion: 1x2 -> 1.1x2.1mm.
    assert_eq!(poly_size(&mask_opening(b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top)), (1_100_000, 2_100_000));
    // Pad 1 has a per-pad 0.2mm override, which still wins: 1x2 -> 1.4x2.4mm.
    assert_eq!(poly_size(&mask_opening(b, ItemRef::Pad { fp: 0, pad: 1 }, Side::Top)), (1_400_000, 2_400_000));

    // Round-trip through save and reload.
    let again = reopen(&mut e, &path);
    let b2 = again.board().unwrap();
    assert_eq!(b2.rules.pad_to_mask, 50_000);
    assert_eq!(min_mask_web(b2), 100_000);
    assert_eq!(mask_to_copper_clearance(b2), 80_000);

    // Validation rejects negative min_mask_web and negative mask_to_copper_clearance.
    assert!(e.setup_set("rules.min_mask_web", "-0.01mm").is_err());
    assert!(e.setup_set("rules.mask_to_copper_clearance", "-0.01mm").is_err());
}

// req: REQ_BRD_076
#[test]
fn req_brd_076_paste_absolute_and_relative_both_applied() {
    let (_dir, path, mut e) = open_board("076");

    e.setup_set("rules.pad_to_paste", "-0.02mm").unwrap();
    e.setup_set("rules.pad_to_paste_ratio", "-0.05").unwrap();

    assert_eq!(e.setup_get("rules.pad_to_paste").unwrap(), "-0.02");
    assert_eq!(e.setup_get("rules.pad_to_paste_ratio").unwrap(), "-0.05");

    let b = e.board().unwrap();
    // Pad 0 (1x2mm): abs -0.02mm + rel (-0.05 * 1mm = -0.05mm) = -0.07mm -> 0.86x1.86mm.
    assert_eq!(poly_size(&paste_opening(b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top)), (860_000, 1_860_000));
    // Pad 1 has per-pad overrides (-0.05mm, 0.0): 1x2 -> 0.90x1.90mm.
    assert_eq!(poly_size(&paste_opening(b, ItemRef::Pad { fp: 0, pad: 1 }, Side::Top)), (900_000, 1_900_000));

    // Round-trip through save and reload.
    let again = reopen(&mut e, &path);
    let b2 = again.board().unwrap();
    assert_eq!(b2.rules.pad_to_paste, -20_000);
    assert_eq!(b2.rules.pad_to_paste_ratio, -0.05);

    // Validation rejects out-of-range ratio.
    assert!(e.setup_set("rules.pad_to_paste_ratio", "1.5").is_err());
    assert!(e.setup_set("rules.pad_to_paste_ratio", "-1.5").is_err());
}

// req: REQ_BRD_077
#[test]
fn req_brd_077_tenting_front_only_leaves_back_of_vias_open() {
    let (_dir, path, mut e) = open_board("077");

    // Tent front, leave back open.
    e.setup_set("rules.tent_vias_front", "true").unwrap();
    e.setup_set("rules.tent_vias_back", "false").unwrap();

    assert_eq!(e.setup_get("rules.tent_vias_front").unwrap(), "true");
    assert_eq!(e.setup_get("rules.tent_vias_back").unwrap(), "false");

    let b = e.board().unwrap();
    let via0 = ItemRef::Via(0);
    assert!(mask_opening(b, via0, Side::Top).is_empty(), "front of via should be tented");
    assert!(!mask_opening(b, via0, Side::Bottom).is_empty(), "back of via should be open");
    let (bw, bh) = poly_size(&mask_opening(b, via0, Side::Bottom));
    assert!((bw - 800_000).abs() <= 2_000 && (bh - 800_000).abs() <= 2_000, "unexpected via mask size: ({bw}, {bh})");

    // Round-trip through save and reload.
    let again = reopen(&mut e, &path);
    let b2 = again.board().unwrap();
    assert!(mask_opening(b2, via0, Side::Top).is_empty());
    assert!(!mask_opening(b2, via0, Side::Bottom).is_empty());

    // A custom rule still overrides the board-level tenting setting.
    e.apply(vec![ticad_core::Op::SetSetting {
        path: "rules.custom_text".into(),
        value: ticad_model::Value::Str(
            r#"(rule "open_via0" (condition "A.NetName == 'VCC'") (constraint via_tenting (value open)))"#.into(),
        ),
    }])
    .unwrap();
    let b3 = e.board().unwrap();
    assert!(!Resolver::new(b3).mask_opening(b3, via0, Side::Top).is_empty(), "custom rule overrides board tenting");
}

#[test]
fn mask_paste_tenting_settings_dirty_no_copper_derived_data_and_undo_cleanly() {
    let (_dir, _path, mut e) = open_board("dirty");
    let rx = e.session.as_mut().unwrap().subscribe();

    for (k, v) in [
        ("rules.pad_to_mask", "0.05mm"),
        ("rules.min_mask_web", "0.1mm"),
        ("rules.mask_to_copper_clearance", "0.08mm"),
        ("rules.pad_to_paste", "-0.02mm"),
        ("rules.pad_to_paste_ratio", "-0.05"),
        ("rules.tent_vias_front", "false"),
        ("rules.tent_vias_back", "false"),
    ] {
        e.setup_set(k, v).unwrap();
        let cs = rx.try_recv().expect("commit emits ChangeSet");
        assert!(cs.settings.contains(k), "settings: {:?}", cs.settings);
        assert!(!cs.is_whole_board(), "{k} must not invalidate whole-board copper/connectivity");
        assert!(cs.layer_areas.as_ref().is_some_and(|m| m.is_empty()), "{k} must touch no copper layers: {:?}", cs.layer_areas);
    }

    // Undo restores all 7 settings.
    for _ in 0..7 {
        e.undo().unwrap();
    }
    assert_eq!(e.setup_get("rules.pad_to_mask").unwrap(), "0");
    assert_eq!(e.setup_get("rules.min_mask_web").unwrap(), "0");
    assert_eq!(e.setup_get("rules.mask_to_copper_clearance").unwrap(), "0");
    assert_eq!(e.setup_get("rules.pad_to_paste").unwrap(), "0");
    assert_eq!(e.setup_get("rules.pad_to_paste_ratio").unwrap(), "0");
    assert_eq!(e.setup_get("rules.tent_vias_front").unwrap(), "true");
    assert_eq!(e.setup_get("rules.tent_vias_back").unwrap(), "true");
}
