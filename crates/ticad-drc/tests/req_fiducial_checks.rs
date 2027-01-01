//! T3.034: fiducial presence and clearance checks (REQ_RUL_093, REQ_RUL_094).

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::fiducial::{FiducialClearanceCheck, FiducialCountCheck, ToolingHoleClearanceCheck};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::{from_sexpr, parse_parallel};
use ticad_model::{Board, LayerId, Point};
use ticad_rules::Severity;

/// A footprint at (x, y) on `layer` holding `pads`, with an optional field.
fn fp(r: &str, layer: &str, x: f64, y: f64, n: u32, pads: &str, field: &str) -> String {
    let crtyd = if layer == "F.Cu" { "F.CrtYd" } else { "B.CrtYd" };
    format!(
        "(footprint \"t:{r}\" (layer \"{layer}\") (uuid \"22222222-aaaa-4bbb-8ccc-0000000000{n:02}\") (at {x} {y})
		(property \"Reference\" \"{r}\" (at 0 0 0) (layer \"F.Fab\"))
		(property \"Value\" \"V\" (at 0 0 0) (layer \"F.Fab\"))
		{field}
		(attr smd)
		(fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer \"{crtyd}\") (uuid \"33333333-aaaa-4bbb-8ccc-0000000000{n:02}\"))
		{pads}
	)"
    )
}

fn smd(layer: &str) -> String {
    let (cu, mask) = if layer == "F.Cu" { ("F.Cu", "F.Mask") } else { ("B.Cu", "B.Mask") };
    format!("(pad \"1\" smd rect (at -0.5 0) (size 0.4 0.4) (layers \"{cu}\" \"{mask}\")) (pad \"2\" smd rect (at 0.5 0) (size 0.4 0.4) (layers \"{cu}\" \"{mask}\"))")
}

fn fid(kind: &str) -> String {
    format!("(pad \"1\" smd circle (at 0 0) (size 1 1) (property {kind}) (layers \"F.Cu\" \"F.Mask\"))")
}

/// Top side: U1 at (20, 20), global fiducials FID1 (5, 5) and FID2 (45, 45), a track 1.2 mm
/// from FID2's centre, and a tooling hole TH1 at (5, 45) with U2 at (8, 45). Bottom: nothing
/// unless a test adds it.
fn board(extra: &str) -> Board {
    let parts = [
        fp("U1", "F.Cu", 20.0, 20.0, 1, &smd("F.Cu"), ""),
        fp("FID1", "F.Cu", 5.0, 5.0, 2, &fid("pad_prop_fiducial_glob"), ""),
        fp("FID2", "F.Cu", 45.0, 45.0, 3, &fid("pad_prop_fiducial_glob"), ""),
        fp(
            "TH1",
            "F.Cu",
            5.0,
            45.0,
            4,
            "(pad \"\" np_thru_hole circle (at 0 0) (size 2 2) (drill 2) (layers \"*.Cu\" \"*.Mask\"))",
            "(property \"ticad_mech\" \"tooling\" (at 0 0 0) (layer \"F.Fab\") (hide yes))",
        ),
        fp("U2", "F.Cu", 8.0, 45.0, 5, &smd("F.Cu"), ""),
    ]
    .join("\n");
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user) (37 "F.SilkS" user) (38 "B.Mask" user) (39 "F.Mask" user) (44 "Edge.Cuts" user) (46 "B.CrtYd" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "SIG")
	{parts}
	(segment (start 46.2 40) (end 46.2 50) (width 0.2) (layer "F.Cu") (net 1) (uuid "44444444-aaaa-4bbb-8ccc-000000000001"))
	{extra}
)
"#
    );
    from_sexpr(&parse_parallel(&src).unwrap()).unwrap()
}

fn run(b: &Board, check: &dyn Check) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    let mut v = check.run(&Ctx::new(b, &idx, &opts), None);
    v.sort_by(|a, b| a.rule.cmp(&b.rule));
    v
}

fn texts(v: &[Violation]) -> Vec<&str> {
    v.iter().map(|v| v.rule.as_str()).collect()
}

fn rules(b: &mut Board, r: &str) {
    b.custom_rules = format!("(version 1)\n{r}\n");
}

// req: REQ_RUL_093
#[test]
fn req_rul_093_too_few_fiducials_on_assembled_side() {
    let mut b = board("");
    // No assembly rule: nothing is required.
    assert!(run(&b, &FiducialCountCheck).is_empty());

    rules(&mut b, "(rule \"three_fids\" (constraint fiducial_count (min 3)))");
    let v = run(&b, &FiducialCountCheck);
    assert_eq!(texts(&v), ["The top side has 2 global fiducials; rule 'three_fids' requires at least 3"]);
    assert_eq!(v[0].kind, "fiducial_count");
    assert_eq!((v[0].required, v[0].actual), (Some(3), Some(2)));
    assert_eq!(v[0].items.len(), 2, "names the fiducials found");
    assert_eq!(v[0].severity, Severity::Error);

    rules(&mut b, "(rule \"two_fids\" (constraint fiducial_count (min 2)))");
    assert!(run(&b, &FiducialCountCheck).is_empty(), "two are enough");

    // Found by the pad attribute, not the name: a pad without it does not count.
    let mut b = board(&fp("FID3", "F.Cu", 45.0, 5.0, 6, "(pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\"))", ""));
    rules(&mut b, "(rule \"three_fids\" (constraint fiducial_count (min 3)))");
    assert_eq!(run(&b, &FiducialCountCheck).len(), 1, "FID3 has no fiducial attribute");
    let mut b = board(&fp("MARK", "F.Cu", 45.0, 5.0, 6, &fid("pad_prop_fiducial_glob"), ""));
    rules(&mut b, "(rule \"three_fids\" (constraint fiducial_count (min 3)))");
    assert!(run(&b, &FiducialCountCheck).is_empty(), "MARK is a fiducial by its attribute");

    // Local fiducials for the components the rule scope names.
    let mut b = board("");
    rules(&mut b, "(rule \"u1_local\" (severity warning) (constraint fiducial_count (min 2)) (condition \"A.Reference == 'U1'\"))");
    let v = run(&b, &FiducialCountCheck);
    assert_eq!(texts(&v), ["U1 has 0 local fiducials; rule 'u1_local' requires at least 2"]);
    assert_eq!(v[0].severity, Severity::Warning);
    let near = [
        fp("LF1", "F.Cu", 17.0, 17.0, 7, &fid("pad_prop_fiducial_loc"), ""),
        fp("LF2", "F.Cu", 23.0, 23.0, 8, &fid("pad_prop_fiducial_loc"), ""),
    ]
    .join("\n");
    let mut b = board(&near);
    rules(&mut b, "(rule \"u1_local\" (constraint fiducial_count (min 2)) (condition \"A.Reference == 'U1'\"))");
    assert!(run(&b, &FiducialCountCheck).is_empty(), "two local fiducials next to U1");
}

// req: REQ_RUL_093
#[test]
fn req_rul_093_unassembled_side_needs_none() {
    let mut b = board("");
    rules(&mut b, "(rule \"two_fids\" (constraint fiducial_count (min 2)))");
    // The bottom has no component: no fiducials needed there.
    assert!(run(&b, &FiducialCountCheck).is_empty());

    // A component on the bottom makes it assembled.
    let mut b = board(&fp("U9", "B.Cu", 30.0, 30.0, 9, &smd("B.Cu"), ""));
    rules(&mut b, "(rule \"two_fids\" (constraint fiducial_count (min 2)))");
    assert_eq!(texts(&run(&b, &FiducialCountCheck)), ["The bottom side has 0 global fiducials; rule 'two_fids' requires at least 2"]);

    // A board-only part (a mounting hole) does not.
    let mut b = board(&fp("U9", "B.Cu", 30.0, 30.0, 9, &smd("B.Cu"), ""));
    b.footprints.iter_mut().find(|f| f.reference == "U9").unwrap().attrs.board_only = true;
    rules(&mut b, "(rule \"two_fids\" (constraint fiducial_count (min 2)))");
    assert!(run(&b, &FiducialCountCheck).is_empty());

    // A rule limited to the top by its layer leaves an assembled bottom free.
    let mut b = board(&fp("U9", "B.Cu", 30.0, 30.0, 9, &smd("B.Cu"), ""));
    rules(&mut b, "(rule \"top_fids\" (layer \"F.Cu\") (constraint fiducial_count (min 2)))");
    assert!(run(&b, &FiducialCountCheck).is_empty());
}

// req: REQ_RUL_094
#[test]
fn req_rul_094_copper_inside_fiducial_clearance() {
    let mut b = board("");
    // FID2 is a 1 mm pad at x = 45; the 0.2 mm track at x = 46.2 is 0.6 mm from its edge.
    rules(&mut b, "(rule \"fid_keepout\" (constraint fiducial_clearance (min 0.5mm)))");
    assert!(run(&b, &FiducialClearanceCheck).is_empty(), "0.6 mm is clear of 0.5 mm");

    rules(&mut b, "(rule \"fid_keepout\" (constraint fiducial_clearance (min 1mm)))");
    let v = run(&b, &FiducialClearanceCheck);
    assert_eq!(texts(&v), ["track is 0.6 mm from fiducial FID2; rule 'fid_keepout' requires 1 mm"]);
    assert_eq!(v[0].kind, "fiducial_clearance");
    assert_eq!((v[0].required, v[0].actual), (Some(1_000_000), Some(600_000)));
    assert_eq!(v[0].layer, Some(LayerId::F_CU));
    assert_eq!(v[0].pos, Point::mm(45.0, 45.0));

    // Mask openings and silkscreen count too.
    let silk = "(gr_line (start 5 6.2) (end 8 6.2) (stroke (width 0.15) (type solid)) (layer \"F.SilkS\") (uuid \"55555555-aaaa-4bbb-8ccc-000000000001\"))";
    let pad = fp("R1", "F.Cu", 6.8, 4.0, 10, &smd("F.Cu"), "");
    let mut b = board(&format!("{silk}\n{pad}"));
    rules(&mut b, "(rule \"fid_keepout\" (constraint fiducial_clearance (min 1mm)))");
    let v = texts(&run(&b, &FiducialClearanceCheck)).join("\n");
    assert!(v.contains("silkscreen is 0.625 mm from fiducial FID1"), "{v}");
    assert!(v.contains("mask opening is"), "{v}");
    assert!(v.contains("pad is"), "R1's copper is near FID1 too: {v}");
}

// req: REQ_RUL_094
#[test]
fn req_rul_094_component_inside_tooling_hole_clearance() {
    let mut b = board("");
    // TH1 is a 2 mm hole at x = 5 (edge at x = 6); U2's courtyard starts at x = 7: 1 mm away.
    rules(&mut b, "(rule \"tool_keepout\" (constraint tooling_hole_clearance (min 0.8mm)))");
    assert!(run(&b, &ToolingHoleClearanceCheck).is_empty());

    rules(&mut b, "(rule \"tool_keepout\" (constraint tooling_hole_clearance (min 3mm)))");
    let v = run(&b, &ToolingHoleClearanceCheck);
    let t = texts(&v);
    assert!(t.contains(&"component U2 is 1 mm from tooling hole TH1; rule 'tool_keepout' requires 3 mm"), "{t:?}");
    let u2 = b.footprints.iter().find(|f| f.reference == "U2").unwrap();
    assert!(v.iter().any(|v| v.item_uuids.contains(&u2.uuid)), "names the component");
    // U2's pads (copper) are inside the clearance as well.
    assert!(t.iter().any(|s| s.starts_with("pad is")), "{t:?}");

    // Found by its attribute: without the field, the same hole is not a tooling hole.
    b.footprints.iter_mut().find(|f| f.reference == "TH1").unwrap().set_prop("ticad_mech", "");
    assert!(run(&b, &ToolingHoleClearanceCheck).is_empty());
}
