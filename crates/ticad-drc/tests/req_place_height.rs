//! T3.033: component height check (REQ_RUL_090).

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::place_height::ComponentHeightCheck;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::area::{HeightLimit, HeightRange};
use ticad_model::footprint::Height;
use ticad_model::read::{from_sexpr, parse_parallel};
use ticad_model::{Board, LayerId, Rect};
use ticad_rules::Severity;

const MM: i64 = 1_000_000;

/// A 20 x 20 mm height area "low" at 0..20 mm, and three components with a 2 x 2 mm courtyard:
/// U1 inside the area, U2 far outside, U3 anchored 0.5 mm outside the area's right edge so only
/// its body reaches in.
fn board() -> Board {
    let fp = |r: &str, x: f64, n: u32| {
        format!(
            "(footprint \"t:c\" (layer \"F.Cu\") (uuid \"22222222-aaaa-4bbb-8ccc-00000000000{n}\") (at {x} 10)
		(property \"Reference\" \"{r}\" (at 0 0 0) (layer \"F.SilkS\"))
		(property \"Value\" \"C\" (at 0 0 0) (layer \"F.Fab\"))
		(attr smd)
		(fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"33333333-aaaa-4bbb-8ccc-00000000000{n}\"))
		(fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"B.CrtYd\") (uuid \"44444444-aaaa-4bbb-8ccc-00000000000{n}\"))
		(pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"F.Cu\"))
	)"
        )
    };
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (38 "B.CrtYd" user) (39 "F.CrtYd" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(zone (net 0) (net_name "") (layers "F.Cu" "B.Cu") (uuid "22222222-aaaa-4bbb-8ccc-0000000000aa") (name "low") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
		(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
		(polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))
	)
	{}
	{}
	{}
)
"#,
        fp("U1", 10.0, 1),
        fp("U2", 50.0, 2),
        fp("U3", 20.5, 3)
    );
    let mut b = from_sexpr(&parse_parallel(&src).unwrap()).unwrap();
    for f in b.footprints.iter_mut() {
        f.heights.footprint = Some(Height { min: 0, max: 2 * MM });
    }
    b
}

fn limit(b: &mut Board, top: HeightRange, bottom: HeightRange) {
    let z = b.zones.iter_mut().find(|z| z.name == "low").unwrap();
    z.keepout.as_mut().unwrap().height = Some(HeightLimit { top, bottom });
}

fn max(mm: i64) -> HeightRange {
    HeightRange { min: None, max: Some(mm * MM) }
}

fn height(b: &mut Board, r: &str, mm: f64) {
    let f = b.footprints.iter_mut().find(|f| f.reference == r).unwrap();
    f.heights.footprint = Some(Height { min: 0, max: (mm * MM as f64) as i64 });
}

fn run(b: &Board, region: Option<Rect>) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    let mut v = ComponentHeightCheck.run(&Ctx::new(b, &idx, &opts), region);
    v.sort_by(|a, b| a.rule.cmp(&b.rule));
    v
}

fn texts(v: &[Violation]) -> Vec<&str> {
    v.iter().map(|v| v.rule.as_str()).collect()
}

// req: REQ_RUL_090
#[test]
fn req_rul_090_too_tall_in_height_region() {
    let mut b = board();
    // No height area, no rule: nothing to check.
    assert!(run(&b, None).is_empty());

    limit(&mut b, max(3), HeightRange::default());
    assert!(run(&b, None).is_empty(), "2 mm parts under a 3 mm limit");

    height(&mut b, "U1", 4.5);
    height(&mut b, "U2", 9.0);
    let v = run(&b, None);
    assert_eq!(texts(&v), ["U1 is too tall: 4.5 mm; height area 'low' (top side) allows at most 3 mm"]);
    assert_eq!(v[0].kind, "component_height");
    assert_eq!((v[0].actual, v[0].required), (Some(4_500_000), Some(3 * MM)));
    assert_eq!(v[0].severity, Severity::Error);
    let u1 = b.footprints.iter().find(|f| f.reference == "U1").unwrap();
    assert_eq!(v[0].item_uuids, std::slice::from_ref(&u1.uuid));

    // The body, not the anchor: U3's anchor is outside the area, its courtyard reaches in.
    height(&mut b, "U3", 4.0);
    assert_eq!(texts(&run(&b, None)), [
        "U1 is too tall: 4.5 mm; height area 'low' (top side) allows at most 3 mm",
        "U3 is too tall: 4 mm; height area 'low' (top side) allows at most 3 mm",
    ]);

    // A minimum: a part lower than it is flagged too.
    limit(&mut b, HeightRange { min: Some(MM), max: Some(5 * MM) }, HeightRange::default());
    height(&mut b, "U1", 0.5);
    assert_eq!(texts(&run(&b, None)), ["U1 is too low: 0.5 mm; height area 'low' (top side) allows 1 to 5 mm"]);

    // A height rule whose scope matches: by reference, anywhere on the board.
    b.custom_rules = "(version 1)\n(rule \"u2_short\" (severity warning) (constraint height (max 5mm)) (condition \"A.Reference == 'U2'\"))\n".into();
    let v = run(&b, None);
    assert_eq!(texts(&v), [
        "U1 is too low: 0.5 mm; height area 'low' (top side) allows 1 to 5 mm",
        "U2 is too tall: 9 mm; rule 'u2_short' allows at most 5 mm",
    ]);
    assert_eq!(v[1].severity, Severity::Warning, "the rule's severity");

    // The incremental scope is the moved component.
    let around_u2 = Rect::from_points(ticad_model::Point::mm(49.0, 9.0), ticad_model::Point::mm(51.0, 11.0));
    assert_eq!(texts(&run(&b, Some(around_u2))), ["U2 is too tall: 9 mm; rule 'u2_short' allows at most 5 mm"]);
}

// req: REQ_RUL_090
#[test]
fn req_rul_090_side_specific_limit() {
    let mut b = board();
    // 3 mm on top, 10 mm on the bottom.
    limit(&mut b, max(3), max(10));
    height(&mut b, "U1", 6.0);
    assert_eq!(texts(&run(&b, None)), ["U1 is too tall: 6 mm; height area 'low' (top side) allows at most 3 mm"]);

    // On the bottom the same part fits.
    b.footprints.iter_mut().find(|f| f.reference == "U1").unwrap().layer = LayerId::B_CU;
    assert!(run(&b, None).is_empty());

    // A bottom-only limit leaves the top free.
    limit(&mut b, HeightRange::default(), max(1));
    assert_eq!(texts(&run(&b, None)), ["U1 is too tall: 6 mm; height area 'low' (bottom side) allows at most 1 mm"]);
    b.footprints.iter_mut().find(|f| f.reference == "U1").unwrap().layer = LayerId::F_CU;
    assert!(run(&b, None).is_empty());

    // A height rule limited to one side by its layer.
    limit(&mut b, HeightRange::default(), HeightRange::default());
    b.custom_rules = "(version 1)\n(rule \"bottom_low\" (layer \"B.Cu\") (constraint height (max 2mm)))\n".into();
    assert!(run(&b, None).is_empty(), "U1 is on top");
    b.footprints.iter_mut().find(|f| f.reference == "U1").unwrap().layer = LayerId::B_CU;
    assert_eq!(texts(&run(&b, None)), ["U1 is too tall: 6 mm; rule 'bottom_low' allows at most 2 mm"]);
}

// req: REQ_RUL_090
#[test]
fn req_rul_090_unknown_height_reported_once() {
    let mut b = board();
    limit(&mut b, max(3), max(3));
    b.custom_rules = "(version 1)\n(rule \"u1_rule\" (constraint height (max 4mm)) (condition \"A.Reference == 'U1'\"))\n".into();
    for f in b.footprints.iter_mut() {
        f.heights.footprint = None;
    }
    // U1 has two limits (the area and the rule): one report. U3 stands in the area by its body.
    // U2 has no limit, so its unknown height is not reported.
    assert_eq!(texts(&run(&b, None)), [
        "U1: height unknown; limited by height area 'low' (top side), rule 'u1_rule'",
        "U3: height unknown; limited by height area 'low' (top side)",
    ]);

    // Severity ignore lifts a rule, as for every rule.
    b.custom_rules = "(version 1)\n(rule \"u2_rule\" (severity ignore) (constraint height (max 4mm)) (condition \"A.Reference == 'U2'\"))\n".into();
    assert_eq!(run(&b, None).len(), 2);
}
