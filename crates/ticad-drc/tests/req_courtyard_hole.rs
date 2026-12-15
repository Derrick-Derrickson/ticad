//! Holes inside courtyards (T3.056, REQ_RUL_054).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::checks::courtyard_hole::{holes_in_courtyards, NPTH, PTH};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::par::NoCtx;
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId, Point, Rect};
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

fn uuid(n: u32, k: u32) -> String {
    format!("00000000-0000-0000-0000-0000000{n:02}{k:03}")
}

/// A footprint at (`x`, 0) on the top, with a 4 mm square courtyard on `F.CrtYd` when `courtyard`
/// (on `B.CrtYd` too when `both`), and `pads`.
fn fp(reference: &str, n: u32, x: f64, courtyard: bool, both: bool, pads: &str) -> String {
    let rect = |layer: &str, k: u32| {
        format!("(fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill none) (layer \"{layer}\") (uuid \"{}\"))", uuid(n, k))
    };
    let mut cy = String::new();
    if courtyard {
        cy += &rect("F.CrtYd", 2);
    }
    if both {
        cy += &rect("B.CrtYd", 3);
    }
    format!(
        "  (footprint \"T:{reference}\" (layer \"F.Cu\") (uuid \"{}\") (at {x} 0)\n    (property \"Reference\" \"{reference}\" (at 0 0) (layer \"F.Fab\") (uuid \"{}\"))\n    {cy}\n    {pads})\n",
        uuid(n, 1),
        uuid(n, 4)
    )
}

fn smd(n: u32) -> String {
    format!("(pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (uuid \"{}\"))", uuid(n, 10))
}

fn pth(n: u32, at: &str) -> String {
    format!("(pad \"1\" thru_hole circle (at {at}) (size 1.2 1.2) (drill 0.6) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", uuid(n, 11))
}

fn npth(n: u32) -> String {
    format!("(pad \"\" np_thru_hole circle (at 0 0) (size 0.8 0.8) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", uuid(n, 12))
}

fn slot(n: u32) -> String {
    format!("(pad \"1\" thru_hole oval (at 0 0) (size 3 1.2) (drill oval 2.6 0.6) (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))", uuid(n, 13))
}

/// Each host's courtyard spans x ± 2 mm. The guests are:
/// - B: a plated hole inside A.
/// - D: a non-plated hole inside C.
/// - F: a plated hole crossing E's edge.
/// - G: its own plated hole inside its own courtyard.
/// - I: a slot whose centre is outside H, but whose end crosses into it.
/// - J: a host with only a free via inside it.
/// - L: a plated hole inside K, whose courtyard is on both sides (reported once).
/// - N: a slot that only touches M's edge.
/// - P: pad copper over O's courtyard, with the hole outside it.
/// - R: a plated hole 3 µm into Q's courtyard; T: 10 µm into S's.
fn board_text() -> String {
    let mut s = String::from(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (38 "B.Mask" user) (39 "F.Mask" user) (35 "F.Paste" user) (44 "Edge.Cuts" user) (46 "B.CrtYd" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start -10 -10) (end 130 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
"#,
    );
    s += &fp("A", 1, 0.0, true, false, &smd(1));
    s += &fp("B", 2, 1.0, false, false, &pth(2, "0 0"));
    s += &fp("C", 3, 10.0, true, false, &smd(3));
    s += &fp("D", 4, 11.0, false, false, &npth(4));
    s += &fp("E", 5, 20.0, true, false, &smd(5));
    s += &fp("F", 6, 22.2, false, false, &pth(6, "0 0"));
    s += &fp("G", 7, 30.0, true, false, &pth(7, "1 0"));
    s += &fp("H", 8, 40.0, true, false, &smd(8));
    s += &fp("I", 9, 43.0, false, false, &slot(9));
    s += &fp("J", 10, 50.0, true, false, &smd(10));
    s += "  (via (at 50.5 0) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 0) (uuid \"00000000-0000-0000-0000-000000000098\"))\n";
    s += &fp("K", 11, 60.0, true, true, &smd(11));
    s += &fp("L", 12, 61.0, false, false, &pth(12, "0 0"));
    s += &fp("M", 13, 70.0, true, false, &smd(13));
    s += &fp("N", 14, 73.3, false, false, &slot(14));
    s += &fp("O", 15, 80.0, true, false, &smd(15));
    s += &fp("P", 16, 82.5, false, false, &pth(16, "0 0"));
    s += &fp("Q", 17, 90.0, true, false, &smd(17));
    s += &fp("R", 18, 92.297, false, false, &pth(18, "0 0"));
    s += &fp("S", 19, 100.0, true, false, &smd(19));
    s += &fp("T", 20, 102.29, false, false, &pth(20, "0 0"));
    s += ")\n";
    s
}

fn board() -> Board {
    board_from_tree(&parse(&board_text()).unwrap(), None).unwrap()
}

fn drc(b: &Board, kind: &str) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default()).into_iter().filter(|v| v.kind == kind).collect()
}

/// `(guest, host)` references of each violation, sorted.
fn pairs(b: &Board, v: &[Violation]) -> Vec<(String, String)> {
    let name = |u: &String| b.footprints.iter().find(|f| &f.uuid == u || f.pads.iter().any(|p| &p.uuid == u)).unwrap().reference.clone();
    let mut out: Vec<(String, String)> = v.iter().map(|v| (name(&v.item_uuids[0]), name(&v.item_uuids[1]))).collect();
    out.sort();
    out
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_owned(), b.to_owned())
}

// req: REQ_RUL_054
#[test]
fn req_rul_054_pth_inside_other_courtyard() {
    let b = board();
    let v = drc(&b, PTH);
    assert_eq!(pairs(&b, &v), vec![pair("B", "A"), pair("F", "E"), pair("I", "H"), pair("L", "K"), pair("T", "S")], "{v:#?}");
    let one = v.iter().find(|v| v.rule.contains("of B")).unwrap();
    assert_eq!(one.pos, Point::new(MM, 0), "the marker is at the hole");
    assert_eq!(one.layer, Some(LayerId::F_CRTYD));
    assert_eq!(one.rule, "hole of B pad 1 inside the courtyard of A");
    // The first item is the pad, the second the host footprint.
    assert_eq!(one.item_uuids[0], b.footprints[1].pads[0].uuid);
    assert_eq!(one.item_uuids[1], b.footprints[0].uuid);
}

// req: REQ_RUL_054
#[test]
fn req_rul_054_npth_inside_other_courtyard() {
    let b = board();
    let v = drc(&b, NPTH);
    assert_eq!(pairs(&b, &v), vec![pair("D", "C")]);
    // Each kind is a check of its own: ignoring one keeps the other.
    let mut b = board();
    std::sync::Arc::make_mut(&mut b.rules).rule_severities.insert(PTH.into(), "ignore".into());
    assert!(drc(&b, PTH).is_empty());
    assert_eq!(drc(&b, NPTH).len(), 1);
}

// req: REQ_RUL_054
#[test]
fn req_rul_054_own_holes_not_flagged() {
    let b = board();
    let all: Vec<(String, String)> = [PTH, NPTH].iter().flat_map(|k| pairs(&b, &drc(&b, k))).collect();
    for name in ["G", "J", "N", "P", "R"] {
        assert!(!all.iter().any(|(g, h)| g == name || h == name), "{name} is not flagged: {all:?}");
    }
    // An incremental run over a dirty rectangle checks the pairs near it only.
    let near_b = Rect::from_points(Point::new(MM / 2, -MM / 2), Point::new(3 * MM / 2, MM / 2));
    let v = holes_in_courtyards(&b, Some(near_b), &NoCtx).unwrap();
    assert_eq!(pairs(&b, &v), vec![pair("B", "A")]);
    let far = Rect::from_points(Point::new(120 * MM, 5 * MM), Point::new(121 * MM, 6 * MM));
    assert!(holes_in_courtyards(&b, Some(far), &NoCtx).unwrap().is_empty());
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Sorted item uuids of KiCad's violations of `kind`.
fn kicad_pairs(json: &str, kind: &str) -> Vec<Vec<String>> {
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
fn hole_in_courtyard_parity_with_kicad_cli() {
    assert!(Command::new("kicad-cli").arg("--version").output().is_ok(), "kicad-cli not found in PATH");
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_t3_056_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let pcb = dir.0.join("fixture.kicad_pcb");
    let json = dir.0.join("drc.json");
    std::fs::write(&pcb, board_text()).unwrap();
    let status = Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "-o"]).arg(&json).arg(&pcb).status().unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let report = std::fs::read_to_string(&json).unwrap();
    let (b, _) = ticad_model::load(&pcb).unwrap();
    for kind in [PTH, NPTH] {
        let theirs = kicad_pairs(&report, kind);
        let mut ours: Vec<Vec<String>> = drc(&b, kind)
            .iter()
            .map(|v| {
                let mut u = v.item_uuids.clone();
                u.sort();
                u
            })
            .collect();
        ours.sort();
        assert!(!theirs.is_empty(), "{kind}: KiCad reports the fixture");
        assert_eq!(ours, theirs, "{kind}");
    }
}
