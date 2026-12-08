//! Barcodes survive a save and load with every field (REQ_BRD_232, REQ_LIB_050). The items
//! property is written into a bare board node and read back; no file is touched.

use ticad_model::annot::{Barcode, BarcodeKind, QrEcc};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::items;
use ticad_model::layer::LayerId;
use ticad_model::units::Point;

fn footprint(uuid: &str, barcodes: Vec<Barcode>) -> Footprint {
    Footprint {
        barcodes,
        overrides: Default::default(),
        mask_paste: Default::default(),
        lib_id: "Module:Label".into(),
        reference: "U7".into(),
        value: String::new(),
        pos: Point::mm(10.0, 20.0),
        angle: 90.0,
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
        uuid: uuid.into(),
    }
}

fn full_qr(uuid: &str, layer: LayerId) -> Barcode {
    Barcode {
        uuid: uuid.into(),
        kind: BarcodeKind::QrCode,
        content: "REV ${REVISION} ${REFERENCE}".into(),
        at: Point::new(1_250_000, -2_000_000),
        angle: 33.5,
        layer,
        module: 300_000,
        height: 4_000_000,
        quiet: 1_000_000,
        ecc: QrEcc::H,
        inverted: true,
    }
}

// req: REQ_BRD_232
#[test]
fn req_brd_232_board_barcodes_keep_every_field_on_round_trip() {
    let mut b = Board::default();
    b.barcodes.push(full_qr("b-cu", LayerId::F_CU));
    b.barcodes.push(Barcode {
        uuid: "b-lin".into(),
        kind: BarcodeKind::Code128,
        content: "${REVISION}".into(),
        layer: LayerId::B_SILKS,
        ..Default::default()
    });
    let mut root = ticad_sexpr::parse("(kicad_pcb)").expect("bare board node");
    items::write(&b, &mut root).expect("write items");
    assert!(items::changed(&b, &Board::default()));

    let mut back = Board::default();
    items::read(&mut back, &root);
    assert_eq!(back.barcodes, b.barcodes, "every barcode field comes back");
    assert_eq!(back.barcodes[0].layer, LayerId::F_CU, "a QR code on F.Cu stays on copper");
    assert!(!items::changed(&b, &back));
}

// req: REQ_LIB_050
#[test]
fn req_lib_050_footprint_barcodes_round_trip_with_their_footprint() {
    let mut b = Board::default();
    b.footprints.push(footprint("fp-u7", vec![full_qr("b-fp", LayerId::F_SILKS)]));
    b.footprints.push(footprint("fp-u8", vec![]));
    let mut root = ticad_sexpr::parse("(kicad_pcb)").expect("bare board node");
    items::write(&b, &mut root).expect("write items");

    // The footprints come back as the file reader makes them: no barcodes yet.
    let mut back = Board::default();
    back.footprints.push(footprint("fp-u7", vec![]));
    back.footprints.push(footprint("fp-u8", vec![]));
    items::read(&mut back, &root);
    assert_eq!(back.footprints[0].barcodes, b.footprints[0].barcodes);
    assert!(back.footprints[1].barcodes.is_empty());
    assert!(back.barcodes.is_empty(), "a footprint barcode is not a board barcode");
}
