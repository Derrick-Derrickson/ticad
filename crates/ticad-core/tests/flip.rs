//! Flipping a footprint to the other side (T1.089, REQ_LIB_040).
//!
//! KiCad 10.0.8 behaviour, measured with the pcbnew Python module on a copy of a corpus board
//! (ecc83, footprint C1 at 90 degrees, and a 30 degree synthetic footprint):
//! - `FLIP_DIRECTION_LEFT_RIGHT` mirrors x about the footprint position and sets the angle to
//!   180 - angle (90 stays 90); `FLIP_DIRECTION_TOP_BOTTOM` mirrors y and sets it to -angle (90
//!   becomes -90). The user's KiCad settings store `flip_left_right: false`, i.e. top-bottom.
//! - The footprint layer goes top_cu to bottom_cu. Pad and graphic layers swap F.* and B.*; pad
//!   positions and graphic end points are mirrored about the footprint position; pads keep their
//!   order and their nets.
//! - Text fields get their layer swapped, their mirror flag toggled and their position mirrored
//!   (in the footprint frame). Field angles are not compared: KiCad 10 reads a field's angle as
//!   absolute and normalises keep-upright texts, while ticad's reader keeps it relative (a
//!   pre-existing difference). Datasheet and Description are KiCad mandatory fields that ticad
//!   keeps as footprint strings, so they are left out of the comparison.
//! The comparison below runs the same flip through pcbnew and through ticad and compares a text
//! dump of pads, segments and fields. Without pcbnew the comparison is skipped.

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_core::ops::{self, FlipAxis, Op};
use ticad_core::*;
use ticad_model::*;

/// Layers as KiCad writes them, with a 30 degree footprint U1 (two pads, segments and fields).
const LAYERS: &str = r#"(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user)
    (5 "F.SilkS" user "F.Silkscreen") (7 "B.SilkS" user "B.Silkscreen") (9 "F.Adhes" user "F.Adhesive")
    (11 "B.Adhes" user "B.Adhesive") (13 "F.Paste" user) (15 "B.Paste" user) (17 "Dwgs.User" user "User.Drawings")
    (25 "Edge.Cuts" user) (29 "B.CrtYd" user "B.Courtyard") (31 "F.CrtYd" user "F.Courtyard")
    (33 "B.Fab" user) (35 "F.Fab" user) (39 "User.1" user) (41 "User.2" user))"#;

fn board_text(footprint_extra: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  {LAYERS}
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:Test" (layer "F.Cu") (uuid "fp-1") (at 10 10 30)
    (property "Reference" "U1" (at 1 -2 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (property "Value" "X" (at 0 3 15) (layer "F.Fab") (uuid "fp-1-val"))
    (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (stroke (width 0.12) (type solid)) (uuid "fpg-1"))
    (fp_line (start 0 0) (end 2 1) (layer "B.Fab") (stroke (width 0.1) (type solid)) (uuid "fpg-2"))
    (fp_line (start -2 2) (end 2 2) (layer "F.CrtYd") (stroke (width 0.05) (type solid)) (uuid "fpg-3"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "N1") (uuid "pad-1"))
    (pad "2" thru_hole circle (at 1 0 45) (size 1.6 1.6) (drill 0.8) (layers "F.Cu" "B.Cu" "F.Mask" "B.Mask") (uuid "pad-2"))
    {footprint_extra}
  )
  (segment (start 1.25 2.5) (end 30 2.5) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-1")))
"#
    )
}

/// The sample board for the pcbnew comparison.
fn board() -> String {
    board_text("")
}

/// A temporary directory, removed when the guard is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-flip-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn open_text(dir: &TempDir, text: &str) -> Session {
    let p = dir.file("t.kicad_pcb");
    std::fs::write(&p, text).unwrap();
    Session::open(&p).unwrap()
}

fn flip(s: &mut Session, reference: &str, axis: FlipAxis) {
    s.apply(vec![Op::FlipFootprint { reference: reference.into(), axis }]).unwrap();
}

/// Millidegrees in (-180, 180], the same normalisation the Python side uses.
fn mdeg(a: f64) -> i64 {
    let v = (a * 1000.0).round() as i64;
    (v + 180_000).rem_euclid(360_000) - 180_000
}

/// Layer names for the comparison: outer and mechanical layers only. A `*.Cu` pad is on every
/// copper layer in KiCad but on the board's own stack in ticad, and the inner layers are not part
/// of the pairing, so they are left out on both sides.
fn layer_names(set: LayerSet) -> String {
    let mut names: Vec<String> = (0..=127u8).filter(|&i| set.contains(LayerId(i))).map(|i| LayerId(i).name()).collect();
    names.retain(|n| !(n.starts_with("In") && n.ends_with(".Cu")));
    names.sort();
    names.join(",")
}

/// Field names that pcbnew does not return from `GetFields` (KiCad's mandatory and hidden ones),
/// or that ticad keeps as footprint strings. They are left out on both sides.
const NOT_COMPARED: [&str; 3] = ["Datasheet", "Description", "ki_fp_filters"];

/// The footprint as lines of text, sorted: its layer, angle, pads (position, angle, layers),
/// segments (layer and end points) and fields (position in the footprint frame, layer, mirror
/// flag). The same format is printed by `KICAD_DUMP`.
fn dump(b: &Board, reference: &str) -> Vec<String> {
    let f = b.footprint(reference).unwrap();
    let mut out = vec![format!("fp layer={} angle={}", f.layer.name(), mdeg(f.angle))];
    for p in &f.pads {
        out.push(format!("pad {} at {} {} angle={} layers={}", p.number, p.pos.x, p.pos.y, mdeg(p.angle), layer_names(p.layers)));
    }
    for g in &f.graphics {
        if let GraphicGeom::Simple(Shape::Segment { a, b: e }) = &g.geom {
            out.push(format!("seg {} {} {} {} {}", g.layer.name(), a.x, a.y, e.x, e.y));
        }
    }
    for fl in f.fields.iter().filter(|fl| !NOT_COMPARED.contains(&fl.name.as_str())) {
        out.push(format!("field {} layer={} at {} {} mirror={}", fl.name, fl.layer.name(), fl.position.x, fl.position.y, fl.style.mirror));
    }
    out.sort();
    out
}

/// The same dump computed by pcbnew after `Flip`. Exit status 3 means pcbnew is not importable.
const KICAD_DUMP: &str = r#"
import math, sys
try:
    import pcbnew
except ImportError:
    sys.exit(3)
path, ref, axis = sys.argv[1], sys.argv[2], sys.argv[3]
b = pcbnew.LoadBoard(path)
fp = [f for f in b.GetFootprints() if f.GetReference() == ref][0]
direction = pcbnew.FLIP_DIRECTION_LEFT_RIGHT if axis == "lr" else pcbnew.FLIP_DIRECTION_TOP_BOTTOM
fp.Flip(fp.GetPosition(), direction)
def canon(n):
    n = n.replace("Silkscreen", "SilkS").replace("Adhesive", "Adhes").replace("Courtyard", "CrtYd")
    return {"top_cu": "F.Cu", "bottom_cu": "B.Cu"}.get(n, n)
def md(a):
    v = round(a * 1000)
    return (v + 180000) % 360000 - 180000
def layers(s):
    names = [canon(b.GetLayerName(i)) for i in s.Seq()]
    return ",".join(sorted(n for n in names if not (n.startswith("In") and n.endswith(".Cu"))))
o = fp.GetPosition()
th = math.radians(fp.GetOrientationDegrees())
c, s = math.cos(th), math.sin(th)
out = ["fp layer=%s angle=%d" % (canon(b.GetLayerName(fp.GetLayer())), md(fp.GetOrientationDegrees()))]
for p in fp.Pads():
    q = p.GetPosition()
    out.append("pad %s at %d %d angle=%d layers=%s" % (p.GetNumber(), q.x, q.y, md(p.GetOrientationDegrees()), layers(p.GetLayerSet())))
for g in fp.GraphicalItems():
    if g.GetClass() == "PCB_SHAPE" and g.GetShape() == pcbnew.SHAPE_T_SEGMENT:
        a, e = g.GetStart(), g.GetEnd()
        out.append("seg %s %d %d %d %d" % (canon(b.GetLayerName(g.GetLayer())), a.x, a.y, e.x, e.y))
for f in fp.GetFields():
    if f.GetName() in ("Datasheet", "Description", "ki_fp_filters"):
        continue
    dx, dy = f.GetPosition().x - o.x, f.GetPosition().y - o.y
    lx, ly = dx * c - dy * s, dx * s + dy * c
    out.append("field %s layer=%s at %d %d mirror=%s" % (f.GetName(), canon(b.GetLayerName(f.GetLayer())), round(lx), round(ly), "true" if f.IsMirrored() else "false"))
print("\n".join(sorted(out)))
"#;

/// The pcbnew dump of `reference` after the flip, or None when pcbnew is not available.
fn kicad_dump(path: &Path, reference: &str, axis: &str) -> Option<Vec<String>> {
    let out = Command::new("python3").args(["-I", "-c", KICAD_DUMP]).arg(path).arg(reference).arg(axis).output().ok()?;
    if out.status.code() == Some(3) {
        return None;
    }
    assert!(out.status.success(), "pcbnew failed: {}", String::from_utf8_lossy(&out.stderr));
    Some(String::from_utf8_lossy(&out.stdout).lines().map(str::to_owned).collect())
}

fn assert_on_back(b: &Board, reference: &str) {
    let f = b.footprint(reference).unwrap();
    assert_eq!(f.layer, LayerId::B_CU);
    assert!(f.pads.iter().all(|p| p.layers.contains(LayerId::B_CU) || !p.layers.contains(LayerId::F_CU)));
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_swaps_top_and_bottom_layer_pairs() {
    let dir = TempDir::new("kicad");
    for (axis, name) in [(FlipAxis::LeftRight, "lr"), (FlipAxis::TopBottom, "tb")] {
        let mut s = open_text(&dir, &board());
        flip(&mut s, "U1", axis);
        assert_on_back(&s.board, "U1");
        // The F.Cu pad 1 is on B.Cu afterwards; the through-hole pad keeps both copper layers.
        let f = s.board.footprint("U1").unwrap();
        let pad1 = f.pads.iter().find(|p| p.number == "1").unwrap();
        assert!(pad1.layers.contains(LayerId::B_CU) && pad1.layers.contains(LayerId::B_MASK) && !pad1.layers.contains(LayerId::F_CU));
        assert!(f.graphics.iter().any(|g| g.layer == LayerId::B_SILKS), "F.SilkS segment moves to B.SilkS");
        assert!(f.graphics.iter().any(|g| g.layer == LayerId::F_FAB), "B.Fab segment moves to F.Fab");
        let ours = dump(&s.board, "U1");
        match kicad_dump(&dir.file("t.kicad_pcb"), "U1", name) {
            None => eprintln!("pcbnew not importable; KiCad comparison for {name} skipped"),
            Some(theirs) => assert_eq!(ours, theirs, "flip {name} differs from KiCad"),
        }
    }
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_swaps_top_and_bottom_layer_pairs_corpus() {
    let root = std::env::var("TICAD_CORPUS").map(PathBuf::from).unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards"));
    let src = root.join("ecc83/ecc83-pp.kicad_pcb");
    let Ok(text) = std::fs::read_to_string(&src) else {
        eprintln!("corpus board missing; skipping");
        return;
    };
    let dir = TempDir::new("corpus");
    let mut s = open_text(&dir, &text);
    let before = dump(&s.board, "C1");
    flip(&mut s, "C1", FlipAxis::TopBottom);
    assert_on_back(&s.board, "C1");
    assert_ne!(dump(&s.board, "C1"), before);
    // pcbnew reads the untouched copy and flips it itself.
    match kicad_dump(&dir.file("t.kicad_pcb"), "C1", "tb") {
        None => eprintln!("pcbnew not importable; corpus comparison skipped"),
        Some(theirs) => assert_eq!(dump(&s.board, "C1"), theirs, "C1 flip differs from KiCad"),
    }
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_twice_restores_file_byte_for_byte() {
    let dir = TempDir::new("twice");
    let mut s = open_text(&dir, &board());
    let saved = dir.file("orig.kicad_pcb");
    s.save(Some(saved.as_path())).unwrap();
    let orig = std::fs::read(&saved).unwrap();
    for axis in [FlipAxis::LeftRight, FlipAxis::TopBottom] {
        flip(&mut s, "U1", axis);
        flip(&mut s, "U1", axis);
        let again = dir.file("again.kicad_pcb");
        s.save(Some(again.as_path())).unwrap();
        assert!(std::fs::read(&again).unwrap() == orig, "{axis:?} twice changes the file");
    }
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_user_pairs_and_private_layers_follow_pairing() {
    let dir = TempDir::new("pairs");
    // A user graphic on User.1, which is private to the footprint.
    let extra = r#"(private_layers "User.1")
    (fp_line (start 0 0) (end 3 0) (layer "User.1") (stroke (width 0.1) (type solid)) (uuid "fpg-u"))"#;
    let mut s = open_text(&dir, &board_text(extra));
    let mut b = s.board.clone();
    b.set_layer_pair(LayerId::user(1), LayerId::user(2)).unwrap();
    s.replace_board(b);
    let nets: Vec<NetId> = s.board.footprint("U1").unwrap().pads.iter().map(|p| p.net).collect();
    flip(&mut s, "U1", FlipAxis::LeftRight);
    let f = s.board.footprint("U1").unwrap();
    assert_eq!(f.private_layers, vec![LayerId::user(2)], "private layer follows the user pair");
    assert!(f.graphics.iter().any(|g| g.layer == LayerId::user(2)), "User.1 graphic moves to User.2");
    assert_eq!(f.pads.iter().map(|p| p.net).collect::<Vec<_>>(), nets, "pad nets are untouched");
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_op_is_its_own_inverse() {
    let dir = TempDir::new("inverse");
    let mut s = open_text(&dir, &board());
    let before = dump(&s.board, "U1");
    let op = Op::FlipFootprint { reference: "U1".into(), axis: FlipAxis::TopBottom };
    let inv = ops::apply(&mut s.board, op.clone()).unwrap();
    assert_eq!(inv, op);
    assert_on_back(&s.board, "U1");
    ops::apply(&mut s.board, inv).unwrap();
    assert_eq!(dump(&s.board, "U1"), before, "applying the inverse restores the footprint");
}
