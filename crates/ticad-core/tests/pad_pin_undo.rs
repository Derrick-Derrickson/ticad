//! T1.086: undo of a netlist pin change restores each pad that shares a number to its own value.
use ticad_core::ops::{apply, Op};
use ticad_model::board::{Attrs, Board, Footprint, Pad, PadKind, PadShape};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::{Point, UnusedLayers};

fn pad(uuid: &str, function: Option<&str>, pin_type: Option<&str>, x: i64) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: "A1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point { x: x * 1_000_000, y: 0 },
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net: Default::default(),
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: function.map(str::to_owned),
        pin_type: pin_type.map(str::to_owned),
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: uuid.into(),
    }
}

/// U1 with two pads numbered A1 holding different pin data (as a hand-edited file can).
fn board() -> Board {
    let mut b = Board::new();
    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        zones: vec![],
        lib_id: "L:X".into(),
        reference: "U1".into(),
        value: "x".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("p-a", Some("VCC"), Some("power_in"), 0), pad("p-b", None, Some("passive"), 2)],
        graphics: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        uuid: "fp-U1".into(),
        component_class: vec![],
        private_layers: vec![],
    });
    b
}

fn pins(b: &Board) -> Vec<(Option<String>, Option<String>)> {
    b.footprints[0].pads.iter().map(|p| (p.pin_function.clone(), p.pin_type.clone())).collect()
}

#[test]
fn undo_of_pin_change_restores_each_pad_with_the_same_number() {
    let mut b = board();
    let before = pins(&b);
    let inv = apply(&mut b, Op::SetPadPin { reference: "U1".into(), pad: "A1".into(), function: Some("GND".into()), pin_type: Some("power_out".into()) }).unwrap();
    assert_eq!(pins(&b), vec![(Some("GND".into()), Some("power_out".into())); 2]);
    apply(&mut b, inv).unwrap();
    assert_eq!(pins(&b), before);
}

#[test]
fn undo_of_pin_change_on_equal_pads_is_one_op() {
    let mut b = board();
    b.footprints[0].pads[1].pin_function = Some("VCC".into());
    b.footprints[0].pads[1].pin_type = Some("power_in".into());
    let before = pins(&b);
    let inv = apply(&mut b, Op::SetPadPin { reference: "U1".into(), pad: "A1".into(), function: None, pin_type: None }).unwrap();
    assert!(matches!(inv, Op::SetPadPin { .. }));
    apply(&mut b, inv).unwrap();
    assert_eq!(pins(&b), before);
}
