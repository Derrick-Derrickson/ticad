//! T3.037: acid traps, copper slivers between zone cut-outs and solder mask slivers (REQ_RUL_198).

use std::path::Path;

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::copper_shape::{AcidTrapCheck, CopperSliverCheck};
use ticad_drc::checks::mask_sliver::MaskSliverCheck;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::{from_sexpr, parse_parallel};
use ticad_model::{Board, LayerId, Point};

fn board(body: &str) -> Board {
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (38 "B.Mask" user) (39 "F.Mask" user) (44 "Edge.Cuts" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "SIG")
	{body}
)
"#
    );
    from_sexpr(&parse_parallel(&src).unwrap()).unwrap()
}

fn seg(x1: f64, y1: f64, x2: f64, y2: f64, n: u32) -> String {
    format!("(segment (start {x1} {y1}) (end {x2} {y2}) (width 0.2) (layer \"F.Cu\") (net 1) (uuid \"44444444-aaaa-4bbb-8ccc-0000000000{n:02}\"))")
}

fn pad_fp(r: &str, x: f64, y: f64, n: u32) -> String {
    format!(
        "(footprint \"t:P\" (layer \"F.Cu\") (uuid \"22222222-aaaa-4bbb-8ccc-0000000000{n:02}\") (at {x} {y})
		(property \"Reference\" \"{r}\" (at 0 0 0) (layer \"F.Fab\"))
		(property \"Value\" \"P\" (at 0 0 0) (layer \"F.Fab\"))
		(attr smd)
		(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (net 1 \"SIG\"))
	)"
    )
}

fn run(b: &Board, check: &dyn Check) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    check.run(&Ctx::new(b, &idx, &opts), None)
}

fn texts(v: &[Violation]) -> Vec<&str> {
    v.iter().map(|v| v.rule.as_str()).collect()
}

fn rules(b: &mut Board, r: &str) {
    b.custom_rules = format!("(version 1)\n{r}\n");
}

// req: REQ_RUL_198
#[test]
fn req_rul_198_acid_trap_at_acute_track_junction() {
    // A track ends at (10, 10); a second leaves the same point back towards (2, 12): about 14
    // degrees between them. A third continues straight on (180 degrees) and a fourth turns at a
    // right angle (90 degrees).
    let body = [seg(0.0, 10.0, 10.0, 10.0, 1), seg(10.0, 10.0, 2.0, 12.0, 2)].join("\n");
    let mut b = board(&body);
    // No acid trap rule: nothing is checked.
    assert!(run(&b, &AcidTrapCheck).is_empty());

    rules(&mut b, "(rule \"no_acid\" (constraint acid_trap_angle (min 90)))");
    let v = run(&b, &AcidTrapCheck);
    assert_eq!(texts(&v), ["tracks meet at 14 degrees; rule 'no_acid' requires at least 90 degrees"]);
    assert_eq!(v[0].kind, "acid_trap");
    assert_eq!(v[0].pos, Point::mm(10.0, 10.0));
    assert_eq!(v[0].items.len(), 2);
    assert_eq!(v[0].layer, Some(LayerId::F_CU));

    let mut b = board(&[seg(0.0, 10.0, 10.0, 10.0, 1), seg(10.0, 10.0, 20.0, 10.0, 2), seg(10.0, 10.0, 10.0, 20.0, 3)].join("\n"));
    rules(&mut b, "(rule \"no_acid\" (constraint acid_trap_angle (min 90)))");
    assert!(run(&b, &AcidTrapCheck).is_empty(), "180 and 90 degrees are not acid traps");

    // A stub shorter than its width has no direction: it takes no part.
    let mut b = board(&[seg(0.0, 10.0, 10.0, 10.0, 1), seg(10.0, 10.0, 9.99, 10.001, 2)].join("\n"));
    rules(&mut b, "(rule \"no_acid\" (constraint acid_trap_angle (min 90)))");
    assert!(run(&b, &AcidTrapCheck).is_empty());

    // A track leaving a square pad's vertical edge at atan(5/2) = 68.2 degrees.
    let mut b = board(&[pad_fp("P1", 20.0, 10.0, 1), seg(20.0, 10.0, 25.0, 12.0, 4)].join("\n"));
    rules(&mut b, "(rule \"no_acid\" (constraint acid_trap_angle (min 90)))");
    let v = run(&b, &AcidTrapCheck);
    assert_eq!(texts(&v), ["track leaves the pad edge at 68.2 degrees; rule 'no_acid' requires at least 90 degrees"]);
    rules(&mut b, "(rule \"no_acid\" (constraint acid_trap_angle (min 60)))");
    assert!(run(&b, &AcidTrapCheck).is_empty());

    // The limit reads and writes as degrees.
    let text = ticad_rules::write_rules(&ticad_rules::RuleSet::parse("(version 1)\n(rule \"no_acid\" (constraint acid_trap_angle (min 90)))\n"));
    assert!(text.contains("(min 90)"), "{text}");
}

// req: REQ_RUL_198
#[test]
fn req_rul_198_copper_sliver_between_zone_cutouts() {
    // A zone fill with two cut-outs from its top edge leaving a 0.05 mm finger of copper between
    // them (x 4.975 to 5.025, 6 mm long). The stage 2 sliver check finds it: no second check.
    let fill = "(zone (net 1) (net_name \"SIG\") (layer \"F.Cu\") (uuid \"55555555-aaaa-4bbb-8ccc-000000000001\") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.01) (fill yes)
		(polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10)))
		(filled_polygon (layer \"F.Cu\") (pts (xy 0 0) (xy 3 0) (xy 3 6) (xy 4.975 6) (xy 4.975 0) (xy 5.025 0) (xy 5.025 6) (xy 7 6) (xy 7 0) (xy 10 0) (xy 10 10) (xy 0 10)))
	)";
    let mut b = board(fill);
    rules(&mut b, "(rule \"sliver\" (constraint copper_sliver (min 0.2mm)))");
    let v = run(&b, &CopperSliverCheck);
    assert!(!v.is_empty(), "the finger is a sliver");
    assert!(v.iter().all(|v| v.kind == "copper_sliver"));
    assert!(v.iter().any(|v| (4_900_000..=5_100_000).contains(&v.pos.x) && v.pos.y < 6_000_000), "{:?}", v.iter().map(|v| v.pos).collect::<Vec<_>>());
}

// req: REQ_RUL_198
#[test]
fn req_rul_198_mask_sliver_between_pads() {
    // P1's mask opening (1 mm square at x 29.5 to 30.5) and a 0.2 mm mask line at x 30.9 (edge
    // at 30.8, y 9.1 to 10.5): 0.3 mm of mask between them. P2 is 0.3 mm below P1: between two
    // pads only, which is the mask web check's, not reported here; the line stops short of P2.
    let line = "(gr_line (start 30.9 9.2) (end 30.9 10.4) (stroke (width 0.2) (type solid)) (layer \"F.Mask\") (uuid \"66666666-aaaa-4bbb-8ccc-000000000001\"))";
    let body = [pad_fp("P1", 30.0, 10.0, 1), pad_fp("P2", 30.0, 11.3, 2), line.to_owned()].join("\n");
    let mut b = board(&body);
    assert!(run(&b, &MaskSliverCheck).is_empty(), "no rule");

    rules(&mut b, "(rule \"mask\" (constraint mask_sliver (min 0.4mm)))");
    let v = run(&b, &MaskSliverCheck);
    assert_eq!(v.len(), 1, "{:?}", texts(&v));
    assert_eq!(v[0].kind, "mask_sliver");
    assert_eq!(v[0].rule, "solder mask sliver narrower than 0.4 mm between pad, graphic openings; rule 'mask'");
    assert_eq!(v[0].layer, Some(LayerId::F_MASK));
    assert!((30_500_000..=30_800_000).contains(&v[0].pos.x), "{:?}", v[0].pos);

    rules(&mut b, "(rule \"mask\" (constraint mask_sliver (min 0.25mm)))");
    assert!(run(&b, &MaskSliverCheck).is_empty(), "0.3 mm is wide enough");
}

#[test]
fn clean_corpus_board_has_no_false_slivers() {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board");
    let mut b = ticad_model::load(&p).unwrap().0;
    rules(&mut b, "(rule \"dfm\" (constraint acid_trap_angle (min 30)) (constraint mask_sliver (min 0.05mm)))");
    assert!(run(&b, &AcidTrapCheck).is_empty(), "{:?}", texts(&run(&b, &AcidTrapCheck)));
    assert!(run(&b, &MaskSliverCheck).is_empty(), "{:?}", texts(&run(&b, &MaskSliverCheck)));
}
