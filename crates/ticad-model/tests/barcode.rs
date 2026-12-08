//! Barcode and QR-code acceptance tests (REQ_BRD_232, REQ_LIB_050, REQ_OUT_126). The decoder is
//! a test-only dependency: the layout polygons are rasterised here and decoded back to text.

use ticad_model::annot::encode::{encode, EncodeError};
use ticad_model::annot::{Barcode, BarcodeError, BarcodeKind, BarcodeLayout, QrEcc};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};

const MODULE: Nm = 250_000;
const QUIET: Nm = 2_500_000;
/// Pixels per module in the test raster.
const PX_PER_MODULE: Nm = 5;

fn barcode(kind: BarcodeKind, content: &str, layer: LayerId) -> Barcode {
    Barcode {
        uuid: "b".into(),
        kind,
        content: content.into(),
        layer,
        ..Default::default()
    }
}

fn layout_of(b: &Barcode, board: &Board) -> BarcodeLayout {
    let text = b.resolved_content(board, None);
    b.layout(&text, Point::ZERO, 0.0).expect("layout of a valid barcode")
}

/// Rasterises the dark polygons (even-odd over all rings) into a luma image with a white quiet
/// zone, one pixel per `PX_PER_MODULE` of a module.
fn render(l: &BarcodeLayout) -> (Vec<u8>, u32, u32) {
    let pts = || l.polygons.iter().flatten();
    let minx = pts().map(|p| p.x).min().unwrap() - QUIET;
    let miny = pts().map(|p| p.y).min().unwrap() - QUIET;
    let maxx = pts().map(|p| p.x).max().unwrap() + QUIET;
    let maxy = pts().map(|p| p.y).max().unwrap() + QUIET;
    let px = MODULE / PX_PER_MODULE;
    let w = ((maxx - minx) / px) as usize + 1;
    let h = ((maxy - miny) / px) as usize + 1;
    let mut luma = vec![255u8; w * h];
    for j in 0..h {
        let y = (miny + j as Nm * px + px / 2) as f64;
        let mut xs: Vec<f64> = Vec::new();
        for ring in &l.polygons {
            for k in 0..ring.len() {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                let (ay, by) = (a.y as f64, b.y as f64);
                if (ay <= y && y < by) || (by <= y && y < ay) {
                    xs.push(a.x as f64 + (y - ay) * (b.x - a.x) as f64 / (by - ay));
                }
            }
        }
        xs.sort_by(|p, q| p.partial_cmp(q).unwrap());
        for pair in xs.chunks(2) {
            let [x0, x1] = [pair[0], pair[1]];
            for i in 0..w {
                let x = (minx + i as Nm * px + px / 2) as f64;
                if x >= x0 && x < x1 {
                    luma[j * w + i] = 0;
                }
            }
        }
    }
    (luma, w as u32, h as u32)
}

fn decode(kind: BarcodeKind, l: &BarcodeLayout) -> String {
    let format = match kind {
        BarcodeKind::Code39 => rxing::BarcodeFormat::CODE_39,
        BarcodeKind::Code128 => rxing::BarcodeFormat::CODE_128,
        BarcodeKind::DataMatrix => rxing::BarcodeFormat::DATA_MATRIX,
        BarcodeKind::QrCode => rxing::BarcodeFormat::QR_CODE,
    };
    let (luma, w, h) = render(l);
    // detect_in_luma passes width and height swapped on to the hinted reader, so the hinted
    // entry point is called directly with the real size.
    rxing::helpers::detect_in_luma_with_hints(luma, w, h, Some(format), &mut Default::default())
        .unwrap_or_else(|e| panic!("{kind:?} {w}x{h}: {e:?}"))
        .getText()
        .to_string()
}

// req: REQ_BRD_232
#[test]
fn req_brd_232_barcode_on_silkscreen_and_copper() {
    let board = Board::default();
    for layer in [LayerId::F_SILKS, LayerId::B_SILKS, LayerId::F_CU, LayerId::B_CU] {
        let b = barcode(BarcodeKind::QrCode, "SN-1", layer);
        assert_eq!(b.check(), Ok(()));
        let l = layout_of(&b, &board);
        assert_eq!(l.layer, layer);
        assert!(!l.polygons.is_empty(), "dark geometry on {layer:?}");
        assert_eq!(decode(BarcodeKind::QrCode, &l), "SN-1", "decodes on {layer:?}");
    }
    // Copper barcodes are in the copper index (DRC and fills, see the ticad-drc and ticad-zone
    // tests of T1.159); here only the layer of the geometry is checked.
    assert!(layout_of(&barcode(BarcodeKind::QrCode, "SN-1", LayerId::F_CU), &board).is_copper());
    assert!(!layout_of(&barcode(BarcodeKind::QrCode, "SN-1", LayerId::F_SILKS), &board).is_copper());
    let mask = barcode(BarcodeKind::QrCode, "SN-1", LayerId::F_MASK);
    assert_eq!(mask.check(), Err(BarcodeError::Layer(LayerId::F_MASK)));
}

// req: REQ_LIB_050
#[test]
fn req_lib_050_barcode_content_from_text_variables() {
    let mut board = Board::default();
    board.vars.revision = "A".into();
    let b = barcode(BarcodeKind::QrCode, "REV ${REVISION}", LayerId::F_SILKS);
    assert_eq!(b.resolved_content(&board, None), "REV A");
    let before = layout_of(&b, &board);
    // The stored content keeps the reference; a new revision changes the drawn symbol.
    board.vars.revision = "B".into();
    assert_eq!(b.content, "REV ${REVISION}");
    assert_eq!(b.resolved_content(&board, None), "REV B");
    let after = layout_of(&b, &board);
    assert_ne!(before.polygons, after.polygons);
}

// req: REQ_OUT_126
#[test]
fn req_out_126_fixed_text_or_variable_content() {
    let mut board = Board::default();
    board.vars.revision = "B".into();
    for kind in [
        BarcodeKind::Code39,
        BarcodeKind::Code128,
        BarcodeKind::DataMatrix,
        BarcodeKind::QrCode,
    ] {
        let fixed = barcode(kind, "TICAD-0042", LayerId::F_SILKS);
        let l = layout_of(&fixed, &board);
        assert_eq!(decode(kind, &l), "TICAD-0042", "fixed text, {}", kind.name());

        let var = barcode(kind, "${REVISION}-0042", LayerId::F_SILKS);
        let l = layout_of(&var, &board);
        assert_eq!(decode(kind, &l), "B-0042", "variable content, {}", kind.name());
    }
}

fn footprint_at(reference: &str, pos: Point, angle: f64, barcodes: Vec<Barcode>) -> Footprint {
    Footprint {
        barcodes,
        overrides: Default::default(),
        mask_paste: Default::default(),
        lib_id: "Module:Label".into(),
        reference: reference.into(),
        value: String::new(),
        pos,
        angle,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![],
        graphics: vec![],
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    }
}

// req: REQ_LIB_050
#[test]
fn req_lib_050_footprint_barcode_follows_footprint_and_resolves_its_variables() {
    let board = Board::default();
    let b = barcode(BarcodeKind::QrCode, "${REFERENCE}-1", LayerId::F_SILKS);
    let mut fp = footprint_at("U7", Point::mm(10.0, 20.0), 90.0, vec![b.clone()]);
    let l = b.layout_in(&board, Some(&fp)).expect("footprint barcode");
    assert_eq!(decode(BarcodeKind::QrCode, &l), "U7-1", "${{REFERENCE}} is the footprint's");
    // Moving the footprint moves every point of the symbol by the same offset.
    fp.pos = Point::mm(11.0, 20.0);
    let moved = b.layout_in(&board, Some(&fp)).expect("moved footprint barcode");
    assert_eq!(moved.polygons.len(), l.polygons.len());
    for (ra, rb) in l.polygons.iter().zip(&moved.polygons) {
        for (pa, pb) in ra.iter().zip(rb) {
            assert_eq!((pb.x - pa.x, pb.y - pa.y), (1_000_000, 0));
        }
    }
    // A rotated footprint turns the symbol: its geometry differs from the unrotated one.
    fp.pos = Point::mm(10.0, 20.0);
    fp.angle = 0.0;
    let upright = b.layout_in(&board, Some(&fp)).expect("upright footprint barcode");
    assert_ne!(upright.polygons, l.polygons);
    // The board-level layout of the same barcode is the footprint layout moved back to the origin.
    let board_level = b.layout("U7-1", Point::ZERO, 0.0).expect("board barcode with the same text");
    let shifted: Vec<Vec<Point>> = board_level
        .polygons
        .iter()
        .map(|r| r.iter().map(|p| Point::new(p.x + 10_000_000, p.y + 20_000_000)).collect())
        .collect();
    assert_eq!(shifted, upright.polygons);
}

// req: REQ_OUT_126
#[test]
fn req_out_126_qr_error_correction_levels_decode_and_grow() {
    let board = Board::default();
    let text = "abcdefghijklmnopqrstuvwxyz0123456789ABCD";
    let mut last_cols = 0;
    for ecc in [QrEcc::L, QrEcc::M, QrEcc::Q, QrEcc::H] {
        let b = Barcode { ecc, ..barcode(BarcodeKind::QrCode, text, LayerId::F_SILKS) };
        let l = layout_of(&b, &board);
        assert_eq!(decode(BarcodeKind::QrCode, &l), text, "ecc {ecc:?}");
        let cols = encode(BarcodeKind::QrCode, text, ecc).expect("qr").cols;
        assert!(cols >= last_cols, "a higher level never gives a smaller symbol");
        last_cols = cols;
    }
    assert!(encode(BarcodeKind::QrCode, text, QrEcc::L).unwrap().cols < encode(BarcodeKind::QrCode, text, QrEcc::H).unwrap().cols);
}

// req: REQ_OUT_126
#[test]
fn req_out_126_inverted_qr_is_quiet_square_less_dark_modules() {
    let board = Board::default();
    let text = "INV-1";
    let plain = barcode(BarcodeKind::QrCode, text, LayerId::F_SILKS);
    let inv = Barcode { inverted: true, ..plain.clone() };
    let cols = encode(BarcodeKind::QrCode, text, QrEcc::M).unwrap().cols as Nm;
    let side = cols * MODULE + 2 * QUIET;
    let l = layout_of(&inv, &board);
    let bbox = |r: &Vec<Point>| {
        let xs = r.iter().map(|p| p.x);
        let ys = r.iter().map(|p| p.y);
        (xs.clone().max().unwrap() - xs.min().unwrap(), ys.clone().max().unwrap() - ys.min().unwrap())
    };
    // The outer ring is the whole quiet-zone square; the dark modules are holes in it.
    assert!(l.polygons.iter().any(|r| bbox(r) == (side, side)), "outer square of {side} nm");
    assert!(l.polygons.len() > 1, "dark modules are cut out as holes");
    // The plain symbol has no square outline.
    let p = layout_of(&plain, &board);
    assert!(!p.polygons.iter().any(|r| bbox(r) == (side, side)));
}

// req: REQ_OUT_126
#[test]
fn req_out_126_encode_errors_name_the_character() {
    assert_eq!(encode(BarcodeKind::Code39, "", QrEcc::M).err(), Some(EncodeError::Empty));
    assert_eq!(encode(BarcodeKind::Code39, "AB#C", QrEcc::M).err(), Some(EncodeError::Charset('#')));
    assert_eq!(encode(BarcodeKind::Code128, "a\u{e9}b", QrEcc::M).err(), Some(EncodeError::Charset('\u{e9}')));
    assert_eq!(encode(BarcodeKind::Code128, "ab\u{7f}", QrEcc::M).err(), Some(EncodeError::Charset('\u{7f}')));
    assert!(encode(BarcodeKind::Code128, "ok 123", QrEcc::M).is_ok());
}

/// Twice the signed area of a closed ring (shoelace formula), exact.
fn twice_area(r: &[Point]) -> i128 {
    (0..r.len())
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
        })
        .sum()
}

/// Even-odd containment of `p` in the closed rings (holes are rings too). Exact integer test.
fn inside(rings: &[Vec<Point>], p: Point) -> bool {
    let mut inside = false;
    for r in rings {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if (a.y > p.y) == (b.y > p.y) {
                continue;
            }
            // The edge crosses the horizontal line through p; is the crossing to the right of p?
            let d = (b.y - a.y) as i128;
            let lhs = (p.x - a.x) as i128 * d;
            let rhs = (p.y - a.y) as i128 * (b.x - a.x) as i128;
            let right = if d > 0 { lhs < rhs } else { lhs > rhs };
            if right {
                inside = !inside;
            }
        }
    }
    inside
}

/// The cells and the polygons of a layout describe the same dark area: equal total area, and
/// the same answer at every sample point. Samples sit on a grid of 125 um offset by half of it;
/// every edge of these symbols lies on a multiple of 125 um, so no sample lies on an edge.
fn check_cells_match_polygons(name: &str, l: &BarcodeLayout) {
    let poly_area = twice_area_total(&l.polygons).abs();
    let cell_area: i128 = l.cells.iter().map(|c| twice_area(c).abs()).sum();
    assert!(poly_area > 0, "{name}: the layout has dark area");
    assert_eq!(poly_area, cell_area, "{name}: the cells cover exactly the polygons' area");

    let all = || l.polygons.iter().chain(l.cells.iter()).flatten();
    let (x0, x1) = (all().map(|p| p.x).min().unwrap(), all().map(|p| p.x).max().unwrap());
    let (y0, y1) = (all().map(|p| p.y).min().unwrap(), all().map(|p| p.y).max().unwrap());
    const STEP: Nm = 125_000;
    let (mut dark, mut total, mut mismatch) = (0usize, 0usize, 0usize);
    let mut y = y0 + STEP / 2;
    while y <= y1 + STEP {
        let mut x = x0 + STEP / 2;
        while x <= x1 + STEP {
            let p = Point::new(x, y);
            let in_poly = inside(&l.polygons, p);
            let in_cell = l.cells.iter().any(|c| inside(std::slice::from_ref(c), p));
            total += 1;
            dark += in_poly as usize;
            if in_poly != in_cell {
                mismatch += 1;
            }
            x += STEP;
        }
        y += STEP;
    }
    assert!(dark > 0 && dark < total, "{name}: samples cover both dark and light");
    assert_eq!(mismatch, 0, "{name}: {mismatch} of {total} samples differ between cells and polygons");
}

/// Twice the signed area summed over the rings (outer rings and holes subtract).
fn twice_area_total(rings: &[Vec<Point>]) -> i128 {
    rings.iter().map(|r| twice_area(r)).sum()
}

// req: REQ_OUT_126
#[test]
fn normal_qr_cells_match_polygons() {
    let bc = barcode(BarcodeKind::QrCode, "SN-1", LayerId::F_CU);
    check_cells_match_polygons("qr", &bc.layout("SN-1", Point::ZERO, 0.0).unwrap());
}

// req: REQ_OUT_126
#[test]
fn inverted_qr_cells_match_polygons() {
    let bc = Barcode { inverted: true, ..barcode(BarcodeKind::QrCode, "SN-1", LayerId::F_CU) };
    check_cells_match_polygons("inverted qr", &bc.layout("SN-1", Point::ZERO, 0.0).unwrap());
}

// req: REQ_OUT_126
#[test]
fn linear_code128_cells_match_polygons() {
    let bc = barcode(BarcodeKind::Code128, "SN-12345", LayerId::F_CU);
    check_cells_match_polygons("code128", &bc.layout("SN-12345", Point::ZERO, 0.0).unwrap());
}
