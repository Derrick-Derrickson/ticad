//! T1.086: pad-to-die length added to the net length used by a matched-group check.

use ticad_model::board::{Attrs, Board, Footprint, Pad, PadKind, PadShape};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, Reference};
use ticad_model::{NetId, Nm, Point, UnusedLayers};
use ticad_rules::groups::within_tolerance;

fn at(x: i64, y: i64) -> Point {
    Point { x: x * 1_000_000, y: y * 1_000_000 }
}

fn pad(number: &str, net: NetId, pad_to_die: Option<Nm>) -> Pad {
    Pad {
        mask_paste: Default::default(),
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: at(0, 0),
        angle: 0.0,
        size: (800_000, 600_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
        clearance: None,
        mask_margin: None,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{number}"),
    }
}

/// Board with nets A and B, a footprint U1 whose pad 1 is on A (with the given pad-to-die length)
/// and pad 2 on B, and a length-matched group BUS of A and B: longest reference, 0.1 mm tolerance.
fn board(pad_to_die_a: Option<Nm>) -> (Board, NetId, NetId) {
    let mut b = Board::new();
    let a = b.intern_net("A");
    let c = b.intern_net("B");
    b.footprints.push(Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        zones: vec![],
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: "U1".into(),
        value: "chip".into(),
        pos: at(10, 10),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad("1", a, pad_to_die_a), pad("2", c, None)],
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
    b.net_groups.groups.push(NetGroup { name: "BUS".into(), members: vec![Member::Net("A".into()), Member::Net("B".into())] });
    b.net_groups.matched.push(MatchedGroup { group: "BUS".into(), measure: Measure::Length, reference: Reference::Longest, tolerance: 100_000 });
    (b, a, c)
}

/// Member lengths of BUS: routed length of each net plus the net's pad-to-die length.
/// Routed: A 9.95 mm, B 10.00 mm.
fn member_lengths(b: &Board, a: NetId, c: NetId) -> Vec<i64> {
    vec![9_950_000 + b.net_pad_to_die(a), 10_000_000 + b.net_pad_to_die(c)]
}

#[test]
fn pad_to_die_length_added_to_net_length() {
    // Without pad-to-die both members are within 0.1 mm of the longest (B, 10.00 mm): A is 50 um
    // short.
    let (b0, a0, c0) = board(None);
    assert_eq!(within_tolerance(&b0.net_groups.matched[0], &member_lengths(&b0, a0, c0)), vec![true, true]);

    // With 1.5 mm of pad-to-die on A, A's length becomes 11.45 mm and it is the longest. B is now
    // 1.45 mm short of it and fails; A passes against its own reference.
    let (b1, a1, c1) = board(Some(1_500_000));
    assert_eq!(b1.net_pad_to_die(a1), 1_500_000);
    assert_eq!(b1.net_pad_to_die(c1), 0);
    assert_eq!(within_tolerance(&b1.net_groups.matched[0], &member_lengths(&b1, a1, c1)), vec![true, false]);
}
