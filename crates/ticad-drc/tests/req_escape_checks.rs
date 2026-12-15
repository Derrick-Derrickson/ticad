//! T3.035: escape feasibility and pad dispersal checks (REQ_RUL_095, REQ_RUL_096).

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::escape::{grid, layers_needed, tracks_per_channel, EscapeFeasibilityCheck, PadDispersalCheck};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::{from_sexpr, parse_parallel};
use ticad_model::Board;
use ticad_rules::Severity;

/// A board with `layers` copper layers holding an `n` x `n` BGA U1 at `pitch` mm with round pads
/// of `pad` mm, every pin on net SIG. Track width and clearance are 0.1 mm by rule.
fn board(layers: usize, n: usize, pitch: f64, pad: f64) -> Board {
    let inner: String = (1..layers - 1).map(|i| format!("({i} \"In{i}.Cu\" signal) ")).collect();
    let rows = "ABCDEFGHJKLMNPRTUVWY";
    let half = (n - 1) as f64 * pitch / 2.0;
    let mut pads = String::new();
    for r in 0..n {
        for c in 0..n {
            let name = format!("{}{}", &rows[r..r + 1], c + 1);
            pads += &format!(
                "(pad \"{name}\" smd circle (at {:.3} {:.3}) (size {pad} {pad}) (layers \"F.Cu\" \"F.Mask\") (net 1 \"SIG\"))\n",
                c as f64 * pitch - half,
                r as f64 * pitch - half
            );
        }
    }
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) {inner}(31 "B.Cu" signal) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user) (47 "F.CrtYd" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "SIG")
	(footprint "t:BGA" (layer "F.Cu") (uuid "22222222-aaaa-4bbb-8ccc-000000000001") (at 50 50)
		(property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
		(property "Value" "BGA" (at 0 0 0) (layer "F.SilkS"))
		(attr smd)
		{pads}
	)
)
"#
    );
    let mut b = from_sexpr(&parse_parallel(&src).unwrap()).unwrap();
    b.custom_rules = "(version 1)\n(rule \"fine\" (constraint track_width (min 0.1mm) (opt 0.1mm)) (constraint clearance (min 0.1mm)))\n".into();
    b
}

fn run(b: &Board, check: &dyn Check) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    check.run(&Ctx::new(b, &idx, &opts), None)
}

#[test]
fn estimate_by_rings() {
    // 0.4 mm channel, 0.1 mm tracks and clearance: one track (0.1 + 0.1 + 0.1 + 0.1 > 0.4 for two).
    assert_eq!(tracks_per_channel(400_000, 100_000, 100_000), 1);
    assert_eq!(tracks_per_channel(400_000, 75_000, 75_000), 2);
    assert_eq!(tracks_per_channel(100_000, 100_000, 100_000), 0);
    // 16 x 16: rings of 60, 52, 44, 36, 28, 20, 12, 4 pins and as many channels.
    let pins = [60, 52, 44, 36, 28, 20, 12, 4];
    let (need, per_layer) = layers_needed(&pins, &pins, 1);
    assert_eq!((need, per_layer), (4, vec![120, 80, 48, 8]));
    // No channel capacity: one ring per layer.
    assert_eq!(layers_needed(&pins, &pins, 0).0, 8);
}

// req: REQ_RUL_095
#[test]
fn req_rul_095_bga_needing_more_layers_flagged_with_count() {
    let b = board(2, 16, 0.8, 0.4);
    let g = grid(b.footprints.iter().next().unwrap()).expect("a dense package");
    assert_eq!((g.rows, g.cols, g.pitch), (16, 16, 800_000));
    let v = run(&b, &EscapeFeasibilityCheck);
    assert_eq!(v.len(), 1, "{:?}", v.iter().map(|v| &v.rule).collect::<Vec<_>>());
    assert_eq!(v[0].kind, "escape_feasibility");
    assert_eq!(
        v[0].rule,
        "U1 (256 pins to escape, 0.8 mm pitch): estimated 4 signal layers needed, the board has 2; 56 pins left after 2 layers (1 tracks per channel at 0.1 mm width and 0.1 mm clearance; an estimate, no routing attempted)"
    );
    assert_eq!((v[0].required, v[0].actual), (Some(4), Some(2)));
    assert_eq!(v[0].severity, Severity::Warning);

    // Rule values come through the resolver: wider tracks leave no room in the channel, so the
    // same package needs a layer per ring.
    let mut b = board(4, 16, 0.8, 0.4);
    b.custom_rules = "(version 1)\n(rule \"wide\" (constraint track_width (min 0.2mm) (opt 0.2mm)) (constraint clearance (min 0.15mm)))\n".into();
    let v = run(&b, &EscapeFeasibilityCheck);
    assert_eq!(v.len(), 1);
    assert!(v[0].rule.contains("estimated 8 signal layers needed, the board has 4"), "{}", v[0].rule);
    assert!(v[0].rule.contains("0 tracks per channel at 0.2 mm width and 0.15 mm clearance"), "{}", v[0].rule);
}

// req: REQ_RUL_095
#[test]
fn req_rul_095_feasible_bga_passes() {
    // The same package on four signal layers.
    assert!(run(&board(4, 16, 0.8, 0.4), &EscapeFeasibilityCheck).is_empty());
    // A small package is not dense: below the pin count.
    assert!(run(&board(2, 5, 0.8, 0.4), &EscapeFeasibilityCheck).is_empty());
    // A coarse pitch is not dense either.
    assert!(run(&board(2, 16, 1.5, 0.6), &EscapeFeasibilityCheck).is_empty());
    // Nor are pads closer than a package grid (0.2 mm), so stray close pads never make a grid.
    assert!(grid(board(2, 16, 0.2, 0.1).footprints.iter().next().unwrap()).is_none());
}

// req: REQ_RUL_096
#[test]
fn req_rul_096_pad_spacing_below_assembly_rule() {
    let mut b = board(4, 16, 0.8, 0.4);
    // No assembly rule: nothing to check.
    assert!(run(&b, &PadDispersalCheck).is_empty());

    // Neighbouring pads are 0.4 mm apart edge to edge.
    b.custom_rules += "(rule \"bga_spacing\" (constraint pad_spacing (min 0.35mm)))\n";
    assert!(run(&b, &PadDispersalCheck).is_empty());
    b.custom_rules += "(rule \"bga_spacing_2\" (constraint pad_spacing (min 0.5mm)) (condition \"A.Reference == 'U1'\"))\n";
    let v = run(&b, &PadDispersalCheck);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].kind, "pad_dispersal");
    assert_eq!(v[0].rule, "U1: pads A1 and A2 are 0.4 mm apart; rule 'bga_spacing_2' requires at least 0.5 mm");
    assert_eq!((v[0].required, v[0].actual), (Some(500_000), Some(400_000)));
    assert_eq!(v[0].items.len(), 2);

    // Density: 256 pads in a 12.4 mm square is 166 pads per square centimetre.
    let mut b = board(4, 16, 0.8, 0.4);
    b.custom_rules += "(rule \"density\" (severity warning) (constraint pad_density (max 100)))\n";
    let v = run(&b, &PadDispersalCheck);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].rule, "U1: 166 pads per square cm; rule 'density' allows at most 100");
    assert_eq!(v[0].severity, Severity::Warning);
    b.custom_rules = b.custom_rules.replace("(max 100)", "(max 200)");
    assert!(run(&b, &PadDispersalCheck).is_empty());

    // The count reads and writes back as a plain number.
    let (rules, errors) = ticad_rules::file::parse_rules_checked("(rule \"density\" (constraint pad_density (max 100)))");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(rules[0].values.0[0].1.max, Some(100));
    let text = ticad_rules::write_rules(&ticad_rules::RuleSet::parse("(version 1)\n(rule \"density\" (constraint pad_density (max 100)))\n"));
    assert!(text.contains("(max 100)"), "{text}");
}
