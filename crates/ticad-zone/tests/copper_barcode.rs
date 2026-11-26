//! T1.159: the zone filler knocks a copper barcode out of a pour as it knocks out any other copper
//! of another net: the fill has no copper where a dark module of the barcode is.

use ticad_geom::prim::{pt_in_poly, P};
use ticad_model::annot::{Barcode, BarcodeKind};
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;

const MM: i64 = 1_000_000;

fn square(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn zone(net: NetId) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: "cu".into(),
        priority: 0,
        outline: vec![square(0, 0, 20, 20)],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        // Keep every island: nothing of the test pour is connected to a pad.
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "cu".into(),
    }
}

/// A 20 x 20 mm GND pour on F.Cu inside a 20 x 20 mm board outline, with a QR code at (5, 5) mm
/// on F.Cu when `barcode` is set.
fn board(barcode: bool) -> Board {
    let mut b = Board::new();
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a: p(0, 0), b: p(20, 20) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
    let net = b.intern_net("GND");
    b.zones.push(zone(net));
    if barcode {
        b.barcodes.push(Barcode {
            uuid: "bc".into(),
            kind: BarcodeKind::QrCode,
            content: "SN-1".into(),
            at: Point::new(5 * MM, 5 * MM),
            layer: LayerId::F_CU,
            ..Default::default()
        });
    }
    b
}

/// Whether `p` (mm) is in the filled copper of F.Cu (even-odd over the rings).
fn filled_at(fills: &[(LayerId, Vec<Point>)], p: (f64, f64)) -> bool {
    let pt = P::new(p.0 * MM as f64, p.1 * MM as f64);
    let n = fills.iter().filter(|(l, pts)| *l == LayerId::F_CU && pt_in_poly(pt, &pts.iter().map(|q| P::from(*q)).collect::<Vec<_>>())).count();
    n % 2 == 1
}

fn fill_of(b: &Board) -> Vec<(LayerId, Vec<Point>)> {
    let (fills, _) = ticad_zone::fill_all(b);
    fills[0].clone()
}

// req: REQ_OUT_126
#[test]
fn zone_fill_knocks_out_copper_barcode() {
    let plain = fill_of(&board(false));
    assert!(filled_at(&plain, (5.0, 5.0)), "the pour fills the barcode's place without the barcode");
    let b = board(true);
    let cut = fill_of(&b);
    // The centre of the first dark module of the symbol is copper of the barcode: no fill there.
    let layout = b.barcodes.iter().next().unwrap().layout_in(&b, None).expect("barcode layout");
    let cell = &layout.cells[0];
    let c = ((cell[0].x + cell[2].x) as f64 / 2.0 / MM as f64, (cell[0].y + cell[2].y) as f64 / 2.0 / MM as f64);
    assert!(!filled_at(&cut, c), "no fill over a dark module at {c:?}");
    assert!(filled_at(&cut, (15.0, 15.0)), "the rest of the pour stays filled");
}
