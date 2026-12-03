//! T2.422: predefined sizes and text, graphics and dimension defaults.
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use ticad_core::Op;
use ticad_engine::{Engine, ViaChoice, WidthChoice};
use ticad_model::annot::{ArrowKind, DimKind, Dimension, TextOrientation};
use ticad_model::defaults::{DiffPairSize, LayerClass, ViaSize};
use ticad_model::item::Item;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_model::LayerId;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (35 "F.Fab" user) (17 "Dwgs.User" user))
  (setup (pad_to_mask_clearance 0))
  (net 1 "VCC")
  (segment (start 1 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "11111111-1111-1111-1111-111111111111")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_defaults_{}_{tag}", std::process::id()));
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

// req: REQ_BRD_072
#[test]
fn req_brd_072_size_lists_stored_and_read_by_route_settings() {
    let (_dir, path, mut e) = open_board("072");

    // Add ordered track widths, via sizes, and differential-pair dimensions.
    e.setup_sizes("add", Some("track"), Some("0.25mm")).unwrap();
    e.setup_sizes("add", Some("track"), Some("0.5mm")).unwrap();
    e.setup_sizes("add", Some("via"), Some("0.6/0.3mm")).unwrap();
    e.setup_sizes("add", Some("via"), Some("0.8/0.4mm")).unwrap();
    e.setup_sizes("add", Some("diffpair"), Some("0.2/0.15/0.4mm")).unwrap();

    let sizes = &e.board().unwrap().sizes;
    assert_eq!(sizes.track_widths, vec![250_000, 500_000]);
    assert_eq!(
        sizes.via_sizes,
        vec![
            ViaSize { diameter: 600_000, drill: 300_000 },
            ViaSize { diameter: 800_000, drill: 400_000 },
        ]
    );
    assert_eq!(
        sizes.diff_pair_dimensions,
        vec![DiffPairSize { width: 200_000, gap: 150_000, via_gap: 400_000 }]
    );

    // RouteSettings reads and selects from the board's predefined lists.
    assert_eq!(e.route_settings.predefined_sizes, *sizes);
    let w = e.route_settings.select_predefined_width(1).unwrap();
    assert_eq!(w, 500_000);
    assert_eq!(e.route_settings.width_choice, WidthChoice::Fixed(500_000));
    let (vd, vr) = e.route_settings.select_predefined_via(0).unwrap();
    assert_eq!((vd, vr), (600_000, 300_000));
    assert_eq!(e.route_settings.via_choice, ViaChoice::Fixed { size: 600_000, drill: 300_000 });

    // Remove one entry and verify list output and undo.
    e.setup_sizes("remove", Some("track"), Some("0.25mm")).unwrap();
    assert_eq!(e.board().unwrap().sizes.track_widths, vec![500_000]);
    let listed = e.setup_sizes("list", None, None).unwrap();
    assert!(listed.contains("0.5"), "list should contain 0.5mm: {listed}");
    assert!(listed.contains("0.6/0.3"), "list should contain 0.6/0.3mm: {listed}");

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().sizes.track_widths, vec![250_000, 500_000]);
    assert_eq!(e.route_settings.predefined_sizes.track_widths, vec![250_000, 500_000]);

    // Save and reload (both .kicad_pcb and .kicad_pro round trip).
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().sizes, e.board().unwrap().sizes);
    assert_eq!(again.route_settings.predefined_sizes, e.board().unwrap().sizes);
    let pro_path = path.with_extension("kicad_pro");
    let pro_text = std::fs::read_to_string(&pro_path).unwrap();
    assert!(pro_text.contains("\"track_widths\""), ".kicad_pro missing track_widths");
    assert!(pro_text.contains("\"via_dimensions\""), ".kicad_pro missing via_dimensions");
    assert!(pro_text.contains("\"diff_pair_dimensions\""), ".kicad_pro missing diff_pair_dimensions");
}

#[test]
fn engine_new_text_and_graphics_take_defaults_of_their_layer_class() {
    let (_dir, path, mut e) = open_board("073");

    // Set distinct defaults for copper, silk, fab, and other layer classes.
    e.setup_set("defaults.copper.line_width", "0.35mm").unwrap();
    e.setup_set("defaults.copper.text_size", "1.8mm 2.2mm").unwrap();
    e.setup_set("defaults.copper.text_thickness", "0.32mm").unwrap();
    e.setup_set("defaults.copper.italic", "true").unwrap();
    e.setup_set("defaults.copper.keep_upright", "false").unwrap();

    e.setup_set("defaults.silk.line_width", "0.18mm").unwrap();
    e.setup_set("defaults.silk.text_size", "1.2mm 1.2mm").unwrap();
    e.setup_set("defaults.silk.text_thickness", "0.2mm").unwrap();
    e.setup_set("defaults.silk.italic", "false").unwrap();
    e.setup_set("defaults.silk.keep_upright", "true").unwrap();

    // Verify layer-class lookup and new text/graphics creation.
    assert_eq!(LayerClass::from_layer(LayerId::F_CU), LayerClass::Copper);
    assert_eq!(LayerClass::from_layer(LayerId::F_SILKS), LayerClass::Silk);
    assert_eq!(LayerClass::from_layer(LayerId::F_FAB), LayerClass::Fab);
    assert_eq!(LayerClass::from_layer(LayerId::DWGS_USER), LayerClass::Other);

    let cu_text = e.new_text_with_defaults("u-cu-t", "CU", Point::ZERO, LayerId::F_CU).unwrap();
    assert_eq!(cu_text.size, (1_800_000, 2_200_000));
    assert_eq!(cu_text.thickness, 320_000);
    assert!(cu_text.style.italic);
    assert!(!cu_text.style.keep_upright);

    let silk_text = e.new_text_with_defaults("u-silk-t", "SILK", Point::ZERO, LayerId::F_SILKS).unwrap();
    assert_eq!(silk_text.size, (1_200_000, 1_200_000));
    assert_eq!(silk_text.thickness, 200_000);
    assert!(!silk_text.style.italic);
    assert!(silk_text.style.keep_upright);

    let cu_gfx = e.new_graphic_with_defaults("u-cu-g", LayerId::B_CU).unwrap();
    assert_eq!(cu_gfx.width, 350_000);
    let silk_gfx = e.new_graphic_with_defaults("u-silk-g", LayerId::F_SILKS).unwrap();
    assert_eq!(silk_gfx.width, 180_000);

    // Save and reload: defaults survive round trip through .kicad_pro and .kicad_pcb.
    let expected = e.board().unwrap().text_graphic_defaults.clone();
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().text_graphic_defaults, expected);
    let pro_text = std::fs::read_to_string(path.with_extension("kicad_pro")).unwrap();
    assert!(pro_text.contains("\"copper_line_width\""), ".kicad_pro missing copper_line_width");
    assert!(pro_text.contains("\"silk_text_thickness\""), ".kicad_pro missing silk_text_thickness");
}

#[test]
fn engine_new_dimension_takes_default_style() {
    let (_dir, path, mut e) = open_board("074");

    e.setup_set("dimension.unit", "mil").unwrap();
    e.setup_set("dimension.precision", "2").unwrap();
    e.setup_set("dimension.prefix", "D=").unwrap();
    e.setup_set("dimension.suffix", " nom").unwrap();
    e.setup_set("dimension.arrow_size", "1.5mm").unwrap();
    e.setup_set("dimension.text_offset", "0.4mm").unwrap();
    e.setup_set("dimension.text_orientation", "horizontal").unwrap();
    e.setup_set("dimension.ext_offset", "0.6mm").unwrap();
    e.setup_set("dimension.arrow", "tick").unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.dim_defaults.unit, LengthUnit::Mil);
    assert_eq!(b.dim_defaults.precision, Some(2));
    assert_eq!(b.dim_defaults.prefix, "D=");
    assert_eq!(b.dim_defaults.suffix, " nom");
    assert_eq!(b.dim_defaults.arrow_size, 1_500_000);
    assert_eq!(b.dim_defaults.text_offset, 400_000);
    assert_eq!(b.dim_defaults.text_orientation, TextOrientation::Horizontal);
    assert_eq!(b.dim_defaults.ext_offset, 600_000);
    assert_eq!(b.dim_defaults.arrow, ArrowKind::Tick);

    let dim = Dimension::new_in(
        b,
        "dim-1",
        DimKind::Aligned,
        ticad_model::annot::Anchor::TrackEnd { uuid: "11111111-1111-1111-1111-111111111111".into(), end: 0 },
        ticad_model::annot::Anchor::TrackEnd { uuid: "11111111-1111-1111-1111-111111111111".into(), end: 1 },
        2_000_000,
    );
    assert_eq!(dim.style, b.dim_defaults);
    e.apply(vec![Op::Add(Item::Dimension(dim))]).unwrap();

    // Save and reload preserves dimension defaults.
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().dim_defaults, e.board().unwrap().dim_defaults);
}

#[test]
fn kicad_pro_edits_win_on_reopen_and_um_not_written_as_3() {
    let (_dir, path, mut e) = open_board("pro_wins");

    e.setup_sizes("add", Some("track"), Some("0.25mm")).unwrap();
    e.setup_set("defaults.copper.line_width", "0.35mm").unwrap();
    e.setup_set("defaults.silk.text_size", "1.2mm 1.4mm").unwrap();
    e.setup_set("dimension.unit", "um").unwrap();
    e.setup_set("dimension.prefix", "X=").unwrap();
    e.save(Some(&path)).unwrap();

    // .kicad_pcb must not duplicate sizes or layer-class defaults; .kicad_pro must not write 3 for Um.
    let pcb_text = std::fs::read_to_string(&path).unwrap();
    assert!(!pcb_text.contains("ticad:sizes"), "ticad:sizes should not be written to .kicad_pcb");
    assert!(!pcb_text.contains("ticad:text_graphic_defaults"), "ticad:text_graphic_defaults should not be written to .kicad_pcb");
    let pro_path = path.with_extension("kicad_pro");
    let mut pro: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    assert_ne!(
        pro.pointer("/board/design_settings/defaults/dimension_units").and_then(|v| v.as_i64()),
        Some(3),
        "Um must never be written as 3 (AUTOMATIC)"
    );

    // Edit ONLY .kicad_pro (simulating KiCad Board Setup edit) and reopen.
    let ds = pro.pointer_mut("/board/design_settings").unwrap().as_object_mut().unwrap();
    ds.insert("track_widths".into(), serde_json::json!([0.4, 0.8]));
    ds.insert("via_dimensions".into(), serde_json::json!([{ "diameter": 0.9, "drill": 0.45 }]));
    let def = ds.get_mut("defaults").unwrap().as_object_mut().unwrap();
    def.insert("copper_line_width".into(), serde_json::json!(0.55));
    def.insert("silk_text_size_h".into(), serde_json::json!(1.9));
    def.insert("dimension_units".into(), serde_json::json!(0)); // In
    std::fs::write(&pro_path, serde_json::to_string_pretty(&pro).unwrap()).unwrap();

    let mut again = Engine::new();
    again.open(&path).unwrap();
    let b = again.board().unwrap();
    assert_eq!(b.sizes.track_widths, vec![400_000, 800_000]);
    assert_eq!(b.sizes.via_sizes, vec![ViaSize { diameter: 900_000, drill: 450_000 }]);
    assert_eq!(b.text_graphic_defaults.copper.line_width, 550_000);
    assert_eq!(b.text_graphic_defaults.silk.text_size.1, 1_900_000);
    assert_eq!(b.dim_defaults.unit, LengthUnit::In);
    // Fields KiCad lacks are still preserved from ticad:dim_defaults in .kicad_pcb.
    assert_eq!(b.dim_defaults.prefix, "X=");
}

#[test]
fn dimension_precision_above_5_and_default_round_trip() {
    let (_dir, path, mut e) = open_board("dim_prec");

    // Seed .kicad_pro with KiCad's usual precision 4.
    e.setup_set("dimension.precision", "4").unwrap();
    e.save(Some(&path)).unwrap();
    let pro_path = path.with_extension("kicad_pro");
    let pro: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    assert_eq!(
        pro.pointer("/board/design_settings/defaults/dimension_precision").and_then(|v| v.as_i64()),
        Some(4)
    );

    // Precision 7 (> 5) removes dimension_precision from .kicad_pro so .kicad_pcb keeps Some(7).
    e.setup_set("dimension.precision", "7").unwrap();
    let again = reopen(&mut e, &path);
    assert_eq!(again.board().unwrap().dim_defaults.precision, Some(7));
    let pro: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    assert!(
        pro.pointer("/board/design_settings/defaults/dimension_precision").is_none(),
        "precision > 5 must be removed from .kicad_pro"
    );

    // Seed .kicad_pro with 4 again, then reset to default (-1 -> None).
    let mut e2 = again;
    e2.setup_set("dimension.precision", "4").unwrap();
    e2.save(Some(&path)).unwrap();
    e2.setup_set("dimension.precision", "-1").unwrap();
    let again2 = reopen(&mut e2, &path);
    assert_eq!(again2.board().unwrap().dim_defaults.precision, None);
    let pro: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    assert!(
        pro.pointer("/board/design_settings/defaults/dimension_precision").is_none(),
        "default precision (-1) must remove stale dimension_precision from .kicad_pro"
    );
}
