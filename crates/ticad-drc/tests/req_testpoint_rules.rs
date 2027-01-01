//! T3.036: test point rule checks (REQ_RUL_145).

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::testpoint::{valid_test_points, TestPointRulesCheck};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::{from_sexpr, parse_parallel};
use ticad_model::{Board, LayerId};
use ticad_rules::Severity;

/// A test point footprint: one round pad of `size` mm marked as a test point on `side`.
fn tp(r: &str, side: &str, x: f64, y: f64, size: f64, n: u32) -> String {
    let (cu, mask) = if side == "F.Cu" { ("F.Cu", "F.Mask") } else { ("B.Cu", "B.Mask") };
    format!(
        "(footprint \"t:TP\" (layer \"{cu}\") (uuid \"22222222-aaaa-4bbb-8ccc-0000000000{n:02}\") (at {x} {y})
		(property \"Reference\" \"{r}\" (at 0 0 0) (layer \"F.Fab\"))
		(property \"Value\" \"TP\" (at 0 0 0) (layer \"F.Fab\"))
		(attr smd)
		(pad \"1\" smd circle (at 0 0) (size {size} {size}) (property pad_prop_testpoint) (layers \"{cu}\" \"{mask}\"))
	)"
    )
}

/// Top: TP1 (10.16, 10.16) 1 mm, TP2 1.27 mm to its right 0.6 mm, TP4 under U1 and off the
/// 1.27 mm grid. Bottom: TP3 (20.32, 20.32) 1 mm. U1 at (30.48, 30.48) has a 4 x 4 mm courtyard.
fn board() -> Board {
    let parts = [
        tp("TP1", "F.Cu", 10.16, 10.16, 1.0, 1),
        tp("TP2", "F.Cu", 11.43, 10.16, 0.6, 2),
        tp("TP3", "B.Cu", 20.32, 20.32, 1.0, 3),
        tp("TP4", "F.Cu", 30.98, 30.48, 1.0, 4),
        "(footprint \"t:U\" (layer \"F.Cu\") (uuid \"22222222-aaaa-4bbb-8ccc-000000000009\") (at 30.48 30.48)
		(property \"Reference\" \"U1\" (at 0 0 0) (layer \"F.Fab\"))
		(property \"Value\" \"U\" (at 0 0 0) (layer \"F.Fab\"))
		(attr smd)
		(fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"33333333-aaaa-4bbb-8ccc-000000000009\"))
		(pad \"1\" smd rect (at -1.5 0) (size 0.5 0.5) (layers \"F.Cu\" \"F.Mask\"))
	)"
        .to_owned(),
    ]
    .join("\n");
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (38 "B.Mask" user) (39 "F.Mask" user) (46 "B.CrtYd" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	{parts}
)
"#
    );
    from_sexpr(&parse_parallel(&src).unwrap()).unwrap()
}

fn rules(b: &mut Board, r: &str) {
    b.custom_rules = format!("(version 1)\n{r}\n");
}

fn run(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    TestPointRulesCheck.run(&Ctx::new(b, &idx, &opts), None)
}

fn texts(v: &[Violation]) -> Vec<&str> {
    v.iter().map(|v| v.rule.as_str()).collect()
}

// req: REQ_RUL_145
#[test]
fn req_rul_145_wrong_side_small_pad_and_spacing() {
    let mut b = board();
    // No test-point rule: nothing to check.
    assert!(run(&b).is_empty());

    rules(&mut b, "(rule \"probe_bottom\" (constraint testpoint_side (allowed bottom)))");
    assert_eq!(texts(&run(&b)), [
        "test point TP1.1 is probed from the top side; rule 'probe_bottom' allows bottom",
        "test point TP2.1 is probed from the top side; rule 'probe_bottom' allows bottom",
        "test point TP4.1 is probed from the top side; rule 'probe_bottom' allows bottom",
    ]);

    rules(&mut b, "(rule \"probe_size\" (severity warning) (constraint testpoint_size (min 0.8mm)))");
    let v = run(&b);
    assert_eq!(texts(&v), ["test point TP2.1 pad is 0.6 mm; rule 'probe_size' requires at least 0.8 mm"]);
    assert_eq!((v[0].required, v[0].actual), (Some(800_000), Some(600_000)));
    assert_eq!(v[0].severity, Severity::Warning);
    assert_eq!(v[0].layer, Some(LayerId::F_CU));

    // Spacing is centre to centre: TP1 and TP2 are 1.27 mm apart, and they are reported once.
    rules(&mut b, "(rule \"probe_spacing\" (constraint testpoint_spacing (min 2mm)))");
    let v = run(&b);
    assert_eq!(texts(&v), ["test points TP1.1 and TP2.1 are 1.27 mm apart; rule 'probe_spacing' requires 2 mm"]);
    assert_eq!(v[0].items.len(), 2);
    rules(&mut b, "(rule \"probe_spacing\" (constraint testpoint_spacing (min 1.2mm)))");
    assert!(run(&b).is_empty());
    // TP3 is on the other side: a spacing that would reach it from TP1 does not count across sides.
    rules(&mut b, "(rule \"probe_spacing\" (constraint testpoint_spacing (min 15mm)))");
    let v = texts(&run(&b)).join("\n");
    assert!(!v.contains("TP3"), "{v}");
}

// req: REQ_RUL_145
#[test]
fn req_rul_145_under_component_and_off_grid() {
    let mut b = board();
    rules(&mut b, "(rule \"not_under\" (constraint testpoint_under_component (allowed forbid)))");
    let v = run(&b);
    assert_eq!(texts(&v), ["test point TP4.1 is under component U1; rule 'not_under' forbids it"]);
    let u1 = b.footprints.iter().find(|f| f.reference == "U1").unwrap();
    assert!(v[0].item_uuids.contains(&u1.uuid), "names the component");
    rules(&mut b, "(rule \"not_under\" (constraint testpoint_under_component (allowed allow)))");
    assert!(run(&b).is_empty());

    // TP4 is 0.5 mm off the 1.27 mm grid; the others are on it.
    rules(&mut b, "(rule \"probe_grid\" (constraint testpoint_grid (opt 1.27mm)))");
    assert_eq!(texts(&run(&b)), ["test point TP4.1 at (30.98, 30.48) mm is off the 1.27 mm probe grid of rule 'probe_grid'"]);
    // Counted from the board's grid origin.
    b.origins.grid = ticad_model::Point::mm(0.5, 0.0);
    let v = texts(&run(&b)).join("\n");
    assert!(v.contains("TP1.1") && !v.contains("TP4.1 at (30.98"), "{v}");
}

#[test]
fn valid_test_points_excludes_violating_ones() {
    let mut b = board();
    let refs = |b: &Board| -> Vec<String> {
        valid_test_points(b)
            .iter()
            .map(|t| match t.item {
                ticad_geom::ItemRef::Pad { fp, .. } => b.footprints.nth(fp as usize).unwrap().reference.clone(),
                _ => unreachable!(),
            })
            .collect()
    };
    // No rule: every test point is valid.
    assert_eq!(refs(&b), ["TP1", "TP2", "TP3", "TP4"]);
    rules(
        &mut b,
        "(rule \"probe_size\" (constraint testpoint_size (min 0.8mm)))\n\
         (rule \"not_under\" (constraint testpoint_under_component (allowed forbid)))",
    );
    // TP2 is too small and TP4 under U1. The same violations as the check, so one definition.
    assert_eq!(refs(&b), ["TP1", "TP3"]);
    assert_eq!(run(&b).len(), 2);
    let tp3 = valid_test_points(&b).into_iter().find(|t| t.side == LayerId::B_CU).unwrap();
    assert_eq!(tp3.at, ticad_model::Point::mm(20.32, 20.32));
}
