//! T2.494: Per-check enables and severities.

use ticad_drc::{run, DrcConfig, DrcMode, DrcOptions, Severity};
use ticad_geom::CopperIndex;
use ticad_model::{read, Board};
use ticad_sexpr::parse;

fn parse_board(src: &str) -> Board {
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

/// Board with:
/// - a thin track (0.05 mm < 0.25 mm / 0.1 mm) triggering `track_width`
/// - two tracks 0.50 mm apart (gap 0.25 mm > 0.20 mm default, < 1.00 mm custom rule `wide_clear`)
fn test_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 20 10) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 20) (end 20 20) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000011"))
  (segment (start 10 20.50) (end 20 20.50) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000012"))
)
"#;
    let mut b = parse_board(src);
    std::sync::Arc::make_mut(&mut b.rules).min_track_width = 100_000;
    b.custom_rules = r#"(version 1)
(rule "wide_clear"
  (constraint clearance (min 1.0mm)))
"#
    .to_owned();
    b
}

// req: REQ_RUL_013
#[test]
fn req_rul_013_rule_and_check_type_enabled_separately_for_online_and_batch() {
    let mut b = test_board();
    let idx = CopperIndex::build(&b);

    let batch_opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
    let online_opts = DrcOptions { mode: DrcMode::Online, ..Default::default() };

    // By default, both track_width and wide_clear are enabled in both modes.
    let v_batch = run(&b, &idx, &batch_opts);
    let v_online = run(&b, &idx, &online_opts);
    assert!(v_batch.iter().any(|v| v.kind == "track_width"));
    assert!(v_batch.iter().any(|v| v.rule == "wide_clear"));
    assert!(v_online.iter().any(|v| v.kind == "track_width"));
    assert!(v_online.iter().any(|v| v.rule == "wide_clear"));

    // Disable check type `track_width` for online only, and custom rule `wide_clear` for batch only.
    let mut cfg = DrcConfig::from_board(&b);
    cfg.set_enabled("track_width", DrcMode::Online, false);
    cfg.set_enabled("wide_clear", DrcMode::Batch, false);
    b.drc_config = cfg.to_json();

    let v_batch = run(&b, &idx, &batch_opts);
    let v_online = run(&b, &idx, &online_opts);

    assert!(v_batch.iter().any(|v| v.kind == "track_width"), "track_width should still run in batch");
    assert!(!v_batch.iter().any(|v| v.rule == "wide_clear"), "wide_clear should be skipped in batch");

    assert!(!v_online.iter().any(|v| v.kind == "track_width"), "track_width should be skipped in online");
    assert!(v_online.iter().any(|v| v.rule == "wide_clear"), "wide_clear should still run in online");

    // Round-trip drc_config through the board S-expression.
    let mut tree = parse(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew") (layers (0 "F.Cu" signal) (31 "B.Cu" signal)))"#,
    )
    .unwrap();
    ticad_model::drc_config::write(&b, &mut tree).unwrap();
    let reloaded = ticad_model::read::from_sexpr(&tree).unwrap();
    assert_eq!(DrcConfig::from_board(&reloaded), cfg);
}

// req: REQ_RUL_014
#[test]
fn req_rul_014_severity_error_warning_and_ignore_per_violation_type_and_custom_rule() {
    let mut b = test_board();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();

    // Default severities are Error.
    let v = run(&b, &idx, &opts);
    assert_eq!(v.iter().find(|x| x.kind == "track_width").unwrap().severity, Severity::Error);
    assert_eq!(v.iter().find(|x| x.rule == "wide_clear").unwrap().severity, Severity::Error);

    // Assign Warning to violation type `track_width` and Warning to custom rule `wide_clear`.
    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.rule_severities.insert("track_width".into(), "warning".into());
    }
    b.custom_rules = r#"(version 1)
(rule "wide_clear"
  (severity warning)
  (constraint clearance (min 1.0mm)))
"#
    .to_owned();

    let v = run(&b, &idx, &opts);
    assert_eq!(v.iter().find(|x| x.kind == "track_width").unwrap().severity, Severity::Warning);
    assert_eq!(v.iter().find(|x| x.rule == "wide_clear").unwrap().severity, Severity::Warning);

    // Assign Error back to both.
    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.rule_severities.insert("track_width".into(), "error".into());
    }
    b.custom_rules = r#"(version 1)
(rule "wide_clear"
  (severity error)
  (constraint clearance (min 1.0mm)))
"#
    .to_owned();

    let v = run(&b, &idx, &opts);
    assert_eq!(v.iter().find(|x| x.kind == "track_width").unwrap().severity, Severity::Error);
    assert_eq!(v.iter().find(|x| x.rule == "wide_clear").unwrap().severity, Severity::Error);
}

#[test]
fn ignored_violations_not_produced() {
    let mut b = test_board();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();

    // Ignore violation type `track_width`.
    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.rule_severities.insert("track_width".into(), "ignore".into());
        r.ignored.push("track_width".into());
    }
    // Ignore custom rule `wide_clear`.
    b.custom_rules = r#"(version 1)
(rule "wide_clear"
  (severity ignore)
  (constraint clearance (min 1.0mm)))
"#
    .to_owned();

    let v = run(&b, &idx, &opts);
    assert!(!v.iter().any(|x| x.kind == "track_width"), "ignored violation type must not be produced");
    assert!(!v.iter().any(|x| x.rule == "wide_clear"), "ignored custom rule must not be produced");
}
