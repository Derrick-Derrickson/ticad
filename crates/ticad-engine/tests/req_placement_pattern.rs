//! Acceptance tests for copying a placement pattern to a matching set (T3.084, REQ_BRD_177).
//! The boards are synthetic: two sets of components with no channel structure to rely on.

use std::path::PathBuf;
use ticad_core::mech_owner::set_owned_op;
use ticad_core::ops::ItemRef;
use ticad_engine::reuse::match_circuits;
use ticad_engine::reuse::pattern::{copy_pattern, Pattern, PatternRequest};
use ticad_engine::Engine;
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_req_pattern_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One two-pad part of a synthetic board.
struct P {
    reference: &'static str,
    lib: &'static str,
    at: (f64, f64),
    angle: f64,
    back: bool,
    locked: bool,
    /// A sheet instance and a symbol within it; empty for a part with no hierarchy.
    path: (&'static str, &'static str),
    nets: [&'static str; 2],
}

fn part(reference: &'static str, lib: &'static str, at: (f64, f64), nets: [&'static str; 2]) -> P {
    P { reference, lib, at, angle: 0.0, back: false, locked: false, path: ("", ""), nets }
}

fn pcb(parts: &[P]) -> String {
    let mut nets: Vec<&str> = Vec::new();
    let mut body = String::new();
    for (i, p) in parts.iter().enumerate() {
        let (cu, silk) = if p.back { ("B.Cu", "B.SilkS") } else { ("F.Cu", "F.SilkS") };
        let locked = if p.locked { "(locked yes)" } else { "" };
        body += &format!(
            "(footprint \"l:{}\" {locked} (layer \"{cu}\") (uuid \"00000000-0000-0000-0000-{i:012}\") (at {} {} {})\n\
             (property \"Reference\" \"{}\" (at 0 -2 {}) (layer \"{silk}\"))\n",
            p.lib, p.at.0, p.at.1, p.angle, p.reference, p.angle
        );
        if !p.path.0.is_empty() {
            body += &format!("(path \"/sheet-{0}/sym-{1}\") (sheetname \"/{0}/\")\n", p.path.0, p.path.1);
        }
        for (n, net) in p.nets.iter().enumerate() {
            let id = if net.is_empty() {
                0
            } else {
                match nets.iter().position(|x| x == net) {
                    Some(at) => at + 1,
                    None => {
                        nets.push(net);
                        nets.len()
                    }
                }
            };
            let x = if n == 0 { -0.8 } else { 0.8 };
            body += &format!(
                "(pad \"{}\" smd rect (at {x} 0 {}) (size 0.8 0.9) (layers \"{cu}\") (net {id} \"{net}\"))\n",
                n + 1,
                p.angle
            );
        }
        body += ")\n";
    }
    let decl: String = nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")\n", i + 1)).collect();
    format!(
        "(kicad_pcb (version 20241229) (generator \"ticad\")\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user) (37 \"F.SilkS\" user))\n\
         (net 0 \"\")\n{decl}{body})\n"
    )
}

fn open(tag: &str, parts: &[P]) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, pcb(parts)).expect("write board");
    let mut e = Engine::new();
    e.open(&path).expect("open board");
    (dir, e)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn run(e: &Engine, source: &[&str], target: &[&str], anchor: &str, map: &str) -> Result<Pattern, String> {
    let snapshot = e.snapshot().expect("snapshot");
    let (source, target) = (names(source), names(target));
    let request = PatternRequest { source: &source, target: &target, anchor, map };
    copy_pattern(&snapshot, &request).map_err(|e| e.0)
}

fn text_of(e: &Engine) -> String {
    e.s().expect("session").to_kicad_string()
}

fn fp<'a>(b: &'a Board, reference: &str) -> &'a Footprint {
    b.footprint(reference).unwrap_or_else(|| panic!("no {reference}"))
}

fn assert_pose(b: &Board, reference: &str, x: f64, y: f64, angle: f64, layer: LayerId) {
    let f = fp(b, reference);
    assert_eq!(f.pos, Point::new(mm_f64(x), mm_f64(y)), "{reference} position");
    let d = (f.angle - angle).rem_euclid(360.0);
    assert!(!(1e-6..=360.0 - 1e-6).contains(&d), "{reference} angle {} want {angle}", f.angle);
    assert_eq!(f.layer, layer, "{reference} side");
    assert!(f.pads.iter().all(|p| p.layers.contains(layer)), "{reference} pads stayed on the other side");
}

/// A source set (U1, two resistors that only their nets tell apart, a capacitor on the back) and
/// a target set wired the same way, scattered over the board, with one part outside both.
fn stages() -> Vec<P> {
    vec![
        part("U1", "U", (20.0, 20.0), ["/A1", "/A2"]),
        P { angle: 90.0, ..part("R1", "R", (25.0, 20.0), ["/A1", "/O1"]) },
        part("R2", "R", (20.0, 26.0), ["/A2", "/O2"]),
        P { back: true, ..part("C1", "C", (17.0, 20.0), ["/A1", "GND"]) },
        P { angle: 90.0, ..part("U11", "U", (60.0, 50.0), ["/B1", "/B2"]) },
        P { angle: 270.0, ..part("R12", "R", (90.0, 10.0), ["/B2", "/P2"]) },
        part("R11", "R", (95.0, 80.0), ["/B1", "/P1"]),
        part("C11", "C", (80.0, 70.0), ["/B1", "GND"]),
        part("R99", "R", (5.0, 5.0), ["GND", "/X"]),
    ]
}

const SOURCE: [&str; 4] = ["U1", "R1", "R2", "C1"];
const TARGET: [&str; 4] = ["C11", "R12", "U11", "R11"];

// req: REQ_BRD_177
#[test]
fn req_brd_177_pattern_applied_to_set_with_matching_footprints() {
    let (_dir, mut e) = open("applied", &stages());
    let before = text_of(&e);
    let done = run(&e, &SOURCE, &TARGET, "U1", "").expect("copy");
    assert!(done.partial.is_none(), "{}", done.text);
    assert!(done.locked.is_empty(), "{}", done.text);
    assert_eq!(done.ops.len(), 3, "the target anchor stays: {}", done.text);
    e.apply(done.ops).expect("apply");

    let b = e.board().expect("board");
    // The source and the part outside the sets are not touched.
    assert_pose(b, "U1", 20.0, 20.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R1", 25.0, 20.0, 90.0, LayerId::F_CU);
    assert_pose(b, "R2", 20.0, 26.0, 0.0, LayerId::F_CU);
    assert_pose(b, "C1", 17.0, 20.0, 0.0, LayerId::B_CU);
    assert_pose(b, "R99", 5.0, 5.0, 0.0, LayerId::F_CU);
    // The target anchor stays, turned by 90 degrees; the others stand about it as the source's do.
    assert_pose(b, "U11", 60.0, 50.0, 90.0, LayerId::F_CU);
    assert_pose(b, "R11", 60.0, 45.0, 180.0, LayerId::F_CU);
    assert_pose(b, "R12", 66.0, 50.0, 90.0, LayerId::F_CU);
    assert_pose(b, "C11", 60.0, 53.0, 90.0, LayerId::B_CU);

    // A second copy finds nothing to change, and the one commit undoes.
    let again = run(&e, &SOURCE, &TARGET, "U1", "").expect("copy");
    assert!(again.ops.is_empty(), "{:?}", again.ops);
    e.undo().expect("undo");
    assert_eq!(text_of(&e), before);
}

// req: REQ_BRD_177
#[test]
fn req_brd_177_sets_of_different_footprints_refused() {
    let (_dir, e) = open("footprints", &stages());
    let refused = |source: &[&str], target: &[&str], map: &str| {
        run(&e, source, target, "U1", map).expect_err("refused")
    };
    // A capacitor where the source has a resistor.
    let other = refused(&["U1", "R1"], &["U11", "C11"], "");
    assert!(other.contains("footprints") && other.contains("l:"), "{other}");
    // Too few and too many target components.
    let fewer = refused(&["U1", "R1", "R2"], &["U11", "R11"], "");
    assert!(fewer.contains("l:R"), "{fewer}");
    let more = refused(&["U1", "R1"], &["U11", "R11", "C11"], "");
    assert!(more.contains("l:C"), "{more}");
    // Matching sets, but a pair chosen by hand across footprints.
    let by_hand = refused(&["U1", "R1", "C1"], &["U11", "R11", "C11"], "R1:C11,C1:R11");
    assert!(by_hand.contains("different footprints"), "{by_hand}");
}

/// Two parallel resistors at a part, twice. Sheet paths tell the two sets' resistors apart, the
/// circuit does not.
fn parallel() -> Vec<P> {
    let on = |p: P, sheet, symbol| P { path: (sheet, symbol), ..p };
    vec![
        on(part("U1", "U", (20.0, 20.0), ["/A1", "/A2"]), "A", "u"),
        on(part("R1", "R", (25.0, 20.0), ["/A1", "/A2"]), "A", "r1"),
        on(part("R2", "R", (25.0, 24.0), ["/A1", "/A2"]), "A", "r2"),
        on(part("U11", "U", (60.0, 50.0), ["/B1", "/B2"]), "B", "u"),
        on(part("R11", "R", (80.0, 80.0), ["/B1", "/B2"]), "B", "r1"),
        on(part("R12", "R", (85.0, 80.0), ["/B1", "/B2"]), "B", "r2"),
    ]
}

// req: REQ_BRD_177
#[test]
fn req_brd_177_ambiguous_parts_need_manual_mapping() {
    let (_dir, mut e) = open("ambiguous", &parallel());
    let (source, target) = (["U1", "R1", "R2"], ["U11", "R11", "R12"]);
    // The hierarchy would pair the resistors; the pattern copy does not ask it.
    assert!(match_circuits(e.board().expect("board"), &source, &target).expect("match").is_complete());

    let before = text_of(&e);
    let reply = run(&e, &source, &target, "U1", "").expect("partial");
    assert!(reply.ops.is_empty(), "{:?}", reply.ops);
    let partial = reply.partial.as_ref().expect("partial mapping");
    assert_eq!(partial.source, ["R1", "R2", "U1"]);
    assert_eq!(partial.candidates, ["R11", "R12", "U11"]);
    assert_eq!(partial.map, "U1:U11");
    assert!(reply.text.contains("map=") && reply.text.contains(&partial.to_line()), "{}", reply.text);
    assert_eq!(text_of(&e), before);

    // Half a mapping by hand is still a question.
    let half = run(&e, &source, &target, "U1", "R1:R12").expect("partial");
    assert!(half.ops.is_empty() && half.partial.is_some(), "{}", half.text);
    // One target for two source components is refused.
    let shared = run(&e, &source, &target, "U1", "R1:R12,R2:R12").expect_err("refused");
    assert!(shared.contains("R12"), "{shared}");

    let done = run(&e, &source, &target, "U1", "R1:R12,R2:R11,U1:U11").expect("copy");
    assert!(done.partial.is_none(), "{}", done.text);
    e.apply(done.ops).expect("apply");
    let b = e.board().expect("board");
    assert_pose(b, "R12", 65.0, 50.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R11", 65.0, 54.0, 0.0, LayerId::F_CU);
}

/// Locked targets are left and named, and requests that make no sense are refused. No
/// requirement of its own.
#[test]
fn copy_pattern_leaves_locked_parts_and_refuses_bad_requests() {
    let mut parts = stages();
    parts.iter_mut().filter(|p| p.reference == "R11").for_each(|p| p.locked = true);
    let (_dir, mut e) = open("locked", &parts);
    let done = run(&e, &SOURCE, &TARGET, "U1", "").expect("copy");
    assert_eq!(done.locked, ["R11"], "{}", done.text);
    assert!(done.text.contains("locked") && done.text.contains("R11"), "{}", done.text);
    e.apply(done.ops).expect("apply");
    let b = e.board().expect("board");
    assert_pose(b, "R11", 95.0, 80.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R12", 66.0, 50.0, 90.0, LayerId::F_CU);

    let refused = |source: &[&str], target: &[&str], anchor: &str| {
        run(&e, source, target, anchor, "").expect_err("refused")
    };
    let both = refused(&["U1", "R1"], &["U11", "R1"], "U1");
    assert!(both.contains("R1") && both.contains("both"), "{both}");
    assert!(refused(&SOURCE, &TARGET, "U11").contains("anchor"), "the anchor is in the source");
    assert!(refused(&["U1", "ZZ9"], &TARGET, "U1").contains("ZZ9"));
    assert!(refused(&[], &TARGET, "U1").contains("source"));
    assert!(refused(&SOURCE, &[], "U1").contains("target"));
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_copy_pattern_leaves_mechanically_owned_targets() {
    let (_dir, mut e) = open("owned", &stages());
    let item = ItemRef::new(ItemKind::Footprint, fp(e.board().expect("board"), "R11").uuid.clone());
    let flag = set_owned_op(e.board().expect("board"), &[item], true).expect("flag").expect("a change");
    e.apply(vec![flag]).expect("flag");

    let done = run(&e, &SOURCE, &TARGET, "U1", "").expect("copy");
    assert_eq!(done.owned, ["R11"], "{}", done.text);
    assert!(done.text.contains("mechanically owned and left: R11"), "{}", done.text);
    e.apply(done.ops).expect("the other targets are placed");
    let b = e.board().expect("board");
    assert_pose(b, "R11", 95.0, 80.0, 0.0, LayerId::F_CU);
    assert_pose(b, "R12", 66.0, 50.0, 90.0, LayerId::F_CU);
}
