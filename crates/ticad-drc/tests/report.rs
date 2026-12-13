//! T2.557: DRC reports in text, HTML and JSON (REQ_RUL_166, ARCH_DRC_008).

use std::collections::BTreeSet;

use serde_json::Value;
use ticad_drc::check::{Ctx, Registry};
use ticad_drc::checks::parity::{
    BoardComponentRef, MissingComponent, NetlistDiff, NetlistParity, PadNetMismatch,
};
use ticad_drc::report::{report, DrcResults, ReportFormat, ReportViolation};
use ticad_drc::waiver::{encode_waivers, Waiver};
use ticad_drc::{DrcConfig, DrcMode, DrcOptions, Severity, ViolationState};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_sexpr::parse;

fn parse_board(src: &str) -> Board {
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

/// Builds a board + full violation set containing:
/// - open Error violations (clearance, track_width)
/// - a Warning violation (custom rule or severity override)
/// - a Waived violation + an Active waiver + an Invalidated waiver
/// - unconnected_items
/// - parity items (missing_footprint, extra_footprint, net_conflict)
/// - netclasses, custom_rules, and drc_config
fn fixture_board_and_results() -> (Board, Vec<ReportViolation>) {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (net 3 "N3")

  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  ;; Clearance violation (Error) between two tracks
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.30) (end 15 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))

  ;; Thin track (track_width) - will be waived
  (segment (start 10 20) (end 15 20) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000015"))

  ;; Unconnected pads on N3
  (footprint "L:X" (layer "F.Cu") (at 40 10) (uuid "00000000-0000-0000-0000-000000000030")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 3 "N3") (uuid "00000000-0000-0000-0000-000000000031"))
    (pad "2" smd rect (at 5 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 3 "N3") (uuid "00000000-0000-0000-0000-000000000032"))
  )
)"#;

    let mut b = parse_board(src);

    // Custom rule with HTML-special characters to test escaping
    b.custom_rules = r#"(version 1)
(rule "Custom <Edge> & Rule"
  (constraint clearance (min 0.2mm))
  (severity warning)
)"#
    .to_owned();

    // Check configuration: disable silk_over_copper in batch, set track_width severity override
    let mut cfg = DrcConfig::default();
    cfg.set_enabled("silk_over_copper", DrcMode::Batch, false);
    b.drc_config = cfg.to_json();
    let rules = std::sync::Arc::make_mut(&mut b.rules);
    rules.min_track_width = 100_000;
    rules.clearance = 200_000;
    rules.min_clearance = 200_000;
    rules.rule_severities.insert("via_diameter".to_owned(), "warning".to_owned());

    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();

    // Run default checks first to get real violations, then waive track_width and add parity
    let mut raw = ticad_drc::run(&b, &idx, &opts);

    // Create an active waiver for the track_width violation
    let tw = raw.iter().find(|v| v.kind == "track_width").expect("track_width violation").clone();
    let active_waiver = Waiver::from_violation(
        &b,
        &tw,
        "Accepted <fine> trace & \"waived\"".to_owned(),
        "alice".to_owned(),
        1_700_000_000_000,
    );
    // Also add an invalidated waiver (referencing a non-existent item UUID)
    let invalidated_waiver = Waiver {
        check: "clearance".to_owned(),
        item_uuids: vec!["00000000-0000-0000-0000-000000009999".to_owned()],
        layer: Some(LayerId::F_CU),
        pos: [1_000_000, 2_000_000],
        kicad_pos: None,
        rule: "clearance".to_owned(),
        geometry_hash: 12345,
        hash_version: ticad_drc::waiver::CURRENT_HASH_VERSION,
        comment: "Old waiver".to_owned(),
        author: "bob".to_owned(),
        timestamp_ms: 1_699_000_000_000,
    };
    b.waivers = encode_waivers(&[active_waiver, invalidated_waiver]);

    // Run parity checks with a synthetic NetlistDiff
    let parity = NetlistParity::Compared(NetlistDiff {
        missing_components: vec![MissingComponent {
            reference: "R99".to_owned(),
            lib_id: "Device:R".to_owned(),
            detail: "missing from board".to_owned(),
        }],
        extra_components: vec![BoardComponentRef {
            fp_idx: 0,
            reference: "U1".to_owned(),
        }],
        pad_net_mismatches: vec![PadNetMismatch {
            fp_idx: 0,
            pad_idx: Some(0),
            reference: "U1".to_owned(),
            pad: "1".to_owned(),
            board_net: "N3".to_owned(),
            netlist_net: "N1".to_owned(),
        }],
        ..Default::default()
    });
    let ctx = Ctx::new(&b, &idx, &opts).with_parity(Some(&parity));
    raw = Registry::default_checks().run(&ctx, None);
    ticad_drc::waiver::apply_waivers(&b, &mut raw);

    // Ensure we also have at least one Warning violation in the violations section
    let mut violations: Vec<ReportViolation> =
        raw.iter().map(|v| ReportViolation::from_violation(&b, v)).collect();
    violations.push(ReportViolation {
        key: "via_diameter|-|00000000-0000-0000-0000-000000000099".to_owned(),
        kind: "via_diameter".to_owned(),
        rule: "minimum via diameter".to_owned(),
        severity: Severity::Warning,
        state: ViolationState::Open,
        pos: Point::mm(12.0, 14.0),
        layer: Some(LayerId::F_CU),
        required: Some(400_000),
        actual: Some(300_000),
        items: vec!["via at (12.0000 mm, 14.0000 mm)".to_owned()],
        item_uuids: vec!["00000000-0000-0000-0000-000000000099".to_owned()],
    });

    (b, violations)
}

/// Validates the JSON report against the T2.557 schema.
fn validate_json_schema(v: &Value) {
    let obj = v.as_object().expect("root must be a JSON object");
    assert_eq!(obj.get("schema_version").and_then(Value::as_u64), Some(1));

    let summary = obj.get("summary").and_then(Value::as_object).expect("summary object");
    for key in [
        "total_violations",
        "open_violations",
        "waived_violations",
        "waivers",
        "active_waivers",
        "invalidated_waivers",
        "unconnected_items",
        "parity_items",
    ] {
        assert!(summary.get(key).and_then(Value::as_u64).is_some(), "summary.{key} must be u64");
    }
    let by_sev = summary.get("by_severity").and_then(Value::as_object).expect("summary.by_severity");
    for sev in ["error", "warning", "ignore"] {
        assert!(by_sev.get(sev).and_then(Value::as_u64).is_some(), "by_severity.{sev}");
    }

    let vbs = obj
        .get("violations_by_severity")
        .and_then(Value::as_object)
        .expect("violations_by_severity object");
    for sev in ["error", "warning", "ignore"] {
        let arr = vbs.get(sev).and_then(Value::as_array).expect("severity array");
        for item in arr {
            validate_violation_entry(item);
        }
    }

    let waivers = obj.get("waivers").and_then(Value::as_array).expect("waivers array");
    for w in waivers {
        let wo = w.as_object().expect("waiver object");
        let status = wo.get("status").and_then(Value::as_str).expect("waiver.status");
        assert!(matches!(status, "active" | "invalidated"), "unexpected waiver status {status}");
        assert!(wo.get("check").and_then(Value::as_str).is_some());
        assert!(wo.get("rule").and_then(Value::as_str).is_some());
        assert!(wo.contains_key("layer"));
        assert_eq!(wo.get("pos_nm").and_then(Value::as_array).map(Vec::len), Some(2));
        assert!(wo.get("pos").and_then(Value::as_str).is_some());
        assert!(wo.get("item_uuids").and_then(Value::as_array).is_some());
        assert!(wo.get("comment").and_then(Value::as_str).is_some());
        assert!(wo.get("author").and_then(Value::as_str).is_some());
        assert!(wo.get("timestamp_ms").and_then(Value::as_u64).is_some());
    }

    for arr_key in ["unconnected_items", "parity_items"] {
        let arr = obj.get(arr_key).and_then(Value::as_array).expect("items array");
        for item in arr {
            validate_violation_entry(item);
        }
    }

    let rss = obj
        .get("rule_set_summary")
        .and_then(Value::as_object)
        .expect("rule_set_summary object");
    let rif = rss.get("rules_in_force").and_then(Value::as_object).expect("rules_in_force");
    for field in [
        "clearance",
        "track_width",
        "via_size",
        "via_drill",
        "min_track_width",
        "min_clearance",
        "min_via_diameter",
        "min_through_hole",
        "min_hole_clearance",
        "min_copper_edge_clearance",
        "min_hole_to_hole",
        "min_annular_ring",
        "min_silk_clearance",
        "min_connection",
        "min_sliver",
    ] {
        let s = rif.get(field).and_then(Value::as_str).expect("formatted rule value");
        assert!(s.ends_with(" mm"), "UIG-124/126: {field}={s:?} must end with ' mm'");
        let nm_key = format!("{field}_nm");
        assert!(rif.get(&nm_key).and_then(Value::as_i64).is_some(), "{nm_key} must be i64");
    }
    assert!(rif.get("min_resolved_spokes").and_then(Value::as_u64).is_some());
    assert!(rif.get("netclasses").and_then(Value::as_array).is_some());
    assert!(rif.get("custom_rules").and_then(Value::as_array).is_some());

    let cc = rss
        .get("check_configuration")
        .and_then(Value::as_object)
        .expect("check_configuration");
    assert!(cc.get("checks").and_then(Value::as_array).is_some());
    assert!(cc.get("rule_severities").and_then(Value::as_object).is_some());
}

fn validate_violation_entry(v: &Value) {
    let o = v.as_object().expect("violation entry object");
    assert!(o.get("key").and_then(Value::as_str).is_some());
    assert!(o.get("kind").and_then(Value::as_str).is_some());
    assert!(o.get("rule").and_then(Value::as_str).is_some());
    let sev = o.get("severity").and_then(Value::as_str).expect("severity");
    assert!(matches!(sev, "error" | "warning" | "ignore"));
    let state = o.get("state").and_then(Value::as_str).expect("state");
    assert!(matches!(state, "open" | "waived"));
    assert_eq!(o.get("pos_nm").and_then(Value::as_array).map(Vec::len), Some(2));
    assert!(o.get("pos").and_then(Value::as_str).is_some());
    assert!(o.contains_key("layer"));
    assert!(o.contains_key("required_nm"));
    assert!(o.contains_key("required"));
    assert!(o.contains_key("actual_nm"));
    assert!(o.contains_key("actual"));
    assert!(o.get("items").and_then(Value::as_array).is_some());
    assert!(o.get("item_uuids").and_then(Value::as_array).is_some());
}

// req: REQ_RUL_166
#[test]
fn req_rul_166_report_in_text_html_and_json_with_violations_waivers_unconnected_parity_and_rule_summary() {
    let (board, violations) = fixture_board_and_results();
    let results = DrcResults::new(&board, &violations);

    let text = report(&results, ReportFormat::Text);
    let html = report(&results, ReportFormat::Html);
    let json_str = report(&results, ReportFormat::Json);

    // 1. JSON validates against schema
    let json: Value = serde_json::from_str(&json_str).expect("valid JSON");
    validate_json_schema(&json);

    // Verify all 5 sections are non-empty in the fixture
    let vbs = json["violations_by_severity"].as_object().unwrap();
    assert!(!vbs["error"].as_array().unwrap().is_empty(), "expected error violations");
    assert!(!vbs["warning"].as_array().unwrap().is_empty(), "expected warning violations");
    assert_eq!(json["waivers"].as_array().unwrap().len(), 2, "expected 2 waivers (1 active, 1 invalidated)");
    assert!(!json["unconnected_items"].as_array().unwrap().is_empty(), "expected unconnected items");
    assert!(!json["parity_items"].as_array().unwrap().is_empty(), "expected parity items");

    // 2. All three formats list the same items
    let mut expected_kinds: BTreeSet<&str> = BTreeSet::new();
    for sev in ["error", "warning", "ignore"] {
        for item in vbs[sev].as_array().unwrap() {
            expected_kinds.insert(item["kind"].as_str().unwrap());
        }
    }
    assert!(expected_kinds.contains("clearance"));
    assert!(expected_kinds.contains("track_width"));
    assert!(expected_kinds.contains("via_diameter"));

    for kind in &expected_kinds {
        assert!(text.contains(kind), "text missing violation kind {kind}");
        assert!(html.contains(kind), "html missing violation kind {kind}");
    }

    // Waivers in all three formats
    for w in json["waivers"].as_array().unwrap() {
        let comment = w["comment"].as_str().unwrap();
        let author = w["author"].as_str().unwrap();
        let status = w["status"].as_str().unwrap();
        assert!(text.contains(comment), "text missing waiver comment {comment}");
        assert!(text.contains(author), "text missing waiver author {author}");
        assert!(text.contains(status), "text missing waiver status {status}");
        assert!(html.contains(author), "html missing waiver author {author}");
        assert!(html.contains(status), "html missing waiver status {status}");
    }
    // HTML must escape <, >, &, "
    assert!(html.contains("Accepted &lt;fine&gt; trace &amp; &quot;waived&quot;"));
    assert!(!html.contains("Accepted <fine> trace & \"waived\""));
    assert!(html.contains("Custom &lt;Edge&gt; &amp; Rule"));
    assert!(!html.contains("Custom <Edge> & Rule"));

    // Unconnected items in all three formats
    for u in json["unconnected_items"].as_array().unwrap() {
        let actual = u["actual"].as_str().unwrap();
        assert!(text.contains(actual), "text missing unconnected distance {actual}");
        assert!(html.contains(actual), "html missing unconnected distance {actual}");
    }

    // Parity items in all three formats
    for p in json["parity_items"].as_array().unwrap() {
        let rule = p["rule"].as_str().unwrap();
        assert!(text.contains(rule), "text missing parity rule {rule}");
        // In HTML, rule text may be escaped if it contains quotes
        let kind = p["kind"].as_str().unwrap();
        assert!(html.contains(kind), "html missing parity kind {kind}");
    }

    // Rule set summary in all three formats
    assert!(text.contains("silk_over_copper"));
    assert!(html.contains("silk_over_copper"));
    assert!(text.contains("via_diameter"));
    assert!(html.contains("via_diameter"));

    // 3. HTML is self-contained with no network references
    assert!(html.starts_with("<!DOCTYPE html>"));
    for forbidden in ["http://", "https://", "href=\"//", "src=\"//", "<script", "<link "] {
        assert!(!html.contains(forbidden), "HTML must not contain network reference {forbidden}");
    }
}

#[test]
fn report_is_deterministic() {
    let (board, violations) = fixture_board_and_results();
    let results = DrcResults::new(&board, &violations);

    for fmt in [ReportFormat::Text, ReportFormat::Html, ReportFormat::Json] {
        let a = report(&results, fmt);
        let b = report(&results, fmt);
        assert_eq!(a, b, "report({fmt:?}) must be deterministic");
    }
}

#[test]
fn text_report_preserves_existing_ticad_drc_lines() {
    let (board, violations) = fixture_board_and_results();
    let existing = "DRC 2 violations in 1ms: {\"clearance\": 1} (1 waived)\n#0 clearance @(10, 10) F.Cu :: track | track\n";
    let results = DrcResults::new(&board, &violations).with_existing_text(existing);
    let text = report(&results, ReportFormat::Text);
    assert!(text.starts_with(existing), "text report must start with existing ticad drc lines verbatim");
    assert!(text.contains("[Violations by severity]"));
    assert!(text.contains("[Waivers]"));
    assert!(text.contains("[Unconnected items]"));
    assert!(text.contains("[Parity items]"));
    assert!(text.contains("[Rule set summary]"));
}
