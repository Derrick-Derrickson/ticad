//! Barcode and QR-code acceptance tests (REQ_BRD_232, REQ_LIB_050, REQ_OUT_126). The decoder is
//! a test-only dependency: the layout polygons are rasterised here and decoded back to text.

use ticad_model::annot::{Barcode, BarcodeError, BarcodeKind, BarcodeLayout};
use ticad_model::board::Board;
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
        // Copper barcodes are ordinary copper geometry for clearance and fills.
        assert_eq!(l.is_copper(), layer.is_copper());
    }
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
