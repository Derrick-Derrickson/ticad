//! T1.119: angular, radius and diameter dimensions placed through the object commands, saved
//! through the engine's save path, reloaded, and checked for layout and measure.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::object;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::annot::{Anchor, DimKind, DimLayout, Dimension};
use ticad_model::board::Board;
use ticad_model::units::Point;

/// The same board as the model tests: two tracks meeting at (0, 0), an edge line, a circle of
/// radius 5 mm at (20, 20) and an arc centred at (40, 0) with radius 10 mm.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 0) (uuid "t-a"))
  (segment (start 0 0) (end 0 10) (width 0.25) (layer "F.Cu") (net 0) (uuid "t-b"))
  (gr_line (start 0 0) (end 10 10) (layer "Edge.Cuts") (width 0.1) (uuid "edge-1"))
  (gr_circle (center 20 20) (end 25 20) (layer "Edge.Cuts") (width 0.1) (fill no) (uuid "circ-1"))
  (gr_arc (start 50 0) (mid 40 10) (end 30 0) (layer "Edge.Cuts") (width 0.1) (uuid "arc-1"))
)"#;

/// A temporary directory, removed when the test ends (also on failure).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad_dim_cmd_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine(file: &Path) -> Engine {
    let mut r = Registry::new();
    object::register(&mut r).unwrap();
    let mut e = Engine::new();
    e.open(file).unwrap();
    e.set_dispatch(Arc::new(r));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

/// The UUID an `object.add` reply reports (its last word).
fn added(r: &Reply) -> String {
    assert!(!r.is_error, "{}", r.text);
    r.text.rsplit(' ').next().unwrap().to_string()
}

/// Millimetres to a point.
fn pt(x_mm: i64, y_mm: i64) -> Point {
    Point::new(x_mm * 1_000_000, y_mm * 1_000_000)
}

fn dim<'a>(b: &'a Board, uuid: &str) -> &'a Dimension {
    b.dimensions.iter().find(|d| d.uuid == uuid).unwrap()
}

fn layout(b: &Board, uuid: &str) -> DimLayout {
    dim(b, uuid).layout(b)
}

#[test]
fn req_brd_223_place_radius_and_diameter_dimensions() {
    let dir = TempDir::new("223");
    let src = dir.file("board.kicad_pcb");
    let out = dir.file("saved.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();

    let mut e = engine(&src);
    // A radius with a named rim point, a diameter and a radius on the default rim.
    let r_arc = added(&call(&mut e, "object.add", &[("kind", "dimension"), ("props", "Kind=radius Anchor_A=c:arc-1 Anchor_B=v:arc-1:0")]));
    let d_circ = added(&call(&mut e, "object.add", &[("kind", "dimension"), ("props", "Kind=diameter Anchor_A=c:circ-1")]));
    let r_circ = added(&call(&mut e, "object.add", &[("kind", "dimension"), ("props", "Kind=radius Anchor_A=c:circ-1")]));
    let got = call(&mut e, "object.get", &[("target", &d_circ), ("prop", "Kind")]);
    assert_eq!(got.text, "diameter");

    // Before saving: the values and the drawings come from the board.
    {
        let b = e.board().unwrap();
        assert_eq!(dim(b, &r_arc).measure(b), Some(10_000_000));
        assert_eq!(dim(b, &d_circ).measure(b), Some(10_000_000));
        assert_eq!(dim(b, &r_circ).measure(b), Some(5_000_000));
        assert_eq!(layout(b, &r_arc).texts[0].1, "R10");
        assert_eq!(layout(b, &d_circ).texts[0].1, "D10");
        assert_eq!(layout(b, &r_circ).texts[0].1, "R5");
    }

    // Save through the engine (the ticad-core save path), then reload.
    e.save(Some(out.as_path())).unwrap();
    let saved = std::fs::read_to_string(&out).unwrap();
    assert!(saved.contains("(type radial)"), "{saved}");
    // The saver may split nodes across lines; compare with whitespace collapsed.
    let flat = saved.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(" )", ")");
    assert!(flat.contains("(format (prefix \"∅\"))"), "{saved}");
    let back = engine(&out);
    let b = back.board().unwrap();
    assert_eq!(b.dimensions.len(), 3);

    // After the reload: the same kinds, values and drawings.
    assert_eq!(dim(b, &r_arc).kind, DimKind::Radius);
    assert_eq!(dim(b, &d_circ).kind, DimKind::Diameter);
    assert_eq!(dim(b, &r_circ).kind, DimKind::Radius);
    assert_eq!(dim(b, &r_arc).b, Some(Anchor::Vertex { uuid: "arc-1".into(), index: 0 }));
    assert_eq!(dim(b, &r_arc).measure(b), Some(10_000_000));
    assert_eq!(dim(b, &d_circ).measure(b), Some(10_000_000));
    assert_eq!(dim(b, &r_circ).measure(b), Some(5_000_000));
    assert_eq!(layout(b, &r_arc).texts[0].1, "R10");
    assert_eq!(layout(b, &d_circ).texts[0].1, "D10");
    assert_eq!(layout(b, &r_circ).texts[0].1, "R5");
    assert!(layout(b, &r_arc).anchored);
    // The radius runs from the arc's centre to its named rim point.
    assert_eq!(layout(b, &r_arc).lines[0], (pt(40, 0), pt(50, 0)));
    assert_eq!(layout(b, &r_circ).lines[0], (pt(20, 20), pt(25, 20)));
}

#[test]
fn req_out_108_reflex_is_set_through_object_set() {
    let dir = TempDir::new("reflex");
    let src = dir.file("board.kicad_pcb");
    let out = dir.file("saved.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();

    let mut e = engine(&src);
    let ang = added(&call(
        &mut e,
        "object.add",
        &[("kind", "dimension"), ("props", "Kind=angular Anchor_A=t:t-a:1 Anchor_B=t:t-a:0 Anchor_C=t:t-b:1")],
    ));
    assert_eq!(e.board().unwrap().dimensions.iter().find(|d| d.uuid == ang).unwrap().measure(e.board().unwrap()), Some(90_000_000));

    // The reflex choice is a property like any other: acute, then reflex, then acute again.
    let r = call(&mut e, "object.set", &[("target", &ang), ("props", "Reflex=true")]);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(call(&mut e, "object.get", &[("target", &ang), ("prop", "Reflex")]).text, "true");
    e.save(Some(out.as_path())).unwrap();
    let back = engine(&out);
    let b = back.board().unwrap();
    assert_eq!(dim(b, &ang).measure(b), Some(270_000_000));
    assert_eq!(layout(b, &ang).texts[0].1, "270.000 deg");

    let r = call(&mut e, "object.set", &[("target", &ang), ("props", "Reflex=false")]);
    assert!(!r.is_error, "{}", r.text);
    let b = e.board().unwrap();
    assert_eq!(dim(b, &ang).measure(b), Some(90_000_000));
}
