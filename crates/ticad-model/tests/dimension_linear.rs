//! T1.093: linear dimensions (aligned, horizontal, vertical) and baseline dimensions anchored to
//! board geometry.

use ticad_model::annot::{dimension, Anchor, DimKind, DimLayout, Dimension};
use ticad_model::board::Board;
use ticad_model::read;
use ticad_model::units::Point;
use ticad_sexpr::{parse, to_compact};

/// Footprint U1 at (10, 20) mm with pads 1 (0,0), 2 (5,3), 3 (10,0) and 4 (20,0) relative to it,
/// and a track from (0,30) to (10,30) mm. Absolute: pad 1 (10,20), pad 2 (15,23), pad 3 (20,20),
/// pad 4 (30,20), track end 1 (10,30).
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (17 "Dwgs.User" user) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (segment (start 0 30) (end 10 30) (width 0.25) (layer "F.Cu") (net 0) (uuid "track-1"))
  (footprint "Lib:X" (layer "F.Cu") (uuid "fp-1") (at 10 20)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS") (uuid "fp-1-ref"))
    (property "Value" "X" (at 0 0) (layer "F.Fab") (uuid "fp-1-val"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-1"))
    (pad "2" smd rect (at 5 3) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-2"))
    (pad "3" smd rect (at 10 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-3"))
    (pad "4" smd rect (at 20 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-4"))
  )
)"#;

fn board() -> Board {
    read::from_sexpr(&parse(BOARD).unwrap()).unwrap()
}

fn pad(uuid: &str) -> Anchor {
    Anchor::Pad { uuid: uuid.to_owned() }
}

fn pt(x_mm: i64, y_mm: i64) -> Point {
    Point::new(x_mm * 1_000_000, y_mm * 1_000_000)
}

/// Moves the footprint and all its pads by `d`, as a footprint move does.
fn move_footprint(b: &mut Board, d: Point) {
    let fp = b.footprints.iter_mut().next().unwrap();
    fp.pos = Point::new(fp.pos.x + d.x, fp.pos.y + d.y);
    for p in &mut fp.pads {
        p.pos = Point::new(p.pos.x + d.x, p.pos.y + d.y);
    }
}

/// Moves one pad, by its UUID.
fn move_pad(b: &mut Board, uuid: &str, d: Point) {
    let p = b.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()).find(|p| p.uuid == uuid).unwrap();
    p.pos = Point::new(p.pos.x + d.x, p.pos.y + d.y);
}

fn add_dim(b: &mut Board, d: Dimension) {
    let mut d = d;
    d.refresh(b);
    b.dimensions.push(d);
}

fn dim<'a>(b: &'a Board, uuid: &str) -> &'a Dimension {
    b.dimensions.iter().find(|d| d.uuid == uuid).unwrap()
}

fn layout(b: &Board, uuid: &str) -> DimLayout {
    dim(b, uuid).layout(b)
}

fn value(b: &Board, uuid: &str) -> i64 {
    dim(b, uuid).measure(b).unwrap()
}

// req: REQ_OUT_101
#[test]
fn req_out_101_aligned_horizontal_vertical_dimensions_follow_geometry() {
    let mut b = board();
    add_dim(&mut b, Dimension::new("d-al", DimKind::Aligned, pad("pad-1"), pad("pad-2"), 1_000_000));
    add_dim(&mut b, Dimension::new("d-h", DimKind::Horizontal, pad("pad-1"), pad("pad-3"), 1_000_000));
    add_dim(&mut b, Dimension::new("d-v", DimKind::Vertical, pad("pad-1"), pad("pad-2"), 1_000_000));

    // Exact integers: the aligned length sqrt(5^2 + 3^2) mm is floored to whole nanometres.
    assert_eq!(value(&b, "d-al"), 5_830_951);
    assert_eq!(value(&b, "d-h"), 10_000_000);
    assert_eq!(value(&b, "d-v"), 3_000_000);
    let before = layout(&b, "d-h");
    assert!(before.anchored);
    assert_eq!(before.texts[0].1, "10");

    // Moving the footprint moves both anchors: the values stay, the drawing moves by the offset.
    move_footprint(&mut b, pt(1, 2));
    assert_eq!(value(&b, "d-h"), 10_000_000);
    let after = layout(&b, "d-h");
    assert_ne!(before.lines, after.lines);
    assert_eq!(after.lines[0].0, Point::new(before.lines[0].0.x + 1_000_000, before.lines[0].0.y + 2_000_000));

    // Moving one pad changes the measured value and the text of the horizontal dimension.
    move_pad(&mut b, "pad-3", pt(2, 0));
    assert_eq!(value(&b, "d-h"), 12_000_000);
    assert_eq!(layout(&b, "d-h").texts[0].1, "12");
    assert_eq!(value(&b, "d-al"), 5_830_951);
}

// req: REQ_OUT_102
#[test]
fn req_out_102_baseline_dimensions_update() {
    let mut b = board();
    // Three horizontal baseline dimensions from one datum, pad 1.
    for (uuid, target) in [("base-2", "pad-2"), ("base-3", "pad-3"), ("base-4", "pad-4")] {
        add_dim(&mut b, Dimension::new(uuid, DimKind::Horizontal, pad("pad-1"), pad(target), 2_000_000));
    }
    assert_eq!(value(&b, "base-2"), 5_000_000);
    assert_eq!(value(&b, "base-3"), 10_000_000);
    assert_eq!(value(&b, "base-4"), 20_000_000);

    // Moving the shared datum by 1 mm moves all three, and each drawn line with it.
    let before: Vec<DimLayout> = ["base-2", "base-3", "base-4"].iter().map(|u| layout(&b, u)).collect();
    move_pad(&mut b, "pad-1", pt(1, 0));
    assert_eq!(value(&b, "base-2"), 4_000_000);
    assert_eq!(value(&b, "base-3"), 9_000_000);
    assert_eq!(value(&b, "base-4"), 19_000_000);
    for (uuid, old) in ["base-2", "base-3", "base-4"].iter().zip(&before) {
        let new = layout(&b, uuid);
        assert!(new.anchored);
        assert_eq!(new.lines[0].0.x, old.lines[0].0.x + 1_000_000);
        assert_eq!(new.lines[0].0.y, old.lines[0].0.y);
    }
    assert_eq!(layout(&b, "base-4").texts[0].1, "19");
}

// req: REQ_OUT_101
#[test]
fn req_out_101_unanchored_dimension_keeps_last_position() {
    let mut b = board();
    add_dim(&mut b, Dimension::new("d-h", DimKind::Horizontal, pad("pad-1"), pad("pad-3"), 1_000_000));
    let before = layout(&b, "d-h");

    // Delete pad 3: the dimension is unanchored, keeps its last drawn position and value text.
    for fp in b.footprints.iter_mut() {
        fp.pads.retain(|p| p.uuid != "pad-3");
    }
    let d = dim(&b, "d-h");
    assert_eq!(d.measure(&b), None);
    let after = layout(&b, "d-h");
    assert!(!after.anchored);
    assert_eq!(after.lines, before.lines);
    assert_eq!(after.texts, before.texts);
}

// req: REQ_OUT_101
#[test]
fn req_out_101_dimension_node_and_anchors_round_trip() {
    let mut b = board();
    add_dim(&mut b, Dimension::new("d-al", DimKind::Aligned, pad("pad-1"), pad("pad-2"), 1_000_000));
    add_dim(&mut b, Dimension::new("d-h", DimKind::Horizontal, Anchor::TrackEnd { uuid: "track-1".into(), end: 1 }, pad("pad-3"), -500_000));
    add_dim(&mut b, Dimension::new("d-v", DimKind::Vertical, pad("pad-1"), pad("pad-4"), 0));

    // Save the way the session does: nodes for the dimensions, anchors as extension properties.
    let mut root = parse(BOARD).unwrap();
    for d in b.dimensions.iter() {
        root.as_list_mut().unwrap().push(d.to_node());
    }
    dimension::write(&b, &mut root).unwrap();
    let text = to_compact(&root);
    assert!(text.contains("(dimension "));
    assert!(text.contains("ticad:dim.d-h"));

    // Reload from the text: the same anchors, the same values and the same drawing.
    let back = read::from_sexpr(&parse(&text).unwrap()).unwrap();
    assert_eq!(back.dimensions.len(), 3);
    for uuid in ["d-al", "d-h", "d-v"] {
        assert_eq!(dim(&back, uuid), dim(&b, uuid), "{uuid}");
        assert_eq!(layout(&back, uuid), layout(&b, uuid), "{uuid}");
    }
    assert_eq!(value(&back, "d-h"), 10_000_000);
    assert_eq!(dim(&back, "d-h").a, Some(Anchor::TrackEnd { uuid: "track-1".into(), end: 1 }));
    assert_eq!(layout(&back, "d-h").texts[0].1, "10");
    assert_eq!(pt(10, 30), dim(&back, "d-h").last[0]);
}

// req: REQ_OUT_101
#[test]
fn req_out_101_orthogonal_crossbar_at_start_plus_height_like_kicad() {
    // Anchors at different y: pad 1 (10, 20) and pad 2 (15, 23). KiCad puts the horizontal
    // crossbar at the first anchor's y plus the height, so y = 21 mm, not the larger y (23 mm).
    let mut b = board();
    add_dim(&mut b, Dimension::new("d-h", DimKind::Horizontal, pad("pad-1"), pad("pad-2"), 1_000_000));
    add_dim(&mut b, Dimension::new("d-v", DimKind::Vertical, pad("pad-1"), pad("pad-2"), 1_000_000));

    let h = layout(&b, "d-h");
    assert_eq!(h.lines[0], (pt(10, 20), pt(10, 21)));
    assert_eq!(h.lines[1], (pt(15, 23), pt(15, 21)));
    assert_eq!(h.lines[2], (pt(10, 21), pt(15, 21)));
    assert_eq!(h.texts[0].1, "5");

    // Vertical: crossbar at x = 10 + 1 = 11 mm, from pad 1's y (20) to pad 2's y (23).
    let v = layout(&b, "d-v");
    assert_eq!(v.lines[0], (pt(10, 20), pt(11, 20)));
    assert_eq!(v.lines[1], (pt(15, 23), pt(11, 23)));
    assert_eq!(v.lines[2], (pt(11, 20), pt(11, 23)));
    assert_eq!(v.texts[0].1, "3");
}
