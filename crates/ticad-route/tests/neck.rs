//! Automatic neck-down through narrow gaps (REQ_RTE_033).

use std::sync::Arc;
use ticad_core::Op;
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{Outcome, Route, Start};

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    for id in [LayerId::F_MASK, LayerId::B_MASK, LayerId::F_PASTE, LayerId::B_PASTE] {
        b.layers.push(LayerDef {
            id,
            kind: "user".into(),
            user_name: None,
            function: None,
        });
    }
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(-10.0, -10.0),
            b: Point::mm(40.0, 10.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    {
        let r = Arc::make_mut(&mut b.rules);
        r.track_width = 400_000;
        r.min_track_width = 200_000;
        r.clearance = 150_000;
        r.min_clearance = 150_000;
        r.via_size = 800_000;
        r.via_drill = 400_000;
        r.min_via_diameter = 400_000;
        r.min_through_hole = 200_000;
        r.min_annular_ring = 100_000;
        r.netclasses_mut().clear();
    }
    b
}

fn make_smd_pad(num: &str, pos: Point, net: NetId, dia_nm: Nm) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (dia_nm, dia_nm),
        drill: None,
        layers: {
            let mut s = LayerSet::single(LayerId::F_CU);
            s.insert(LayerId::F_MASK);
            s.insert(LayerId::F_PASTE);
            s
        },
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{num}-{}-{}", pos.x, pos.y),
    }
}

fn add_pad_pair(b: &mut Board, ref_name: &str, net: NetId, x_mm: f64, half_y_mm: f64, dia_nm: Nm) {
    let fp = Footprint {
        lib_id: "Test:OBS".into(),
        reference: ref_name.into(),
        value: "OBS".into(),
        pos: Point::mm(x_mm, 0.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            make_smd_pad("1", Point::mm(x_mm, half_y_mm), net, dia_nm),
            make_smd_pad("2", Point::mm(x_mm, -half_y_mm), net, dia_nm),
        ],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: format!("fp-{ref_name}"),
    };
    b.footprints.push(fp);
}

fn commit_and_drc(mut b: Board, ops: Vec<Op>) -> Vec<ticad_drc::Violation> {
    for op in ops {
        ticad_core::ops::apply(&mut b, op).expect("commit route op");
    }
    let idx = CopperIndex::build(&b);
    ticad_drc::run(
        &b,
        &idx,
        &DrcOptions {
            region: None,
            skip_unconnected: true,
            ..Default::default()
        },
    )
}

// req: REQ_RTE_033
#[test]
fn req_rte_033_track_narrows_to_rule_minimum_through_gap_and_widens_after() {
    let mut b = base_board();
    let gnd = b.intern_net("GND");
    let _sig = b.intern_net("SIG");
    // Pads at y = +-0.60mm with dia = 0.60mm -> edge-to-edge gap = 0.60mm.
    // With 0.15mm clearance on both sides: max track width = 0.30mm.
    // Preferred 0.40mm is blocked; rule minimum 0.20mm passes.
    add_pad_pair(&mut b, "U1", gnd, 10.0, 0.60, 600_000);
    let idx = CopperIndex::build(&b);

    // With neck_down disabled, the step is rejected.
    let mut r_off = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::mm(2.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    r_off.settings.neck_down = false;
    assert!(
        matches!(r_off.to(&b, &idx, Point::mm(18.0, 0.0)), Outcome::Rejected { .. }),
        "expected rejection when neck_down is off"
    );

    // With neck_down enabled (default), the track narrows for the blocked stretch only and widens after.
    let mut r = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::mm(2.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    assert!(r.settings.neck_down);
    let out = r.to(&b, &idx, Point::mm(18.0, 0.0));
    assert!(matches!(out, Outcome::Accepted { .. }), "expected neck-down acceptance, got {out:?}");
    assert_eq!(r.head, Point::mm(18.0, 0.0));
    assert_eq!(r.width, 400_000, "route width must remain preferred width");

    assert_eq!(r.tracks.len(), 3, "expected pre-gap, necked, and post-gap segments: {:?}", r.tracks);
    assert_eq!(r.tracks[0].width, 400_000);
    assert_eq!(r.tracks[1].width, 200_000);
    assert_eq!(r.tracks[2].width, 400_000);
    assert_eq!(r.tracks[0].endpoints().0, Point::mm(2.0, 0.0));
    assert_eq!(r.tracks[0].endpoints().1, r.tracks[1].endpoints().0);
    assert_eq!(r.tracks[1].endpoints().1, r.tracks[2].endpoints().0);
    assert_eq!(r.tracks[2].endpoints().1, Point::mm(18.0, 0.0));

    // Following step outside the gap uses the preferred width.
    let out2 = r.to(&b, &idx, Point::mm(22.0, 0.0));
    assert!(matches!(out2, Outcome::Accepted { .. }));
    assert_eq!(r.tracks.last().unwrap().width, 400_000);

    let viols = commit_and_drc(b, r.commit_ops());
    assert!(viols.is_empty(), "expected 0 DRC violations, got {viols:?}");
}

#[test]
fn neck_not_used_when_gap_passes_at_preferred_width() {
    let mut b = base_board();
    let gnd = b.intern_net("GND");
    let _sig = b.intern_net("SIG");
    // Pads at y = +-0.85mm with dia = 0.60mm -> edge-to-edge gap = 1.10mm.
    // Preferred 0.40mm + 2 * 0.15mm = 0.70mm <= 1.10mm -> passes without neck-down.
    add_pad_pair(&mut b, "U1", gnd, 10.0, 0.85, 600_000);
    let idx = CopperIndex::build(&b);

    let mut r = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::mm(2.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    let out = r.to(&b, &idx, Point::mm(18.0, 0.0));
    assert!(matches!(out, Outcome::Accepted { .. }));
    assert_eq!(r.tracks.len(), 1);
    assert_eq!(r.tracks[0].width, 400_000);

    let viols = commit_and_drc(b, r.commit_ops());
    assert!(viols.is_empty(), "expected 0 DRC violations, got {viols:?}");
}

#[test]
fn neck_respects_maximum_neck_length_rule() {
    let mut b = base_board();
    let gnd = b.intern_net("GND");
    let _sig = b.intern_net("SIG");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.track_width = 400_000;
        r.min_track_width = 250_000;
    }
    b.custom_rules = concat!(
        "(rule neck_w (constraint neck_width (min 0.15mm)))\n",
        "(rule neck_l (constraint neck_length (max 2.0mm)))\n",
    )
    .to_owned();

    // Pads at y = +-0.56mm with dia = 0.60mm -> edge-to-edge = 0.52mm.
    // 0.25mm + 0.30mm = 0.55mm > 0.52mm (blocked); 0.15mm + 0.30mm = 0.45mm <= 0.52mm (passes).
    // Short gap at x = 8.0mm: blocked stretch < 2.0mm -> accepted.
    add_pad_pair(&mut b, "U1", gnd, 8.0, 0.56, 600_000);
    let idx = CopperIndex::build(&b);

    let mut r = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::mm(2.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    let ok = r.to(&b, &idx, Point::mm(12.0, 0.0));
    assert!(matches!(ok, Outcome::Accepted { .. }), "short neck should pass: {ok:?}");
    assert!(r.tracks.iter().any(|t| t.width == 150_000));
    let viols = commit_and_drc(b.clone(), r.commit_ops());
    assert!(viols.is_empty(), "expected 0 DRC violations, got {viols:?}");

    // Long corridor > 2.0mm from x = 15mm to x = 19mm -> must be rejected.
    for (i, x) in [15.0, 16.0, 17.0, 18.0, 19.0].iter().enumerate() {
        add_pad_pair(&mut b, &format!("U{}", i + 2), gnd, *x, 0.56, 600_000);
    }
    let idx2 = CopperIndex::build(&b);
    let mut r2 = Route::begin(
        &b,
        &idx2,
        Start::Point {
            at: Point::mm(13.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    let rej = r2.to(&b, &idx2, Point::mm(22.0, 0.0));
    assert!(
        matches!(rej, Outcome::Rejected { .. }),
        "neck longer than max neck_length (2.0mm) must be rejected, got {rej:?}"
    );
}

#[test]
fn step_to_and_preview_to_support_neck_down() {
    let mut b = base_board();
    let gnd = b.intern_net("GND");
    let _sig = b.intern_net("SIG");
    add_pad_pair(&mut b, "U1", gnd, 10.0, 0.60, 600_000);
    let idx = CopperIndex::build(&b);

    let mut r = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::mm(2.0, 0.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();
    let preview = r.preview_to(&b, &idx, Point::mm(18.0, 0.0)).expect("preview should succeed");
    assert_eq!(preview.len(), 3);
    assert_eq!(preview[0].width, 400_000);
    assert_eq!(preview[1].width, 200_000);
    assert_eq!(preview[2].width, 400_000);

    let out = r.step_to(&b, &idx, Point::mm(18.0, 0.0));
    assert!(matches!(out, Outcome::Accepted { .. }));
    assert_eq!(r.tracks.len(), 3);
    let viols = commit_and_drc(b, r.commit_ops());
    assert!(viols.is_empty(), "expected 0 DRC violations, got {viols:?}");
}
