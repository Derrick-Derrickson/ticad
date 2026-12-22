//! T3.057: the assembly spacing matrix (REQ_RUL_055, ARCH_DRC_005, ARCH_RULE_001).
//!
//! The boards are written in the test: rectangular bodies (the courtyard, drawn with a zero-width
//! line so the gaps are exact) of package classes, on both sides, and the matrix is rule text.

use ticad_drc::checks::assembly_spacing::{assembly_spacing_hits, assembly_spacing_violations};
use ticad_drc::courtyard::Trial;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemIndex};
use ticad_model::read::board_from_tree;
use ticad_model::{Board, Point};
use ticad_rules::assembly::{rule, AssemblyMatrix, Entry, Orientation};
use ticad_rules::model::Layout;
use ticad_rules::{write_rules, RuleSet};
use ticad_sexpr::parse;

/// One body: a `w` by `h` mm courtyard centred on (`x`, `y`) mm, turned by `angle` degrees, of
/// package class `class` (none when empty), on the top side or on the bottom side.
struct Body {
    reference: &'static str,
    x: f64,
    y: f64,
    angle: f64,
    class: &'static str,
    bottom: bool,
    w: f64,
    h: f64,
}

fn body(reference: &'static str, x: f64, y: f64, class: &'static str) -> Body {
    Body { reference, x, y, angle: 0.0, class, bottom: false, w: 2.0, h: 1.0 }
}

impl Body {
    fn turned(mut self, angle: f64) -> Body {
        self.angle = angle;
        self
    }
    fn bottom(mut self) -> Body {
        self.bottom = true;
        self
    }
    fn size(mut self, w: f64, h: f64) -> Body {
        (self.w, self.h) = (w, h);
        self
    }
}

fn board(bodies: &[Body], rules: &str) -> Board {
    let mut s = String::from(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (39 "F.CrtYd" user "F.Courtyard") (38 "B.CrtYd" user "B.Courtyard") (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start -50 -50) (end 150 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000999"))
"#,
    );
    for (k, b) in bodies.iter().enumerate() {
        let (layer, yard) = if b.bottom { ("B.Cu", "B.CrtYd") } else { ("F.Cu", "F.CrtYd") };
        let class = if b.class.is_empty() { String::new() } else { format!("(component_classes (class \"{}\"))", b.class) };
        s += &format!(
            r#"  (footprint "Test:Body" (layer "{layer}") (at {} {} {}) (uuid "00000000-0000-0000-0001-{k:012}")
    (property "Reference" "{}")
    {class}
    (fp_rect (start {} {}) (end {} {}) (stroke (width 0) (type solid)) (fill none) (layer "{yard}") (uuid "00000000-0000-0000-0002-{k:012}"))
    (pad "1" smd rect (at 0 0) (size 0.4 0.4) (layers "{layer}") (net 0 "") (uuid "00000000-0000-0000-0003-{k:012}")))
"#,
            b.x,
            b.y,
            b.angle,
            b.reference,
            -b.w / 2.0,
            -b.h / 2.0,
            b.w / 2.0,
            b.h / 2.0,
        );
    }
    s += ")\n";
    let mut b = board_from_tree(&parse(&s).unwrap(), None).unwrap();
    b.custom_rules = rules.to_owned();
    b
}

/// The assembly spacing violations of a full DRC run, as (reference, reference, required, actual)
/// in mm, sorted.
fn found(b: &Board) -> Vec<(String, String, f64, f64)> {
    let idx = CopperIndex::build(b);
    let mut out: Vec<_> = ticad_drc::run(b, &idx, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == "assembly_spacing")
        .map(|v| pair_of(b, &v))
        .collect();
    out.sort_by(|a, c| a.partial_cmp(c).unwrap());
    out
}

fn pair_of(b: &Board, v: &Violation) -> (String, String, f64, f64) {
    let refs: Vec<String> = v
        .items
        .iter()
        .map(|it| match it {
            ticad_geom::ItemRef::Footprint(i) => b.footprints.nth(*i as usize).unwrap().reference.clone(),
            other => panic!("not a footprint: {other:?}"),
        })
        .collect();
    assert_eq!(refs.len(), 2);
    let (lo, hi) = if refs[0] <= refs[1] { (0, 1) } else { (1, 0) };
    (refs[lo].clone(), refs[hi].clone(), v.required.unwrap() as f64 / 1e6, v.actual.unwrap() as f64 / 1e6)
}

fn mm(r: &str, s: &str, required: f64, actual: f64) -> (String, String, f64, f64) {
    (r.to_owned(), s.to_owned(), required, actual)
}

// req: REQ_RUL_055
#[test]
fn req_rul_055_side_to_side_vs_end_to_end_limits() {
    let rules = r#"(version 1)
(rule "dfa"
	(constraint assembly_spacing (allowed
		chip,chip,any,side_to_side,0.3mm
		chip,chip,any,end_to_end,0.6mm
		chip,chip,any,side_to_end,0.8mm)))
"#;
    // Every body is 2 mm long (x) and 1 mm wide (y) unless it is turned. The pairs are far apart.
    let b = board(
        &[
            // Side to side (above one another) at 0.2 mm: closer than 0.3 mm.
            body("A1", 0.0, 0.0, "chip"),
            body("A2", 0.0, 1.2, "chip"),
            // End to end (in a row) at 0.5 mm: closer than 0.6 mm.
            body("B1", 20.0, 0.0, "chip"),
            body("B2", 22.5, 0.0, "chip"),
            // Side to side at 0.5 mm: the same gap is fine here (0.3 mm), where end to end is not.
            body("C1", 40.0, 0.0, "chip"),
            body("C2", 40.0, 1.5, "chip"),
            // End to end at 0.7 mm: fine (0.6 mm).
            body("D1", 60.0, 0.0, "chip"),
            body("D2", 62.7, 0.0, "chip"),
            // Side to end: a body turned a quarter, its side to the end of its neighbour, 0.6 mm.
            body("E1", 80.0, 0.0, "chip"),
            body("E2", 82.1, 0.0, "chip").turned(90.0),
        ],
        rules,
    );
    assert_eq!(
        found(&b),
        vec![
            mm("A1", "A2", 0.3, 0.2),
            mm("B1", "B2", 0.6, 0.5),
            mm("E1", "E2", 0.8, 0.6),
        ]
    );
}

// req: REQ_RUL_055
#[test]
fn req_rul_055_matrix_by_package_class_and_side() {
    let rules = r#"(version 1)
(rule "dfa"
	(constraint assembly_spacing (allowed
		chip,chip,top,any,0.2mm
		chip,connector,top,any,1mm
		chip,connector,bottom,any,2mm)))
"#;
    let b = board(
        &[
            // Top: chip to chip at 0.5 mm is fine; chip to connector at 0.5 mm is not (1 mm).
            // The connector comes first in the file, so the cell is read both ways round.
            body("C1", 0.0, 0.0, "chip"),
            body("C2", 0.0, 1.5, "chip"),
            body("J1", 20.0, 0.0, "connector"),
            body("C3", 20.0, 1.5, "chip"),
            // Bottom: chip to connector at 0.5 mm needs 2 mm; chip to chip has no cell, so even
            // 0.05 mm is not flagged.
            body("C4", 40.0, 0.0, "chip").bottom(),
            body("J2", 40.0, 1.5, "connector").bottom(),
            body("C5", 60.0, 0.0, "chip").bottom(),
            body("C6", 60.0, 1.05, "chip").bottom(),
            // A body with no class matches no cell.
            body("X1", 80.0, 0.0, ""),
            body("C7", 80.0, 1.05, "chip"),
            // The two sides are not compared: a top and a bottom body in the same place.
            body("C8", 100.0, 0.0, "chip"),
            body("J3", 100.0, 0.0, "connector").bottom(),
        ],
        rules,
    );
    assert_eq!(found(&b), vec![mm("C3", "J1", 1.0, 0.5), mm("C4", "J2", 2.0, 0.5)]);

    // The last cell that fits wins, whatever the rule: a later rule lifts the limit with `ignore`.
    let lifted = format!("{rules}(rule \"lift\"\n\t(severity ignore)\n\t(constraint assembly_spacing (allowed *,connector,bottom,any,0mm)))\n");
    let b = board(&[body("C4", 40.0, 0.0, "chip").bottom(), body("J2", 40.0, 1.5, "connector").bottom()], &lifted);
    assert!(found(&b).is_empty());
}

// req: REQ_RUL_055
#[test]
fn req_rul_055_live_query_for_moved_component_matches_batch() {
    let rules = r#"(version 1)
(rule "dfa"
	(constraint assembly_spacing (allowed
		chip,chip,top,side_to_side,0.3mm
		chip,chip,top,end_to_end,0.6mm
		chip,chip,top,side_to_end,0.8mm
		chip,connector,any,any,1mm)))
"#;
    let others = || {
        vec![
            body("N1", 10.0, 0.0, "chip"),
            body("N2", 10.0, 3.0, "chip"),
            body("N3", 13.0, 1.5, "connector").size(1.0, 3.0),
            body("N4", 16.0, 0.0, "chip").turned(90.0),
            // Far away: outside the reach of the matrix from any trial position below.
            body("F1", 60.0, 0.0, "chip"),
        ]
    };
    let with_moved = |moved: Body| {
        let mut v = vec![moved];
        v.extend(others());
        board(&v, rules)
    };
    let start = || body("M", 0.0, 0.0, "chip");
    let before = with_moved(start());
    let matrix = AssemblyMatrix::from_board(&before);
    assert!(!matrix.is_empty());
    let idx = ItemIndex::build(&before);
    let subject = 0; // "M" is the first footprint
    assert_eq!(before.footprints.nth(subject).unwrap().reference, "M");

    let mut any_hit = false;
    let mut any_clear = false;
    // Trial moves and turns of M: where it is, along the row, beside the others, turned.
    for (dx, dy, turn) in [
        (0.0, 0.0, 0.0),
        (7.2, 0.0, 0.0),
        (7.0, 1.4, 0.0),
        (7.0, 1.4, 90.0),
        (9.4, 1.5, 0.0),
        (9.0, 3.0, 90.0),
        (12.6, 0.0, 45.0),
        (3.0, 0.0, 0.0),
        (3.0, 6.0, 0.0),
    ] {
        let trial = Trial { offset: Point::new((dx * 1e6) as i64, (dy * 1e6) as i64), rotation: turn };
        let live = assembly_spacing_hits(&before, &idx, &matrix, subject, trial);

        // The same board with M really there: the batch violations that involve M.
        let after = with_moved(start_at(dx, dy, turn));
        let batch: Vec<(usize, i64, i64, String)> = assembly_spacing_violations(&after, &AssemblyMatrix::from_board(&after), None)
            .into_iter()
            .filter_map(|v| {
                let ids: Vec<u32> = v
                    .items
                    .iter()
                    .map(|it| match it {
                        ticad_geom::ItemRef::Footprint(i) => *i,
                        other => panic!("{other:?}"),
                    })
                    .collect();
                (ids[0] == 0).then(|| (ids[1] as usize, v.required.unwrap(), v.actual.unwrap(), v.rule.clone()))
            })
            .collect();
        let live: Vec<(usize, i64, i64, String)> = live.iter().map(|h| (h.footprint, h.required, h.actual, h.rule.clone())).collect();
        assert_eq!(live, batch, "trial ({dx}, {dy}, {turn})");
        any_hit |= !live.is_empty();
        any_clear |= live.is_empty();
        // Nothing beyond the reach of the matrix is ever visited as a hit.
        assert!(live.iter().all(|h| before.footprints.nth(h.0).unwrap().reference != "F1"));
    }
    assert!(any_hit && any_clear, "the trials include moves that hit and moves that do not");

    // The query does not change the board.
    assert_eq!(before.footprints.nth(subject).unwrap().pos, with_moved(start()).footprints.nth(0).unwrap().pos);
}

fn start_at(dx: f64, dy: f64, turn: f64) -> Body {
    body("M", dx, dy, "chip").turned(turn)
}

// req: REQ_RUL_055
#[test]
fn req_rul_055_orientation_at_45_degrees_is_a_side() {
    // Two 2 mm by 1 mm bodies, the second up and to the right. Neighbours exactly on the diagonal
    // (45 degrees from both long axes) face side to side: the end limit is strictly below 45.
    let rules = r#"(version 1)
(rule "dfa"
	(constraint assembly_spacing (allowed
		chip,chip,any,side_to_side,5mm
		chip,chip,any,end_to_end,0.5mm)))
"#;
    let at = |dy: f64| board(&[body("P", 0.0, 0.0, "chip"), body("Q", 3.0, dy, "chip")], rules);
    // 45 degrees exactly: side to side, needs 5 mm, the gap is about 2.2 mm.
    let on = found(&at(3.0));
    assert_eq!(on.len(), 1);
    assert_eq!(on[0].2, 5.0);
    // Just below 45 degrees (direction 44.03): end to end, 0.5 mm is met.
    assert!(found(&at(2.9)).is_empty());
    // Just above (45.9 degrees): side to side again.
    assert_eq!(found(&at(3.1)).len(), 1);
    // Below the diagonal by the other way round, and mirrored into the other quadrants.
    assert_eq!(found(&at(-3.0)).len(), 1);
    assert!(found(&at(-2.9)).is_empty());

    // The classification itself, from the long axes: a pair on the diagonal is a side pair.
    assert_eq!(Orientation::classify(Some(0.0), Some(0.0), 45.0), Orientation::SideToSide);
    assert_eq!(Orientation::classify(Some(0.0), Some(0.0), 44.9), Orientation::EndToEnd);
    assert_eq!(Orientation::classify(Some(0.0), Some(0.0), 45.1), Orientation::SideToSide);
}

// req: REQ_RUL_055
#[test]
fn req_rul_055_square_body_has_no_long_axis() {
    // A square body presents its side whichever way its neighbour lies: two squares are always
    // `side_to_side`, and a square beside a long body in a row is `side_to_end`.
    let rules = r#"(version 1)
(rule "dfa"
	(constraint assembly_spacing (allowed
		chip,chip,any,side_to_side,1mm
		chip,chip,any,end_to_end,0.1mm
		chip,chip,any,side_to_end,0.1mm)))
"#;
    let squares = board(&[body("S1", 0.0, 0.0, "chip").size(1.0, 1.0), body("S2", 1.5, 0.0, "chip").size(1.0, 1.0)], rules);
    assert_eq!(found(&squares), vec![mm("S1", "S2", 1.0, 0.5)]);
    // The same square beside a long body in a row: still a side of the square, but the long body
    // shows its end: side to end, 0.1 mm, met.
    let mixed = board(&[body("S1", 0.0, 0.0, "chip").size(1.0, 1.0), body("L1", 2.0, 0.0, "chip")], rules);
    assert!(found(&mixed).is_empty());
}

#[test]
fn matrix_rule_round_trips_in_rule_file() {
    // A rule built in code writes as text and reads back to the same matrix.
    let entries = vec![
        Entry::parse("chip,chip,top,side_to_side,0.25mm").unwrap(),
        Entry::parse("chip,connector,any,end_to_end,1.5mm").unwrap(),
        Entry::parse("*,*,bottom,any,0.1mm").unwrap(),
    ];
    let mut r = rule("dfa", &entries);
    r.message = Some("assembly spacing".to_owned());
    let rs = RuleSet(vec![r], Layout::default());
    let text = write_rules(&rs);
    assert!(text.contains("assembly_spacing"), "{text}");
    let back = RuleSet::parse(&text);
    assert_eq!(back, rs);
    assert_eq!(AssemblyMatrix::from_rules(&back), AssemblyMatrix::from_rules(&rs));
    assert_eq!(AssemblyMatrix::from_rules(&back).rules[0].entries, entries);

    // A hand-written file with a comment, a severity and a scope keeps its text and its meaning.
    let src = r#"(version 1)

# Assembly spacing matrix of the fab
(rule "dfa_warn"
	(severity warning)
	(condition "A.Reference != 'X1'")
	(constraint assembly_spacing (allowed chip,chip,any,any,0.3mm *,connector,top,end_to_end,2mm)))
"#;
    let parsed = RuleSet::parse(src);
    assert_eq!(parsed.len(), 1);
    assert_eq!(write_rules(&parsed), src);
    let m = AssemblyMatrix::from_rules(&parsed);
    assert_eq!(m.rules[0].name, "dfa_warn");
    assert_eq!(m.rules[0].severity, ticad_rules::Severity::Warning);
    assert!(m.rules[0].condition.is_some());
    assert_eq!(m.rules[0].entries.len(), 2);
    assert_eq!(m.reach(), 2_000_000);

    // The matrix reads from the board's rule text, and a rule scoped by its condition applies
    // only to a pair whose bodies both meet it.
    let b = board(
        &[body("X1", 0.0, 0.0, "chip"), body("C1", 0.0, 1.2, "chip"), body("C2", 20.0, 0.0, "chip"), body("C3", 20.0, 1.2, "chip")],
        src,
    );
    let hits = found(&b);
    assert_eq!(hits.len(), 1);
    assert_eq!((hits[0].0.as_str(), hits[0].1.as_str()), ("C2", "C3"));
    // The warning severity is carried by the violation.
    let idx = CopperIndex::build(&b);
    let v: Vec<_> = ticad_drc::run(&b, &idx, &DrcOptions::default()).into_iter().filter(|v| v.kind == "assembly_spacing").collect();
    assert_eq!(v[0].severity, ticad_rules::Severity::Warning);
}
