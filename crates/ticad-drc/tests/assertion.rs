//! T2.495: Custom assertion rules (REQ_RUL_015).

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Severity};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{read, Board};
use ticad_rules::{write_rules, RuleSet};
use ticad_sexpr::parse;

fn parse_board(src: &str) -> Board {
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

fn five_track_board(custom_rules: &str) -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "HV")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  ;; Track 0: HV, 0.15 mm, F.Cu -> matches
  (segment (start 5 5) (end 10 5) (width 0.15) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  ;; Track 1: HV, 0.20 mm, F.Cu -> matches
  (segment (start 5 10) (end 10 10) (width 0.20) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000011"))
  ;; Track 2: HV, 0.10 mm, B.Cu -> matches
  (segment (start 5 15) (end 10 15) (width 0.10) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000012"))
  ;; Track 3: HV, 0.50 mm, F.Cu -> does not match (too wide)
  (segment (start 5 20) (end 10 20) (width 0.50) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000013"))
  ;; Track 4: GND, 0.15 mm, F.Cu -> does not match (wrong net)
  (segment (start 5 25) (end 10 25) (width 0.15) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000014"))
)"#;
    let mut b = parse_board(src);
    b.custom_rules = custom_rules.to_owned();
    b
}

// req: REQ_RUL_015
#[test]
fn req_rul_015_every_object_matching_assertion_rule_is_flagged() {
    let rules = concat!(
        "(version 1)\n",
        "(rule \"HV_narrow_trace\"\n",
        "  (severity warning)\n",
        "  (message \"HV trace must be at least 0.30 mm\")\n",
        "  (condition \"A.NetName == 'HV'\")\n",
        "  (constraint assertion \"A.Width >= 0.3mm\")\n",
        ")\n",
    );
    let b = five_track_board(rules);
    let idx = CopperIndex::build(&b);
    let violations = Registry::default_checks().run(&Ctx::new(&b, &idx, &DrcOptions::default()), None);

    let assertions: Vec<_> = violations.iter().filter(|v| v.kind == "assertion").collect();
    assert_eq!(assertions.len(), 3, "expected 3 matching objects, got: {assertions:?}");

    let flagged_items: Vec<ItemRef> = assertions.iter().flat_map(|v| v.items.iter().copied()).collect();
    assert!(flagged_items.contains(&ItemRef::Track(0)));
    assert!(flagged_items.contains(&ItemRef::Track(1)));
    assert!(flagged_items.contains(&ItemRef::Track(2)));
    assert!(!flagged_items.contains(&ItemRef::Track(3)));
    assert!(!flagged_items.contains(&ItemRef::Track(4)));

    for v in &assertions {
        assert_eq!(v.severity, Severity::Warning);
        assert!(v.rule.contains("HV_narrow_trace"), "rule name missing: {}", v.rule);
        assert!(v.rule.contains("HV trace must be at least 0.30 mm"), "message missing: {}", v.rule);
        assert!(v.describe().contains("HV_narrow_trace"), "describe() missing rule name: {}", v.describe());
    }
}

#[test]
fn rule_with_syntax_error_reported_once() {
    let rules = concat!(
        "(version 1)\n",
        "(rule \"bad_assert_expr\"\n",
        "  (constraint assertion \"A.UnknownProp == 1\")\n",
        ")\n",
        "(rule \"bad_assert_syntax\"\n",
        "  (constraint assertion \"A.Width >\")\n",
        ")\n",
        "(rule \"bad_assert_cond\"\n",
        "  (condition \"A.NoSuchProp == 1\")\n",
        "  (constraint assertion \"A.Width >= 0.3mm\")\n",
        ")\n",
        "(rule \"ok_assert\"\n",
        "  (condition \"A.NetName == 'GND'\")\n",
        "  (constraint assertion \"A.Width >= 0.3mm\")\n",
        ")\n",
    );
    let b = five_track_board(rules);
    let idx = CopperIndex::build(&b);
    let violations = Registry::default_checks().run(&Ctx::new(&b, &idx, &DrcOptions::default()), None);

    let assertions: Vec<_> = violations.iter().filter(|v| v.kind == "assertion").collect();
    let bad_expr: Vec<_> = assertions.iter().filter(|v| v.rule.contains("bad_assert_expr")).collect();
    let bad_syntax: Vec<_> = assertions.iter().filter(|v| v.rule.contains("bad_assert_syntax")).collect();
    let bad_cond: Vec<_> = assertions.iter().filter(|v| v.rule.contains("bad_assert_cond")).collect();
    let ok: Vec<_> = assertions.iter().filter(|v| v.rule.contains("ok_assert")).collect();

    assert_eq!(bad_expr.len(), 1, "bad_assert_expr must be reported once: {bad_expr:?}");
    assert_eq!(bad_syntax.len(), 1, "bad_assert_syntax must be reported once: {bad_syntax:?}");
    assert_eq!(bad_cond.len(), 1, "bad_assert_cond must be reported once: {bad_cond:?}");
    assert_eq!(ok.len(), 1, "valid assertion rule must still run: {ok:?}");
    assert_eq!(ok[0].items, vec![ItemRef::Track(4)]);
}

#[test]
fn disabled_assertion_rule_round_trip_via_enable_toggle() {
    let rules = concat!(
        "(version 1)\n",
        "(rule \"HV_narrow_trace\"\n",
        "  (severity warning)\n",
        "  (message \"HV trace must be at least 0.30 mm\")\n",
        "  (condition \"A.NetName == 'HV'\")\n",
        "  (constraint assertion \"A.Width >= 0.3mm\")\n",
        ")\n",
    );
    let mut b = five_track_board(rules);
    let idx = CopperIndex::build(&b);
    let run_assertions = |board: &Board| {
        Registry::default_checks()
            .run(&Ctx::new(board, &idx, &DrcOptions::default()), None)
            .into_iter()
            .filter(|v| v.kind == "assertion")
            .collect::<Vec<_>>()
    };

    assert_eq!(run_assertions(&b).len(), 3);

    // Disable via RuleSet + write_rules (same path as `rule.enable off`), which emits `# ticad: disabled`.
    let mut rs = RuleSet::parse(&b.custom_rules);
    assert_eq!(rs.len(), 1);
    rs.0[0].enabled = false;
    b.custom_rules = write_rules(&rs);
    assert!(b.custom_rules.contains("# ticad: disabled"), "expected # ticad: disabled in:\n{}", b.custom_rules);

    let when_disabled = run_assertions(&b);
    assert!(when_disabled.is_empty(), "disabled assertion rule must produce no violations, got: {when_disabled:?}");

    // Re-enable via RuleSet + write_rules (same path as `rule.enable on`); expression and message must survive.
    let mut rs = RuleSet::parse(&b.custom_rules);
    rs.0[0].enabled = true;
    b.custom_rules = write_rules(&rs);

    let when_enabled = run_assertions(&b);
    assert_eq!(when_enabled.len(), 3, "re-enabled assertion rule must flag 3 tracks, got: {when_enabled:?}");
    for v in &when_enabled {
        assert_eq!(v.severity, Severity::Warning);
        assert!(v.rule.contains("HV_narrow_trace"), "rule name missing: {}", v.rule);
        assert!(v.rule.contains("HV trace must be at least 0.30 mm"), "message missing: {}", v.rule);
    }
}
