//! T1.159: a barcode on copper is copper. Its dark cells are in the copper index, so DRC clearance
//! and shorts see it like text: a track too close to it is a clearance violation, and a track of
//! a net crossing it while another net crosses it too is a short.

use std::sync::Arc;

use ticad_drc::{run, DrcOptions};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::annot::{Barcode, BarcodeKind, BarcodeLayout};
use ticad_model::board::{TrackGeom, Track};
use ticad_model::*;

const MM: Nm = 1_000_000;
const WIDTH: Nm = 250_000;

fn board() -> Board {
    let mut b = Board::new();
    b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    b
}

/// A QR code on F.Cu at the origin, with no net (a barcode joins nothing).
fn qr(uuid: &str) -> Barcode {
    Barcode { uuid: uuid.into(), kind: BarcodeKind::QrCode, content: "SN-1".into(), layer: LayerId::F_CU, ..Default::default() }
}

/// The bounding box of the dark cells: (min x, max x, min y, max y).
fn dark_bbox(l: &BarcodeLayout) -> (Nm, Nm, Nm, Nm) {
    let pts = || l.cells.iter().flatten();
    (
        pts().map(|p| p.x).min().unwrap(),
        pts().map(|p| p.x).max().unwrap(),
        pts().map(|p| p.y).min().unwrap(),
        pts().map(|p| p.y).max().unwrap(),
    )
}

fn centre(cell: &[Point]) -> Point {
    Point::new((cell[0].x + cell[2].x) / 2, (cell[0].y + cell[2].y) / 2)
}

fn track(a: Point, b: Point, net: NetId, uuid: &str) -> Track {
    Track { geom: TrackGeom::Segment { a, b }, width: WIDTH, layer: LayerId::F_CU, net, locked: false, uuid: uuid.into() }
}

fn involving_barcode(v: &[ticad_drc::Violation], kind: &str) -> usize {
    v.iter().filter(|x| x.kind == kind && x.items.iter().any(|i| matches!(i, ItemRef::Barcode(0)))).count()
}

// req: REQ_OUT_126
#[test]
fn copper_barcode_has_clearance_violation_to_track() {
    let mut b = board();
    let n = b.intern_net("B");
    let bc = qr("bc");
    b.barcodes.push(bc.clone());
    let l = bc.layout_in(&b, None).expect("barcode layout");
    let (_, x1, y0, y1) = dark_bbox(&l);
    // A vertical track of net B alongside the symbol's right edge: 0.1 mm off is a clearance
    // violation at the 0.2 mm rule, 0.5 mm off is clean.
    let at = |gap: Nm| {
        let x = x1 + gap + WIDTH / 2;
        track(Point::new(x, y0 - 2 * MM), Point::new(x, y1 + 2 * MM), n, "t")
    };
    b.tracks.push(at(100_000));
    let idx = CopperIndex::build(&b);
    let v = run(&b, &idx, &DrcOptions::default());
    assert_eq!(involving_barcode(&v, "clearance"), 1, "0.1 mm from the barcode is a clearance violation: {v:?}");

    b.tracks[0] = at(500_000);
    let idx = CopperIndex::build(&b);
    let v = run(&b, &idx, &DrcOptions::default());
    assert_eq!(involving_barcode(&v, "clearance") + involving_barcode(&v, "shorting_items"), 0, "0.5 mm is clean: {v:?}");
}

// req: REQ_OUT_126
#[test]
fn copper_barcode_shorting_two_nets_is_reported() {
    let mut b = board();
    let a = b.intern_net("A");
    let n = b.intern_net("B");
    let bc = qr("bc");
    b.barcodes.push(bc.clone());
    let l = bc.layout_in(&b, None).expect("barcode layout");
    let (x0, x1, _, _) = dark_bbox(&l);
    // Net A enters the symbol at its leftmost dark module and net B at its rightmost; both end
    // inside the symbol, so the barcode is the copper that joins them.
    let left = l.cells.iter().map(|c| centre(c)).min_by_key(|p| p.x).unwrap();
    let right = l.cells.iter().map(|c| centre(c)).max_by_key(|p| p.x).unwrap();
    assert!(x0 <= left.x && left.x < right.x && right.x <= x1, "both ends are inside the symbol");
    b.tracks.push(track(left, Point::new(x0 - 5 * MM, left.y), a, "ta"));
    b.tracks.push(track(right, Point::new(x1 + 5 * MM, right.y), n, "tb"));
    let idx = CopperIndex::build(&b);
    let v = run(&b, &idx, &DrcOptions::default());
    let shorts = |t: usize| {
        v.iter().filter(|x| x.kind == "shorting_items" && x.items.contains(&ItemRef::Barcode(0)) && x.items.contains(&ItemRef::Track(t as u32))).count()
    };
    assert!(shorts(0) >= 1, "the barcode shorts track A: {v:?}");
    assert!(shorts(1) >= 1, "the barcode shorts track B: {v:?}");
}

/// A board with one footprint `U1` on F.Cu at (30, 10) mm turned by 90 degrees, holding a QR code
/// `uuid` at its origin, so the code's layout follows the footprint's position and rotation.
fn board_with_fp_qr(uuid: &str) -> Board {
    let src = "(kicad_pcb (version 20260206) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\")\n\
        (footprint \"Lib:X\" (layer \"F.Cu\") (at 30 10 90) (uuid \"fp1\")\n(property \"Reference\" \"U1\") (property \"Value\" \"v\")))";
    let mut b = ticad_model::read::board_from_tree(&ticad_sexpr::parse(src).unwrap(), None).unwrap();
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    b.footprints[0].barcodes.push(qr(uuid));
    b
}

// req: REQ_OUT_126
#[test]
fn footprint_copper_barcode_has_clearance_violation_to_track() {
    let mut b = board_with_fp_qr("fbc");
    let n = b.intern_net("B");
    let fp_item = ItemRef::FpBarcode { fp: 0, idx: 0 };
    let l = b.footprints[0].barcodes[0].layout_in(&b, Some(&b.footprints[0])).expect("barcode layout");
    let (_, x1, y0, y1) = dark_bbox(&l);
    let at = |gap: Nm| {
        let x = x1 + gap + WIDTH / 2;
        track(Point::new(x, y0 - 2 * MM), Point::new(x, y1 + 2 * MM), n, "t")
    };
    let clearance = |v: &[ticad_drc::Violation]| v.iter().filter(|x| x.kind == "clearance" && x.items.contains(&fp_item)).count();

    b.tracks.push(at(100_000));
    let idx = CopperIndex::build(&b);
    let v = run(&b, &idx, &DrcOptions::default());
    assert_eq!(clearance(&v), 1, "0.1 mm from the footprint barcode is a clearance violation: {v:?}");
    let described = ticad_drc::describe(&b, fp_item);
    assert!(described.contains("barcode of U1 on F.Cu"), "{described}");
    assert_eq!(ticad_drc::item_uuid(&b, fp_item).as_deref(), Some("fbc"));

    b.tracks[0] = at(500_000);
    let idx = CopperIndex::build(&b);
    let v = run(&b, &idx, &DrcOptions::default());
    assert_eq!(clearance(&v), 0, "0.5 mm from the footprint barcode is clean: {v:?}");
}
