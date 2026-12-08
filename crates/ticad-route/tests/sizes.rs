//! Net class and rule-resolved routing sizes, width override (REQ_RTE_017),
//! and rule-permitted via size selection (REQ_RTE_018).

use std::sync::Arc;
use ticad_geom::CopperIndex;
use ticad_model::defaults::ViaSize;
use ticad_model::*;
use ticad_route::sizes::{
    is_via_permitted, permitted_track_widths, permitted_via_sizes, resolve_sizes, step_track_width,
    step_via_size, validate_track_width,
};
use ticad_route::{Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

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
    {
        let r = Arc::make_mut(&mut b.rules);
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.clearance = 200_000;
        r.min_clearance = 100_000;
        r.via_size = 800_000;
        r.via_drill = 400_000;
        r.min_via_diameter = 400_000;
        r.min_through_hole = 200_000;
        r.min_annular_ring = 100_000;
        r.netclasses_mut().clear();
    }
    b
}

#[test]
fn width_clearance_via_size_and_pair_values_come_from_netclass_and_rules() {
    let mut b = base_board();
    let hs = b.intern_net("USB_D+");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.netclasses_mut().push(NetClass {
            name: "USB".into(),
            clearance: Some(180_000),
            track_width: Some(220_000),
            via_diameter: Some(700_000),
            via_drill: Some(350_000),
            diff_pair_gap: Some(150_000),
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: Some(200_000),
            diff_pair_via_gap: Some(300_000),
            priority: Some(1),
            patterns: vec!["USB_*".into()],
        });
    }
    // Add an area-scoped rule that overrides clearance and track width inside "BGA".
    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "BGA".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(0, 0),
            Point::new(20 * MM, 0),
            Point::new(20 * MM, 20 * MM),
            Point::new(0, 20 * MM),
        ]],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout::default()),
        pad_connection: ZoneConnection::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "area-bga".into(),
    });
    b.custom_rules = concat!(
        "(rule bga_w (condition \"A.insideArea('BGA')\") (constraint track_width (min 0.12mm) (opt 0.16mm) (max 0.2mm)))\n",
        "(rule bga_c (condition \"A.insideArea('BGA')\") (constraint clearance (min 0.25mm)))\n",
        "(rule dp_g (condition \"A.NetClass == 'USB'\") (constraint diff_pair_gap (opt 0.17mm)))\n",
    )
    .to_owned();

    let idx = CopperIndex::build(&b);

    // Outside the BGA area: values come from the USB netclass + dp_g rule.
    let r_out = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::new(50 * MM, 50 * MM),
            layer: LayerId::F_CU,
            net: Some("USB_D+"),
        },
        None,
        None,
    )
    .unwrap();
    assert_eq!(r_out.net, hs);
    assert_eq!(r_out.width, 220_000);
    assert_eq!(r_out.clearance, 180_000);
    assert_eq!((r_out.via_size, r_out.via_drill), (700_000, 350_000));
    assert_eq!(r_out.diff_pair_width, Some(200_000));
    assert_eq!(r_out.diff_pair_gap, Some(170_000));
    assert_eq!(r_out.diff_pair_via_gap, Some(300_000));

    // Inside the BGA area at the head: area rules override width and clearance.
    let r_in = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::new(10 * MM, 10 * MM),
            layer: LayerId::F_CU,
            net: Some("USB_D+"),
        },
        None,
        None,
    )
    .unwrap();
    assert_eq!(r_in.width, 160_000);
    assert_eq!(r_in.clearance, 250_000);
    assert_eq!(r_in.diff_pair_width, Some(200_000));
    assert_eq!(r_in.diff_pair_gap, Some(170_000));

    let direct = resolve_sizes(&b, hs, LayerId::F_CU, Point::new(10 * MM, 10 * MM));
    assert_eq!(direct.track_width, 160_000);
    assert_eq!(direct.track_width_limits, (Some(120_000), Some(200_000)));
}

// req: REQ_RTE_017
#[test]
fn req_rte_017_width_overridden_from_list_and_by_typed_value() {
    let mut b = base_board();
    b.intern_net("SIG");
    b.sizes.track_widths = vec![120_000, 200_000, 300_000, 500_000];
    b.custom_rules = "(rule w (constraint track_width (min 0.15mm) (opt 0.25mm) (max 0.4mm)))".into();

    let _idx = CopperIndex::build(&b);
    let mut r = Route::begin_on(
        Arc::new(ticad_core::Snapshot::new(0, Arc::new(b.clone()))),
        Start::Point {
            at: Point::new(0, 0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
        RouteSettings {
            predefined_sizes: b.sizes.clone(),
            ..RouteSettings::default()
        },
    )
    .unwrap();
    assert_eq!(r.width, 250_000);

    // Permitted predefined list excludes 0.12 and 0.50 because they are outside 0.15..0.40.
    let resolved = r.resolved_sizes(&b);
    let list = permitted_track_widths(&b, resolved.track_width_limits);
    assert_eq!(list, vec![200_000, 300_000]);

    // Step next from 0.25 -> 0.30, then previous -> 0.20.
    let next_w = step_track_width(&list, r.width, true).unwrap();
    assert_eq!(r.set_width(&b, next_w).unwrap(), 300_000);
    let prev_w = step_track_width(&list, r.width, false).unwrap();
    assert_eq!(r.set_width(&b, prev_w).unwrap(), 200_000);

    // Typed value within range succeeds.
    assert_eq!(r.set_width(&b, 350_000).unwrap(), 350_000);
    assert_eq!(r.width, 350_000);

    // Typed value outside range is refused with the range in the error message.
    let err = r.set_width(&b, 450_000).unwrap_err();
    assert!(
        err.0.contains("0.15") && err.0.contains("0.4"),
        "expected range in error, got: {}",
        err.0
    );
    assert_eq!(r.width, 350_000);

    // Validation helper also rejects out-of-range values with the range.
    let v_err = validate_track_width(&b, resolved.track_width_limits, 120_000).unwrap_err();
    assert!(v_err.contains("0.15") && v_err.contains("0.4"), "{v_err}");

    // Reverting to rule restores the rule-resolved preferred width.
    assert_eq!(r.use_rule_width(&b), 250_000);
    assert_eq!(r.width, 250_000);
}

// req: REQ_RTE_018
#[test]
fn req_rte_018_only_rule_permitted_via_sizes_offered() {
    let mut b = base_board();
    let net = b.intern_net("PWR");
    b.sizes.via_sizes = vec![
        ViaSize {
            diameter: 450_000,
            drill: 250_000,
        }, // diameter below rule min 0.6mm
        ViaSize {
            diameter: 600_000,
            drill: 450_000,
        }, // annular ring (0.075mm) below min_annular_ring (0.1mm)
        ViaSize {
            diameter: 700_000,
            drill: 300_000,
        }, // permitted
        ViaSize {
            diameter: 900_000,
            drill: 450_000,
        }, // permitted
        ViaSize {
            diameter: 1_200_000,
            drill: 600_000,
        }, // diameter above rule max 1.0mm
    ];
    b.custom_rules = concat!(
        "(rule vd (constraint via_diameter (min 0.6mm) (opt 0.8mm) (max 1.0mm)))\n",
        "(rule hd (constraint hole_size (min 0.25mm) (opt 0.4mm) (max 0.5mm)))\n",
    )
    .to_owned();

    let resolved = resolve_sizes(&b, net, LayerId::F_CU, Point::new(0, 0));
    let offered = permitted_via_sizes(&b, &resolved);
    assert_eq!(
        offered,
        vec![
            ViaSize {
                diameter: 700_000,
                drill: 300_000
            },
            ViaSize {
                diameter: 900_000,
                drill: 450_000
            },
        ]
    );

    // Unpermitted sizes are rejected.
    assert!(is_via_permitted(
        &b,
        &resolved,
        ViaSize {
            diameter: 450_000,
            drill: 250_000
        }
    )
    .is_err());
    assert!(is_via_permitted(
        &b,
        &resolved,
        ViaSize {
            diameter: 600_000,
            drill: 450_000
        }
    )
    .is_err());

    let idx = CopperIndex::build(&b);
    let mut r = Route::begin(
        &b,
        &idx,
        Start::Point {
            at: Point::new(0, 0),
            layer: LayerId::F_CU,
            net: Some("PWR"),
        },
        None,
        None,
    )
    .unwrap();
    assert_eq!((r.via_size, r.via_drill), (800_000, 400_000));

    // Stepping next/previous only moves through permitted sizes.
    let next_v = step_via_size(&offered, ViaSize { diameter: r.via_size, drill: r.via_drill }, true).unwrap();
    assert_eq!(
        next_v,
        ViaSize {
            diameter: 900_000,
            drill: 450_000
        }
    );
    assert_eq!(
        r.set_via_size(&b, next_v.diameter, next_v.drill).unwrap(),
        (900_000, 450_000)
    );
    let prev_v = step_via_size(&offered, ViaSize { diameter: r.via_size, drill: r.via_drill }, false).unwrap();
    assert_eq!(
        prev_v,
        ViaSize {
            diameter: 700_000,
            drill: 300_000
        }
    );
    assert!(r.set_via_size(&b, 450_000, 250_000).is_err());
}

#[test]
fn clearance_rule_min_below_board_default_overrides_default_opt() {
    let mut b = base_board();
    let sig = b.intern_net("SIG");
    // Board default clearance is 0.20mm (which Resolver::default_value sets as both min and opt).
    // A custom rule setting only (min 0.12mm) must lower resolved clearance to 0.12mm rather than
    // staying at the board default opt of 0.20mm.
    b.custom_rules = "(rule tight (constraint clearance (min 0.12mm)))".into();

    let resolved = resolve_sizes(&b, sig, LayerId::F_CU, Point::new(0, 0));
    assert_eq!(resolved.clearance, 120_000);
}
