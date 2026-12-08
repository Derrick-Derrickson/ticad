//! T2.517: Text height, stroke thickness (REQ_RUL_088), and text mirroring per side (REQ_RUL_089).

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::Registry;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId};
use ticad_sexpr::parse;

fn board_from_sexpr(src: &str) -> Board {
    board_from_tree(&parse(src).unwrap(), None).unwrap()
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_t2_517_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn height_and_thickness_fixture() -> (String, String, Board) {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user)
    (48 "F.Fab" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (gr_text "LEGAL_SILK" (at -20 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000100")
    (effects (font (size 1.2 1.2) (thickness 0.2))))
  (gr_text "SHORT_SILK" (at -20 5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101")
    (effects (font (size 0.5 0.5) (thickness 0.12))))
  (gr_text "TALL_CU" (at -20 12 0) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000102")
    (effects (font (size 6.0 6.0) (thickness 0.3))))
  (gr_text "THIN_SILK" (at -20 20 0) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000103")
    (effects (font (size 1.0 1.0) (thickness 0.05)) (justify mirror)))
  (gr_text "THICK_CU" (at 10 0 0) (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000104")
    (effects (font (size 4.5 4.5) (thickness 1.1)) (justify mirror)))

  (footprint "FP" (layer "F.Cu") (at 15 15) (uuid "00000000-0000-0000-0000-000000000200")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000201")
      (effects (font (size 0.6 0.6) (thickness 0.08))))
    (property "Value" "HIDDEN_BAD" (at 0 2 0) (layer "F.SilkS") (hide yes) (uuid "00000000-0000-0000-0000-000000000202")
      (effects (font (size 0.2 0.2) (thickness 0.02))))
  )
)
"#;
    let dru = r#"(version 1)
(rule "text_h" (constraint text_height (min 0.8mm) (max 5.0mm)))
(rule "text_t" (constraint text_thickness (min 0.12mm) (max 1.0mm)))
"#;
    let mut b = board_from_sexpr(pcb);
    b.custom_rules = dru.to_owned();
    (pcb.to_owned(), dru.to_owned(), b)
}

fn mirroring_fixture() -> (String, Board) {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (40 "Dwgs.User" user)
    (44 "Edge.Cuts" user)
    (48 "F.Fab" user)
    (49 "B.Fab" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (gr_text "OK_FRONT" (at -20 -10 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000300")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
  (gr_text "OK_BACK" (at -20 -5 0) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000301")
    (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
  (gr_text "MIR_FRONT_SILK" (at -20 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302")
    (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
  (gr_text "MIR_FRONT_CU" (at -20 5 0) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000303")
    (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
  (gr_text "UNMIR_BACK_SILK" (at -20 10 0) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000304")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
  (gr_text "UNMIR_BACK_FAB" (at -20 15 0) (layer "B.Fab") (uuid "00000000-0000-0000-0000-000000000305")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
  (gr_text "INNER_MIR" (at 0 0 0) (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000306")
    (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
  (gr_text "DWGS_MIR" (at 0 5 0) (layer "Dwgs.User") (uuid "00000000-0000-0000-0000-000000000307")
    (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))

  (footprint "FP" (layer "F.Cu") (at 15 15) (uuid "00000000-0000-0000-0000-000000000400")
    (property "Reference" "U1" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000401")
      (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
    (property "Value" "HID_MIR" (at 0 2 0) (layer "F.Fab") (hide yes) (uuid "00000000-0000-0000-0000-000000000402")
      (effects (font (size 1.0 1.0) (thickness 0.15)) (justify mirror)))
    (fp_text user "BK" (at 0 -2 0) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000403")
      (effects (font (size 1.0 1.0) (thickness 0.15))))
  )
)
"#;
    (pcb.to_owned(), board_from_sexpr(pcb))
}

#[test]
fn text_checks_are_registered_in_default_registry() {
    let reg = Registry::default_checks();
    let ids = reg.ids();
    assert!(ids.contains(&"text_height"), "missing text_height in {ids:?}");
    assert!(ids.contains(&"text_thickness"), "missing text_thickness in {ids:?}");
    assert!(
        ids.contains(&"mirrored_text_on_front_layer"),
        "missing mirrored_text_on_front_layer in {ids:?}"
    );
    assert!(
        ids.contains(&"nonmirrored_text_on_back_layer"),
        "missing nonmirrored_text_on_back_layer in {ids:?}"
    );
}

// req: REQ_RUL_088
#[test]
fn req_rul_088_text_height_and_stroke_thickness_outside_limits_flagged() {
    let (_, _, mut b) = height_and_thickness_fixture();
    // Also add a non-silk/non-copper text (F.Fab) with tiny size/thickness: must not be flagged
    // by REQ_RUL_088 (which applies to silkscreen or copper text).
    // Also add an outline-font text on F.SilkS with tiny stored thickness: pen-width thickness
    // does not apply to outline fonts.
    let extra = board_from_sexpr(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user "F.Silkscreen") (48 "F.Fab" user))
  (gr_text "FAB_TINY" (at 0 0 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000999")
    (effects (font (size 0.3 0.3) (thickness 0.05))))
  (gr_text "OUTLINE_FONT" (at 5 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000998")
    (effects (font (face "DejaVu Sans") (size 1.2 1.2) (thickness 0.01))))
)"#,
    );
    for t in extra.texts.iter().cloned() {
        b.texts.push(t);
    }

    let viols = run_drc(&b);
    let mut heights: Vec<(Option<LayerId>, String)> = viols
        .iter()
        .filter(|v| v.kind == "text_height")
        .map(|v| (v.layer, v.item_uuids[0].clone()))
        .collect();
    heights.sort();
    assert_eq!(
        heights,
        vec![
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000102".to_owned()),
            (Some(LayerId::F_SILKS), "00000000-0000-0000-0000-000000000101".to_owned()),
            (Some(LayerId::F_SILKS), "00000000-0000-0000-0000-000000000201".to_owned()),
        ]
    );

    let mut thicknesses: Vec<(Option<LayerId>, String)> = viols
        .iter()
        .filter(|v| v.kind == "text_thickness")
        .map(|v| (v.layer, v.item_uuids[0].clone()))
        .collect();
    thicknesses.sort();
    assert_eq!(
        thicknesses,
        vec![
            (Some(LayerId::B_CU), "00000000-0000-0000-0000-000000000104".to_owned()),
            (Some(LayerId::F_SILKS), "00000000-0000-0000-0000-000000000201".to_owned()),
            (Some(LayerId::B_SILKS), "00000000-0000-0000-0000-000000000103".to_owned()),
        ]
    );
}

// req: REQ_RUL_089
#[test]
fn req_rul_089_mirrored_front_text_and_unmirrored_back_text_flagged() {
    let (_, b) = mirroring_fixture();
    let viols = run_drc(&b);

    let mut mirrored_front: Vec<(Option<LayerId>, String)> = viols
        .iter()
        .filter(|v| v.kind == "mirrored_text_on_front_layer")
        .map(|v| (v.layer, v.item_uuids[0].clone()))
        .collect();
    mirrored_front.sort();
    assert_eq!(
        mirrored_front,
        vec![
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000303".to_owned()),
            (Some(LayerId::F_SILKS), "00000000-0000-0000-0000-000000000302".to_owned()),
            (Some(LayerId::F_SILKS), "00000000-0000-0000-0000-000000000401".to_owned()),
        ]
    );

    let mut unmirrored_back: Vec<(Option<LayerId>, String)> = viols
        .iter()
        .filter(|v| v.kind == "nonmirrored_text_on_back_layer")
        .map(|v| (v.layer, v.item_uuids[0].clone()))
        .collect();
    unmirrored_back.sort();
    assert_eq!(
        unmirrored_back,
        vec![
            (Some(LayerId::B_SILKS), "00000000-0000-0000-0000-000000000304".to_owned()),
            (Some(LayerId::B_SILKS), "00000000-0000-0000-0000-000000000403".to_owned()),
            (Some(LayerId::B_FAB), "00000000-0000-0000-0000-000000000305".to_owned()),
        ]
    );
}

#[test]
fn kicad_agrees_on_the_fixtures() {
    let Ok(out) = Command::new("kicad-cli").arg("--version").output() else {
        eprintln!("kicad-cli not installed; skipping kicad_agrees_on_the_fixtures");
        return;
    };
    if !out.status.success() {
        eprintln!("kicad-cli unavailable; skipping kicad_agrees_on_the_fixtures");
        return;
    }

    let (pcb1, dru1, b1) = height_and_thickness_fixture();
    let (pcb2, b2) = mirroring_fixture();

    for (tag, pcb, dru, board, kinds) in [
        (
            "dims",
            pcb1.as_str(),
            Some(dru1.as_str()),
            &b1,
            &["text_height", "text_thickness"][..],
        ),
        (
            "mirror",
            pcb2.as_str(),
            None,
            &b2,
            &["mirrored_text_on_front_layer", "nonmirrored_text_on_back_layer"][..],
        ),
    ] {
        let dir = TempDirGuard::new(tag);
        let pcb_path = dir.0.join("board.kicad_pcb");
        let rep_path = dir.0.join("drc.json");
        std::fs::write(&pcb_path, pcb).unwrap();
        if let Some(d) = dru {
            std::fs::write(dir.0.join("board.kicad_dru"), d).unwrap();
        }
        let status = Command::new("kicad-cli")
            .args(["pcb", "drc", "--format", "json", "-o"])
            .arg(&rep_path)
            .arg(&pcb_path)
            .status()
            .expect("run kicad-cli");
        assert!(status.success(), "kicad-cli failed on {tag}");

        let rep: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&rep_path).unwrap()).unwrap();
        let ticad_viols = run_drc(board);

        for kind in kinds {
            let k_uuids: HashSet<String> = rep["violations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| v["type"].as_str() == Some(*kind))
                .flat_map(|v| {
                    v["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|i| i["uuid"].as_str().map(str::to_owned))
                })
                .collect();
            let t_uuids: HashSet<String> = ticad_viols
                .iter()
                .filter(|v| v.kind == *kind)
                .flat_map(|v| v.item_uuids.iter().cloned())
                .collect();
            assert_eq!(
                t_uuids, k_uuids,
                "{tag}/{kind}: ticad ({t_uuids:?}) vs KiCad ({k_uuids:?})"
            );
        }
    }
}
