//! REQ_RUL_008: the router takes the preferred value of a rule, DRC checks its limits.

use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{Route, Start};

const MM: i64 = 1_000_000;

fn board(rules: &str) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    std::sync::Arc::make_mut(&mut b.rules).track_width = 250_000;
    std::sync::Arc::make_mut(&mut b.rules).min_track_width = 100_000;
    std::sync::Arc::make_mut(&mut b.rules).netclasses_mut().clear();
    b.intern_net("N");
    b.custom_rules = rules.to_owned();
    b
}

fn begin(b: &Board, width: Option<Nm>) -> Result<Route, ticad_route::RouteError> {
    let idx = CopperIndex::build(b);
    Route::begin(b, &idx, Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("N") }, None, width)
}

fn width_violations(b: &mut Board, widths: &[Nm]) -> Vec<Nm> {
    let n = b.net("N").unwrap();
    b.tracks = Default::default();
    for (i, w) in widths.iter().enumerate() {
        let y = i as i64 * 5 * MM;
        b.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::new(0, y), b: Point::new(10 * MM, y) },
            width: *w,
            layer: LayerId::F_CU,
            net: n,
            locked: false,
            uuid: format!("t{i}"),
        });
    }
    ticad_drc::sizes(b).iter().filter(|v| v.kind == "track_width").map(|v| v.actual.unwrap()).collect()
}

const WIDTH: &str = "(rule w (constraint track_width (min 0.15mm) (opt 0.2mm) (max 0.3mm)))";

// req: REQ_RUL_008
#[test]
fn req_rul_008_router_uses_preferred_drc_checks_limits() {
    let mut b = board(WIDTH);
    // A new route is 0.2 wide, though the net class and board default say 0.25.
    assert_eq!(begin(&b, None).unwrap().width, 200_000);
    // 0.14 and 0.31 are violations; 0.15 and 0.3 are not.
    assert_eq!(width_violations(&mut b, &[140_000, 310_000, 150_000, 300_000]), vec![140_000, 310_000]);
    // An explicit width outside the limits is refused.
    assert!(begin(&b, Some(310_000)).is_err());
    assert_eq!(begin(&b, Some(280_000)).unwrap().width, 280_000);
}

#[test]
fn default_route_width_is_clamped_into_the_rule_limits() {
    let b = board("(rule w (constraint track_width (min 0.3mm)))");
    assert_eq!(begin(&b, None).unwrap().width, 300_000);
    let b = board("(rule w (constraint track_width (max 0.15mm)))");
    assert_eq!(begin(&b, None).unwrap().width, 150_000);
}

#[test]
fn route_via_follows_the_preferred_via_rules() {
    let b = board("(rule v (constraint via_diameter (opt 0.9mm)))\n(rule d (constraint hole_size (opt 0.5mm)))");
    let r = begin(&b, None).unwrap();
    assert_eq!((r.via_size, r.via_drill), (900_000, 500_000));
}
