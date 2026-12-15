//! Courtyard overlap and component clearance (T3.054, REQ_RUL_051, REQ_BRD_203).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::checks::courtyard_overlap::{courtyard_overlaps, KIND};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::par::NoCtx;
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId, Rect};
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

/// A footprint with a square courtyard of half-size `half` mm at (`x`, 0), on the top or the
/// bottom, with one SMD pad, or one plated through-hole pad when `tht`.
fn fp(reference: &str, n: u32, x: f64, half: f64, bottom: bool, tht: bool) -> String {
    let (cu, crt, paste, mask) = if bottom { ("B.Cu", "B.CrtYd", "B.Paste", "B.Mask") } else { ("F.Cu", "F.CrtYd", "F.Paste", "F.Mask") };
    let pad = if tht {
        format!("(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"00000000-0000-0000-0000-0000000{n:02}003\"))")
    } else {
        format!("(pad \"1\" smd rect (at 0 0) (size 0.8 0.8) (layers \"{cu}\" \"{paste}\" \"{mask}\") (uuid \"00000000-0000-0000-0000-0000000{n:02}003\"))")
    };
    format!(
        r#"  (footprint "Test:{reference}" (layer "{cu}") (uuid "00000000-0000-0000-0000-0000000{n:02}001") (at {x} 0)
    (property "Reference" "{reference}" (at 0 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-0000000{n:02}004"))
    (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (layer "{crt}") (uuid "00000000-0000-0000-0000-0000000{n:02}002"))
    {pad})
"#
    )
}

fn board_text(with_tht: bool) -> String {
    let mut s = String::from(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (44 "Edge.Cuts" user)
    (46 "B.CrtYd" user)
    (47 "F.CrtYd" user)
    (49 "F.Fab" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start -10 -10) (end 50 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
"#,
    );
    // U1 and U2 overlap by 1 mm.
    s += &fp("U1", 1, 0.0, 2.0, false, false);
    s += &fp("U2", 2, 3.0, 2.0, false, false);
    // R1 and R2 are 0.5 mm apart.
    s += &fp("R1", 3, 10.0, 1.0, false, false);
    s += &fp("R2", 4, 12.5, 1.0, false, false);
    // C1 on the bottom and C2 on the top overlap in plan, on different sides.
    s += &fp("C1", 5, 20.0, 1.0, true, false);
    s += &fp("C2", 6, 21.0, 1.0, false, false);
    if with_tht {
        // J1 is a through-hole part on the top over C3 on the bottom.
        s += &fp("J1", 7, 30.0, 2.0, false, true);
        s += &fp("C3", 8, 31.0, 1.0, true, false);
    }
    s += ")\n";
    s
}

fn board(with_tht: bool) -> Board {
    board_from_tree(&parse(&board_text(with_tht)).unwrap(), None).unwrap()
}

fn overlaps(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default()).into_iter().filter(|v| v.kind == KIND).collect()
}

/// The references of each violation's two footprints, and its layer.
fn pairs(b: &Board, v: &[Violation]) -> Vec<(String, String, LayerId)> {
    let mut out: Vec<(String, String, LayerId)> = v
        .iter()
        .map(|v| {
            let r: Vec<String> = v.item_uuids.iter().map(|u| b.footprints.iter().find(|f| &f.uuid == u).unwrap().reference.clone()).collect();
            (r[0].clone(), r[1].clone(), v.layer.unwrap())
        })
        .collect();
    out.sort();
    out
}

fn with_rules(mut b: Board, rules: &str) -> Board {
    b.custom_rules = format!("(version 1)\n{rules}\n");
    b
}

// req: REQ_RUL_051
#[test]
fn req_rul_051_overlapping_courtyards_flagged() {
    let b = board(true);
    let v = overlaps(&b);
    assert_eq!(
        pairs(&b, &v),
        vec![("J1".into(), "C3".into(), LayerId::B_CRTYD), ("U1".into(), "U2".into(), LayerId::F_CRTYD)],
        "U1/U2 overlap; R1/R2 do not touch; C1/C2 are on different sides; the through-hole J1 occupies the bottom too: {v:#?}"
    );
    let u = v.iter().find(|v| v.layer == Some(LayerId::F_CRTYD)).unwrap();
    assert_eq!((u.required, u.actual), (None, Some(0)));
    assert!(u.rule.contains("U1") && u.rule.contains("U2"), "{}", u.rule);
    // The position is in the overlap.
    assert!(Rect::from_points(ticad_model::Point::new(MM, -2 * MM), ticad_model::Point::new(2 * MM, 2 * MM)).contains(u.pos), "{:?}", u.pos);
}

// req: REQ_RUL_051
#[test]
fn req_rul_051_closer_than_courtyard_clearance() {
    let b = with_rules(board(false), "(rule \"spacing\" (constraint courtyard_clearance (min 1mm)))");
    let v = overlaps(&b);
    assert_eq!(pairs(&b, &v), vec![("R1".into(), "R2".into(), LayerId::F_CRTYD), ("U1".into(), "U2".into(), LayerId::F_CRTYD)]);
    let r = v.iter().find(|v| v.rule.contains("R1")).unwrap();
    // KiCad measures between the courtyards shrunk by 5 µm each: 0.5 mm apart reads 0.51 mm.
    assert_eq!((r.required, r.actual), (Some(MM), Some(510_000)));
    assert!(r.rule.contains("closer than the component clearance (rule spacing)"), "{}", r.rule);
    // The position is in the gap between them.
    assert!((11 * MM..=(23 * MM / 2)).contains(&r.pos.x), "{:?}", r.pos);

    // A clearance just under the gap flags nothing more than the overlap.
    let b = with_rules(board(false), "(rule \"spacing\" (constraint courtyard_clearance (min 0.49mm)))");
    assert_eq!(pairs(&b, &overlaps(&b)), vec![("U1".into(), "U2".into(), LayerId::F_CRTYD)]);
    // A rule with severity ignore turns the pair off.
    let b = with_rules(board(false), "(rule \"off\" (severity ignore) (constraint courtyard_clearance (min 0mm)))");
    assert!(overlaps(&b).is_empty());
}

// req: REQ_BRD_203
#[test]
fn req_brd_203_clearance_scoped_by_class_side_and_area() {
    // By component class: only pairs with a footprint of class Passive (R1).
    let mut b = with_rules(board(true), "(rule \"passive\" (constraint courtyard_clearance (min 1mm)) (condition \"A.ComponentClass == 'Passive'\"))");
    b.footprints.iter_mut().find(|f| f.reference == "R1").unwrap().component_class = vec!["Passive".into()];
    assert!(pairs(&b, &overlaps(&b)).contains(&("R1".into(), "R2".into(), LayerId::F_CRTYD)), "the rule matches with R1 as either A or B");
    b.footprints.iter_mut().find(|f| f.reference == "R1").unwrap().component_class.clear();
    assert!(!pairs(&b, &overlaps(&b)).iter().any(|p| p.0 == "R1"));

    // By board side: a bottom-only rule does not reach the top pair R1/R2, and a top-only one does.
    let bottom = with_rules(board(false), "(rule \"bottom\" (constraint courtyard_clearance (min 1mm)) (condition \"A.Layer == 'B.Cu'\"))");
    assert!(!pairs(&bottom, &overlaps(&bottom)).iter().any(|p| p.0 == "R1"));
    let top = with_rules(board(false), "(rule \"top\" (constraint courtyard_clearance (min 1mm)) (condition \"A.Layer == 'F.Cu'\"))");
    assert!(pairs(&top, &overlaps(&top)).iter().any(|p| p.0 == "R1"));

    // By rule area: a rule area around R1 and R2 only.
    let area = r#"  (zone (net 0) (net_name "") (layers "F.Cu" "B.Cu") (uuid "00000000-0000-0000-0000-000000000098") (name "dense") (hatch edge 0.5)
    (connect_pads (clearance 0)) (min_thickness 0.25)
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 8 -3) (xy 15 -3) (xy 15 3) (xy 8 3))))
"#;
    let text = board_text(false).trim_end().trim_end_matches(')').to_owned() + area + ")\n";
    let mut b = board_from_tree(&parse(&text).unwrap(), None).unwrap();
    b.custom_rules = "(version 1)\n(rule \"dense\" (constraint courtyard_clearance (min 1mm)) (condition \"A.intersectsArea('dense')\"))\n".into();
    assert_eq!(pairs(&b, &overlaps(&b)), vec![("R1".into(), "R2".into(), LayerId::F_CRTYD), ("U1".into(), "U2".into(), LayerId::F_CRTYD)]);
    // The same rule for an area elsewhere leaves R1/R2 alone.
    b.custom_rules = b.custom_rules.replace("'dense'", "'elsewhere'");
    assert_eq!(pairs(&b, &overlaps(&b)), vec![("U1".into(), "U2".into(), LayerId::F_CRTYD)]);
}

#[test]
fn courtyard_overlap_scope_checks_pairs_near_the_dirty_rectangle_once() {
    let b = board(true);
    let all = courtyard_overlaps(&b, None, &NoCtx).unwrap();
    assert_eq!(all.len(), 2, "each pair once");
    // A dirty rectangle over U2 finds U1/U2 only; one far from every footprint finds nothing.
    let near_u2 = Rect::from_points(ticad_model::Point::new(4 * MM, -MM), ticad_model::Point::new(5 * MM, MM));
    let v = courtyard_overlaps(&b, Some(near_u2), &NoCtx).unwrap();
    assert_eq!(pairs(&b, &v), vec![("U1".into(), "U2".into(), LayerId::F_CRTYD)]);
    let far = Rect::from_points(ticad_model::Point::new(40 * MM, 5 * MM), ticad_model::Point::new(41 * MM, 6 * MM));
    assert!(courtyard_overlaps(&b, Some(far), &NoCtx).unwrap().is_empty());
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `(kind, sorted item uuids)` of KiCad's violations of `kind` in its JSON report.
fn kicad_violations(json: &str, kind: &str) -> Vec<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(json).expect("kicad-cli JSON");
    let mut out: Vec<Vec<String>> = v["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["type"] == kind)
        .map(|x| {
            let mut u: Vec<String> = x["items"].as_array().into_iter().flatten().filter_map(|i| i["uuid"].as_str().map(str::to_owned)).collect();
            u.sort();
            u
        })
        .collect();
    out.sort();
    out
}

#[test]
fn courtyard_overlap_parity_with_kicad_cli() {
    assert!(Command::new("kicad-cli").arg("--version").output().is_ok(), "kicad-cli not found in PATH");
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_t3_054_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let pcb = dir.0.join("fixture.kicad_pcb");
    let json = dir.0.join("drc.json");
    // KiCad tests each courtyard layer on its own; the through-hole case is ticad's addition.
    std::fs::write(&pcb, board_text(false)).unwrap();
    let status = Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "-o"]).arg(&json).arg(&pcb).status().unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let theirs = kicad_violations(&std::fs::read_to_string(&json).unwrap(), KIND);
    let (b, _) = ticad_model::load(&pcb).unwrap();
    let mut ours: Vec<Vec<String>> = overlaps(&b)
        .iter()
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();
    ours.sort();
    assert_eq!(theirs.len(), 1, "KiCad finds the U1/U2 overlap");
    assert_eq!(ours, theirs);
}
