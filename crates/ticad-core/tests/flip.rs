//! Flipping a footprint to the other side (T1.089, REQ_LIB_040).
//!
//! KiCad 10.0.8 behaviour, measured with the pcbnew Python module on a copy of a corpus board
//! and on a synthetic footprint:
//! - `FLIP_DIRECTION_LEFT_RIGHT` mirrors x about the footprint position and sets the footprint
//!   angle to 180 - angle; `FLIP_DIRECTION_TOP_BOTTOM` mirrors y and sets it to -angle. The user's
//!   KiCad settings store `flip_left_right: false`, i.e. top-bottom.
//! - Texts (footprint texts and fields) use another rule: left-right gives -angle and top-bottom
//!   180 - angle. A keep-upright text (every field, and a footprint text unless it is unlocked)
//!   is stored modulo 180 degrees, so those angles compare modulo 180.
//! - The footprint layer goes top_cu to bottom_cu. Pad, graphic and text layers swap F.* and B.*;
//!   a layer without a pair (a user layer) keeps its name. Mirror flags of texts and fields are
//!   toggled only on a layer that has a pair.
//! - Pad positions, graphic points and drill offsets are mirrored about the footprint position
//!   (in the pad's own frame for the offset). Pads keep their order and their nets.
//! - A chamfered pad moves its chamfer to the mirrored corner: top_left and bottom_left trade
//!   places, as do top_right and bottom_right (both axes).
//! - A trapezoid pad's delta is mirrored top-bottom in its own frame.
//!
//! Datasheet, Description and ki_fp_filters are KiCad's own fields that ticad keeps as footprint
//! strings, so they are left out of the comparison.
//! The comparison below runs the same flip through pcbnew and through ticad and compares a text
//! dump of pads (shape, chamfer, delta, drill offset, custom primitives), graphics (segments,
//! arcs, circles, rectangles, polygons, texts) and fields. Without pcbnew the comparison is
//! skipped.

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_core::ops::{self, FlipAxis, Op};
use ticad_core::*;
use ticad_model::padshape::{CORNER_BL, CORNER_TL};
use ticad_model::padstack::{LayerExtra, LayerShape};
use ticad_model::*;

/// Layers as KiCad writes them.
const LAYERS: &str = r#"(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user)
    (5 "F.SilkS" user "F.Silkscreen") (7 "B.SilkS" user "B.Silkscreen") (9 "F.Adhes" user "F.Adhesive")
    (11 "B.Adhes" user "B.Adhesive") (13 "F.Paste" user) (15 "B.Paste" user) (17 "Dwgs.User" user "User.Drawings")
    (25 "Edge.Cuts" user) (29 "B.CrtYd" user "B.Courtyard") (31 "F.CrtYd" user "F.Courtyard")
    (33 "B.Fab" user) (35 "F.Fab" user) (39 "User.1" user) (41 "User.2" user))"#;

/// A 30 degree footprint U1: pads of every shape kind (round, roundrect with one chamfer, a
/// second chamfer pair, trapezoid, custom), a footprint text on a side layer, a text and a field
/// on a user layer (no pair), an arc, a circle and a polygon.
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
    (property "Note" "N" (at 0 4 0) (layer "Dwgs.User") (uuid "fp-1-note") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "TXT" (at 2 3 20) (layer "F.SilkS") (uuid "fp-1-txt") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "DWG" (at 0 6 0) (layer "Dwgs.User") (uuid "fp-1-dwg") (effects (font (size 1 1) (thickness 0.15))) (unlocked yes))
    (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (stroke (width 0.12) (type solid)) (uuid "fpg-1"))
    (fp_line (start 0 0) (end 2 1) (layer "B.Fab") (stroke (width 0.1) (type solid)) (uuid "fpg-2"))
    (fp_line (start -2 2) (end 2 2) (layer "F.CrtYd") (stroke (width 0.05) (type solid)) (uuid "fpg-3"))
    (fp_arc (start -3 -3) (mid -2 -2.5) (end -3 -1) (layer "F.SilkS") (stroke (width 0.1) (type solid)) (uuid "fpg-4"))
    (fp_circle (center 3 3) (end 4 3) (layer "F.Fab") (stroke (width 0.1) (type solid)) (fill none) (uuid "fpg-5"))
    (fp_poly (pts (xy -4 -1) (xy -3 -1) (xy -3.5 0)) (layer "B.CrtYd") (stroke (width 0.05) (type solid)) (fill none) (uuid "fpg-6"))
    (pad "1" smd roundrect (at -1 0) (size 1 1) (roundrect_rratio 0.2) (chamfer_ratio 0.2) (chamfer top_left) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "N1") (uuid "pad-1"))
    (pad "2" thru_hole circle (at 1 0 45) (size 1.6 1.6) (drill 0.8) (layers "F.Cu" "B.Cu" "F.Mask" "B.Mask") (uuid "pad-2"))
    (pad "3" thru_hole circle (at 2 2) (size 1.6 1.6) (drill 0.8 (offset 0.3 0.1)) (layers "F.Cu" "B.Cu" "F.Mask" "B.Mask") (uuid "pad-3"))
    (pad "4" smd trapezoid (at 3 -2) (size 1 1) (rect_delta 0.2 0.3) (layers "F.Cu" "F.Mask") (uuid "pad-4"))
    (pad "5" smd custom (at 4 2) (size 1 1) (layers "F.Cu" "F.Mask") (options (clearance outline) (anchor rect)) (primitives (gr_line (start -0.5 0) (end 0.5 0.3) (width 0.1))) (uuid "pad-5"))
    (pad "6" smd roundrect (at -3 2) (size 1 1) (roundrect_rratio 0.2) (chamfer_ratio 0.2) (chamfer top_right bottom_left) (layers "F.Cu" "F.Mask") (uuid "pad-6"))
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

/// The millidegrees of a text angle: modulo 180 for a keep-upright text (KiCad stores it that
/// way), otherwise as `mdeg`.
fn text_mdeg(a: f64, keep_upright: bool) -> i64 {
    if keep_upright {
        ((a * 1000.0).round() as i64).rem_euclid(180_000)
    } else {
        mdeg(a)
    }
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

/// KiCad's pad shape number (`PAD_SHAPE`) for a ticad shape.
fn shape_kind(s: &PadShape) -> u8 {
    match s {
        PadShape::Circle => 0,
        PadShape::Rect => 1,
        PadShape::Oval => 2,
        PadShape::Trapezoid { .. } => 3,
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => 4,
        PadShape::ChamferedRect { .. } => 5,
        PadShape::Custom { .. } => 6,
    }
}

/// A length in nanometres rounded to the micrometre, the precision the dump compares circle
/// centres and radii at (KiCad rounds the radius of a circle through its end point).
fn to_um(nm: f64) -> i64 {
    (nm / 1000.0 + 0.5).floor() as i64
}

/// The centre and radius (micrometres) of the circle through three points. An arc is compared
/// by its circle and its end points, not by its middle point, because KiCad recomputes the
/// middle point of a flipped arc: the same arc, another point of it.
fn circle_um(a: Point, b: Point, c: Point) -> (i64, i64, i64) {
    let (ax, ay, bx, by, cx, cy) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64, c.x as f64, c.y as f64);
    let d = 2.0 * (ax * (by - cy) + bx * (cy - ay) + cx * (ay - by));
    let ux = ((ax * ax + ay * ay) * (by - cy) + (bx * bx + by * by) * (cy - ay) + (cx * cx + cy * cy) * (ay - by)) / d;
    let uy = ((ax * ax + ay * ay) * (cx - bx) + (bx * bx + by * by) * (ax - cx) + (cx * cx + cy * cy) * (bx - ax)) / d;
    let r = (ax - ux).hypot(ay - uy);
    (to_um(ux), to_um(uy), to_um(r))
}

/// One graphic as a line of the dump: its kind, layer and geometry. Texts carry their angle
/// (modulo 180 when keep-upright) and mirror flag.
fn graphic_line(g: &Graphic) -> String {
    let layer = g.layer.name();
    match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => format!("seg {layer} {} {} {} {}", a.x, a.y, b.x, b.y),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            let (cx, cy, r) = circle_um(*start, *mid, *end);
            let (e1, e2) = if (start.x, start.y) <= (end.x, end.y) { (start, end) } else { (end, start) };
            format!("arc {layer} {} {} {} {} center={cx},{cy} r={r}", e1.x, e1.y, e2.x, e2.y)
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => format!("circle {layer} {} {} r={}", center.x, center.y, to_um(*radius as f64)),
        GraphicGeom::Simple(Shape::Rect { a, b }) => format!("rect {layer} {} {} {} {}", a.x, a.y, b.x, b.y),
        GraphicGeom::Poly(pts) => {
            let pts: Vec<String> = pts.iter().map(|p| format!("{},{}", p.x, p.y)).collect();
            format!("poly {layer} {}", pts.join(" "))
        }
        GraphicGeom::Text { item, .. } => format!(
            "text {layer} {} at {} {} angle={} mirror={}",
            item.text.replace(' ', "_"),
            item.at.x,
            item.at.y,
            text_mdeg(item.angle, item.style.keep_upright),
            item.style.mirrored
        ),
    }
}

/// The footprint as lines of text, sorted: its layer and angle, its pads (position, angle,
/// layers, shape kind, chamfer corners, trapezoid delta, drill offset in KiCad's sign), its
/// graphics and its fields (position in the footprint frame, layer, mirror flag). The same format
/// is printed by `KICAD_DUMP`. A custom pad's primitives are not in the dump: pcbnew's Python API
/// does not expose them as a list (see `req_lib_040_flip_moves_custom_pad_primitives`).
fn dump(b: &Board, reference: &str) -> Vec<String> {
    let f = b.footprint(reference).unwrap();
    let mut out = vec![format!("fp layer={} angle={}", f.layer.name(), mdeg(f.angle))];
    for p in &f.pads {
        let chamfer = if let PadShape::ChamferedRect { corners, .. } = p.shape { corners } else { 0 };
        let delta = if let PadShape::Trapezoid { delta } = p.shape { delta } else { Point::ZERO };
        // KiCad's pad offset is the shape's offset from the hole: the opposite of ticad's. The
        // pad position is the copper centre (KiCad's shape position, not the hole).
        let offset = p.drill.as_ref().map_or(Point::ZERO, |d| Point::new(-d.offset.x, -d.offset.y));
        out.push(format!(
            "pad {} at {} {} angle={} layers={} shape={} chamfer={} delta={},{} offset={},{}",
            p.number,
            p.pos.x,
            p.pos.y,
            mdeg(p.angle),
            layer_names(p.layers),
            shape_kind(&p.shape),
            chamfer,
            delta.x,
            delta.y,
            offset.x,
            offset.y
        ));
    }
    // A property is both a field and a text graphic in ticad; KiCad lists it as a field only.
    let property_text = |g: &Graphic| matches!(&g.geom, GraphicGeom::Text { item, .. } if f.fields.iter().any(|fl| fl.layer == g.layer && fl.text == item.text));
    out.extend(f.graphics.iter().filter(|g| !property_text(g)).map(graphic_line));
    for fl in f.fields.iter().filter(|fl| !NOT_COMPARED.contains(&fl.name.as_str())) {
        // KiCad keeps every field upright.
        out.push(format!(
            "field {} layer={} at {} {} angle={} keep=true mirror={}",
            fl.name,
            fl.layer.name(),
            fl.position.x,
            fl.position.y,
            text_mdeg(fl.style.angle, true),
            fl.style.mirror
        ));
    }
    out.sort();
    out
}

/// The same dump computed by pcbnew after `Flip` (axis "lr" or "tb"), or of the file as it is
/// (axis "none"). Exit status 3 means pcbnew is not importable.
const KICAD_DUMP: &str = r#"
import math, sys
try:
    import pcbnew
except ImportError:
    sys.exit(3)
path, ref, axis = sys.argv[1], sys.argv[2], sys.argv[3]
b = pcbnew.LoadBoard(path)
fp = [f for f in b.GetFootprints() if f.GetReference() == ref][0]
if axis != "none":
    direction = pcbnew.FLIP_DIRECTION_LEFT_RIGHT if axis == "lr" else pcbnew.FLIP_DIRECTION_TOP_BOTTOM
    fp.Flip(fp.GetPosition(), direction)
def canon(n):
    n = n.replace("Silkscreen", "SilkS").replace("Adhesive", "Adhes").replace("Courtyard", "CrtYd")
    return {"top_cu": "F.Cu", "bottom_cu": "B.Cu", "User.Drawings": "Dwgs.User"}.get(n, n)
def lname(i):
    # The standard name: a board may rename a layer (pic_programmer calls F.Cu "top_layer").
    return canon(pcbnew.BOARD.GetStandardLayerName(i))
def um(nm):
    return math.floor(nm / 1000.0 + 0.5)
def md(a):
    v = round(a * 1000)
    return (v + 180000) % 360000 - 180000
def tmd(a, keep):
    v = round(a * 1000)
    return v % 180000 if keep else (v + 180000) % 360000 - 180000
def yn(v):
    return "true" if v else "false"
def layers(s):
    names = [lname(i) for i in s.Seq()]
    return ",".join(sorted(n for n in names if not (n.startswith("In") and n.endswith(".Cu"))))
def shape_line(g):
    if g.GetClass() == "PCB_TEXT":
        p = g.GetPosition()
        return "text %s %s at %d %d angle=%d mirror=%s" % (lname(g.GetLayer()), g.GetText().replace(" ", "_"), p.x, p.y, tmd(g.GetTextAngleDegrees(), g.IsKeepUpright()), yn(g.IsMirrored()))
    L = lname(g.GetLayer())
    sh = g.GetShape()
    if sh == pcbnew.SHAPE_T_SEGMENT:
        a, e = g.GetStart(), g.GetEnd()
        return "seg %s %d %d %d %d" % (L, a.x, a.y, e.x, e.y)
    if sh == pcbnew.SHAPE_T_ARC:
        a, e = g.GetStart(), g.GetEnd()
        c = g.GetCenter()
        r = math.hypot(a.x - c.x, a.y - c.y)
        e1, e2 = sorted([(a.x, a.y), (e.x, e.y)])
        return "arc %s %d %d %d %d center=%d,%d r=%d" % (L, e1[0], e1[1], e2[0], e2[1], um(c.x), um(c.y), um(r))
    if sh == pcbnew.SHAPE_T_CIRCLE:
        c = g.GetCenter()
        return "circle %s %d %d r=%d" % (L, c.x, c.y, um(g.GetRadius()))
    if sh == pcbnew.SHAPE_T_RECT:
        a, e = g.GetStart(), g.GetEnd()
        return "rect %s %d %d %d %d" % (L, a.x, a.y, e.x, e.y)
    if sh == pcbnew.SHAPE_T_POLY:
        ol = g.GetPolyShape().Outline(0)
        return "poly %s %s" % (L, " ".join("%d,%d" % (ol.CPoint(i).x, ol.CPoint(i).y) for i in range(ol.PointCount())))
    return "other %s %s" % (g.GetClass(), sh)
o = fp.GetPosition()
th = math.radians(fp.GetOrientationDegrees())
c, s = math.cos(th), math.sin(th)
out = ["fp layer=%s angle=%d" % (lname(fp.GetLayer()), md(fp.GetOrientationDegrees()))]
for p in fp.Pads():
    q, d, off = p.ShapePos(p.GetLayer()), p.GetDelta(), p.GetOffset()
    out.append("pad %s at %d %d angle=%d layers=%s shape=%d chamfer=%d delta=%d,%d offset=%d,%d" % (
        p.GetNumber(), q.x, q.y, md(p.GetOrientationDegrees()), layers(p.GetLayerSet()), p.GetShape(), p.GetChamferPositions(), d.x, d.y, off.x, off.y))
for g in fp.GraphicalItems():
    out.append(shape_line(g))
for f in fp.GetFields():
    if f.GetName() in ("Datasheet", "Description", "ki_fp_filters"):
        continue
    dx, dy = f.GetPosition().x - o.x, f.GetPosition().y - o.y
    lx, ly = dx * c - dy * s, dx * s + dy * c
    out.append("field %s layer=%s at %d %d angle=%d keep=%s mirror=%s" % (f.GetName(), lname(f.GetLayer()), round(lx), round(ly), tmd(f.GetTextAngleDegrees(), f.IsKeepUpright()), yn(f.IsKeepUpright()), yn(f.IsMirrored())))
print("\n".join(sorted(out)))
"#;

/// Asserts that two dumps are equal, listing the lines that only one side has.
fn assert_same(ours: &[String], theirs: &[String], what: &str) {
    let only_ours: Vec<&String> = ours.iter().filter(|l| !theirs.contains(l)).collect();
    let only_theirs: Vec<&String> = theirs.iter().filter(|l| !ours.contains(l)).collect();
    assert!(only_ours.is_empty() && only_theirs.is_empty(), "{what} differs from KiCad\n  ticad only: {only_ours:#?}\n  KiCad only: {only_theirs:#?}");
}

/// The pcbnew dump of `reference` after the flip `axis`, or None when pcbnew is not available.
/// `axis` "none" reads the file as it is.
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
            None => skip_or_fail("req_lib_040_flip_swaps_top_and_bottom_layer_pairs", "pcbnew not importable"),
            Some(theirs) => assert_same(&ours, &theirs, &format!("flip {name}")),
        }
    }
}

/// A test that found no corpus board or no pcbnew: fails, unless `TICAD_NO_CORPUS=1` is set, in
/// which case the skip is printed. A test never passes silently without its input.
fn skip_or_fail(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

/// The corpus board `rel` under `corpus/boards`, searched upwards from this crate so that a
/// worktree finds the main checkout's corpus. `TICAD_CORPUS` names the boards directory instead.
/// `None` when the board is not there; `TICAD_CORPUS` naming a missing board is a misconfiguration and panics.
fn corpus_board(rel: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("TICAD_CORPUS") {
        let p = PathBuf::from(root).join(rel);
        assert!(p.exists(), "corpus board {} missing", p.display());
        return Some(p);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join("corpus/boards").join(rel)).find(|p| p.exists())
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_swaps_top_and_bottom_layer_pairs_corpus() {
    let Some(src) = corpus_board("ecc83/ecc83-pp.kicad_pcb") else {
        skip_or_fail("req_lib_040_flip_swaps_top_and_bottom_layer_pairs_corpus", "corpus board not found");
        return;
    };
    let text = std::fs::read_to_string(src).unwrap();
    let dir = TempDir::new("corpus");
    let mut s = open_text(&dir, &text);
    let before = dump(&s.board, "C1");
    flip(&mut s, "C1", FlipAxis::TopBottom);
    assert_on_back(&s.board, "C1");
    assert_ne!(dump(&s.board, "C1"), before);
    // pcbnew reads the untouched copy and flips it itself.
    match kicad_dump(&dir.file("t.kicad_pcb"), "C1", "tb") {
        None => skip_or_fail("req_lib_040_flip_swaps_top_and_bottom_layer_pairs_corpus", "pcbnew not importable"),
        Some(theirs) => assert_same(&dump(&s.board, "C1"), &theirs, "C1 flip"),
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

/// ticad's own DRC of a board, as sorted lines of kind, layer, position and measured values.
fn ticad_drc_lines(b: &Board) -> Vec<String> {
    let idx = ticad_geom::CopperIndex::build(b);
    let mut lines: Vec<String> = ticad_drc::run(b, &idx, &ticad_drc::DrcOptions::default())
        .iter()
        .map(|v| format!("{} {:?} {:?} {:?} {:?}", v.kind, v.layer, v.pos, v.required, v.actual))
        .collect();
    lines.sort();
    lines
}

/// kicad-cli opens the board and writes its DRC report. Panics when it fails; does nothing when
/// kicad-cli is not installed.
fn kicad_cli_opens(board: &Path, report: &Path) {
    match Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "--output"]).arg(report).arg(board).output() {
        Ok(out) => assert!(out.status.success() && report.exists(), "kicad-cli cannot open {}: {}", board.display(), String::from_utf8_lossy(&out.stderr)),
        Err(e) => eprintln!("kicad-cli not available, its check is skipped: {e}"),
    }
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_save_reload_matches() {
    // A copy of the corpus board: the test never writes the corpus itself.
    let Some(src) = corpus_board("pic_programmer/pic_programmer.kicad_pcb") else {
        eprintln!("skipped: the corpus board is not present");
        return;
    };
    let text = std::fs::read_to_string(src).unwrap();
    let dir = TempDir::new("save-reload");
    let mut s = open_text(&dir, &text);
    flip(&mut s, "U1", FlipAxis::TopBottom);
    let flipped = dump(&s.board, "U1");
    let drc = ticad_drc_lines(&s.board);
    let out = dir.file("flipped.kicad_pcb");
    s.save(Some(out.as_path())).expect("a flipped footprint with texts is written");
    // Reloaded, the board is the flipped board: the pads, the drawings and every text (layer,
    // mirror, anchor and angle), and its DRC is the DRC of the flipped board.
    let back = Session::open(&out).unwrap();
    assert_on_back(&back.board, "U1");
    assert_eq!(dump(&back.board, "U1"), flipped, "the reloaded footprint is the flipped one");
    assert_eq!(ticad_drc_lines(&back.board), drc, "the DRC of the saved board is the DRC of the flipped board");
    // KiCad reads the saved file itself: its footprint is the flipped one, text for text.
    match kicad_dump(&out, "U1", "none") {
        None => eprintln!("pcbnew not importable; KiCad reading of the saved file skipped"),
        Some(theirs) => assert_same(&flipped, &theirs, "the saved file as KiCad reads it"),
    }
    kicad_cli_opens(&out, &dir.file("kicad-drc.json"));
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_save_refuses_text_without_uuid() {
    // A KiCad 7 board (version 20221018) names its texts by tstamp, which the reader does not
    // take as an id. A flipped text would have no node to be written to, so the save is refused
    // and nothing is written: before, the texts stayed on F.SilkS and F.Fab.
    let legacy = format!(
        r#"(kicad_pcb (version 20221018) (generator pcbnew)
  (general (thickness 1.6))
  (paper "A4")
  {LAYERS}
  (net 0 "")
  (footprint "Lib:Test" (layer "F.Cu") (tstamp "fp-1") (at 10 10)
    (fp_text reference "R1" (at 0 -2) (layer "F.SilkS") (tstamp "t-ref") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text value "V" (at 0 2) (layer "F.Fab") (tstamp "t-val") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text user "TXT" (at 2 3) (layer "F.SilkS") (tstamp "t-txt") (effects (font (size 1 1) (thickness 0.15))))
    (fp_line (start -1 -1) (end 1 -1) (layer "F.SilkS") (stroke (width 0.12) (type solid)) (tstamp "g-1"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (tstamp "pad-1"))
  )
)
"#
    );
    let dir = TempDir::new("tstamp");
    let mut s = open_text(&dir, &legacy);
    flip(&mut s, "R1", FlipAxis::TopBottom);
    assert_eq!(s.board.footprint("R1").unwrap().layer, LayerId::B_CU);
    let out = dir.file("flipped.kicad_pcb");
    let err = s.save(Some(out.as_path())).expect_err("a flipped text without a uuid is refused");
    assert!(err.to_string().contains("has no uuid"), "{err}");
    assert!(!out.exists(), "a refused save writes nothing");
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_rotate_save_tstamp_board_succeeds() {
    // A plain rotation of a footprint whose texts have only a tstamp is written (the texts turn
    // with it); only a change the text patch alone could write is refused.
    let legacy = format!(
        r#"(kicad_pcb (version 20221018) (generator pcbnew)
  (general (thickness 1.6))
  (paper "A4")
  {LAYERS}
  (net 0 "")
  (footprint "Lib:Test" (layer "F.Cu") (tstamp "fp-1") (at 10 10)
    (fp_text reference "R1" (at 0 -2) (layer "F.SilkS") (tstamp "t-ref") (effects (font (size 1 1) (thickness 0.15))))
    (fp_text value "V" (at 0 2) (layer "F.Fab") (tstamp "t-val") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (tstamp "pad-1"))
  )
)
"#
    );
    let dir = TempDir::new("tstamp-rot");
    let mut s = open_text(&dir, &legacy);
    s.apply(vec![Op::PlaceFootprint { reference: "R1".into(), pos: Point::new(20_000_000, 20_000_000), angle: 90.0 }]).unwrap();
    let out = dir.file("rotated.kicad_pcb");
    s.save(Some(out.as_path())).expect("a rotation saves");
    let back = Session::open(&out).unwrap();
    assert_eq!(back.board.footprint("R1").unwrap().angle, 90.0);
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
fn req_lib_040_flip_moves_custom_pad_primitives() {
    // The custom pad 5 has a segment primitive, mirrored top-bottom about the footprint origin
    // (pcbnew's Python API cannot list the primitives, so KiCad is not compared here).
    let dir = TempDir::new("prims");
    let mut s = open_text(&dir, &board());
    let before = match &s.board.footprint("U1").unwrap().pads.iter().find(|p| p.number == "5").unwrap().shape {
        PadShape::Custom { prims, .. } => prims.clone(),
        other => panic!("pad 5 is not custom: {other:?}"),
    };
    let origin = s.board.footprint("U1").unwrap().pos;
    flip(&mut s, "U1", FlipAxis::TopBottom);
    let f = s.board.footprint("U1").unwrap();
    let pad = f.pads.iter().find(|p| p.number == "5").unwrap();
    assert!(pad.layers.contains(LayerId::B_CU) && !pad.layers.contains(LayerId::F_CU));
    let PadShape::Custom { prims, .. } = &pad.shape else { panic!("pad 5 lost its custom shape") };
    let mirror = |p: Point| Point::new(p.x, 2 * origin.y - p.y);
    let (GraphicGeom::Simple(Shape::Segment { a: a0, b: b0 }), GraphicGeom::Simple(Shape::Segment { a, b })) = (&before[0].geom, &prims[0].geom) else {
        panic!("primitive is not a segment")
    };
    assert_eq!((*a, *b), (mirror(*a0), mirror(*b0)), "primitive points mirror about the origin");
}

// req: REQ_LIB_040
#[test]
fn req_lib_040_flip_moves_padstack_extra_shapes() {
    // Anti-pad, thermal and keepout shapes of a padstack move with the flip like the copper.
    let dir = TempDir::new("extras");
    let mut s = open_text(&dir, &board());
    let mut b = s.board.clone();
    let id = b.footprints.by_key("U1").unwrap();
    let pad = b.footprints.get_mut(id).unwrap().pads.iter_mut().find(|p| p.number == "1").unwrap();
    let anti = LayerShape { shape: PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: 0.2, corners: CORNER_TL }, size: (1_000_000, 1_000_000) };
    pad.padstack.extra.push((LayerId::F_CU, LayerExtra { anti_pad: Some(anti), thermal: None, keepout: None }));
    s.replace_board(b);
    flip(&mut s, "U1", FlipAxis::TopBottom);
    let pad = s.board.footprint("U1").unwrap().pads.iter().find(|p| p.number == "1").unwrap();
    let (layer, extra) = &pad.padstack.extra[0];
    assert_eq!(*layer, LayerId::B_CU);
    let anti = extra.anti_pad.as_ref().unwrap();
    assert!(matches!(anti.shape, PadShape::ChamferedRect { corners: CORNER_BL, .. }), "anti-pad chamfer moves to bottom_left: {:?}", anti.shape);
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

/// A counterbore or countersink of a pad changes face with its footprint, as `pcbnew` 10.0.9
/// does, so the drill outputs machine the right side.
// req: REQ_BRD_045
#[test]
fn req_brd_045_flip_moves_pad_post_machining_to_the_other_face() {
    use ticad_model::padstack::Face;
    let dir = TempDir::new("post-machining");
    let text = format!(
        r#"(kicad_pcb (version 20260206) (generator "pcbnew") (general (thickness 1.6)) {LAYERS}
  (footprint "Lib:H" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 10)
    (property "Reference" "H1" (at 0 0 0) (layer "F.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
    (pad "1" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "F&B.Cu" "*.Mask")
      (front_post_machining counterbore (size 6) (depth 1))
      (uuid "33333333-3333-3333-3333-333333333333"))))"#
    );
    let mut s = open_text(&dir, &text);
    let faces = |s: &Session| -> Vec<Face> {
        s.board.footprint("H1").unwrap().pads[0].padstack.post_machining.iter().map(|p| p.face).collect()
    };
    assert_eq!(faces(&s), [Face::Top]);
    flip(&mut s, "H1", FlipAxis::TopBottom);
    assert_eq!(faces(&s), [Face::Bottom]);
    flip(&mut s, "H1", FlipAxis::LeftRight);
    assert_eq!(faces(&s), [Face::Top]);
}
