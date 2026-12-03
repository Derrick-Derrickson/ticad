//! Tests for T2.450: rules carried in the netlist (net classes, differential pairs,
//! rule directives, length groups), schematic-origin tracking, and `netlist.rule_diff`.

use std::path::PathBuf;
use ticad_engine::eco::rules::{rule_diff, RuleDiffKind};
use ticad_engine::eco::{plan_update, PlanOptions};
use ticad_engine::structure::read_netlist;
use ticad_engine::Engine;
use ticad_model::diffpair::{DiffPair, PairSource};
use ticad_model::netgroup::{MatchedGroup, Measure, Member, NetGroup, NetGroups, Reference};
use ticad_model::NetClass;
use ticad_rules::model::RuleSet;

const BLANK: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(25 "Edge.Cuts" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(35 "F.Fab" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(1 "F.Mask" user)
		(13 "F.Paste" user)
	)
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-eco-rules-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn netlist_with_rules(rules_sexpr: &str) -> String {
    format!(
        r#"(export (version "E")
  (components)
  (libparts)
  (nets
    (net (code "1") (name "VCC"))
    (net (code "2") (name "USB_P"))
    (net (code "3") (name "USB_N"))
    (net (code "4") (name "D0"))
    (net (code "5") (name "D1")))
  {rules_sexpr}
)
"#
    )
}

// req: REQ_RUL_025
#[test]
fn req_rul_025_netclasses_differential_pairs_directives_and_length_groups_imported() {
    let d = Scratch::new("req_rul_025");
    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();

    let net_src = netlist_with_rules(
        r#"
  (netclasses
    (netclass "Power"
      (clearance 0.3mm)
      (track_width 0.5mm)
      (via_diameter 0.8mm)
      (via_drill 0.4mm)
      (patterns "PWR_*")
      (nets "VCC")))
  (diffpairs
    (diffpair "USB" (positive "USB_P") (negative "USB_N")))
  (rules
    (rule "HV_clearance"
      (condition "A.NetClass == 'Power'")
      (constraint clearance (min 0.45mm))))
  (length_groups
    (group "DDR_DATA"
      (nets "D0" "D1")
      (measure length)
      (reference longest)
      (tolerance 0.5mm)))"#,
    );
    let net_path = d.join("b.net");
    std::fs::write(&net_path, &net_src).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    let nl = read_netlist(&net_path).unwrap();
    let snap = engine.snapshot().unwrap();
    let eco = plan_update(&snap, &nl, &PlanOptions::default()).unwrap();
    assert!(
        eco.changes.len() >= 4,
        "expected changes for netclass, diffpair, directive, and length group, got: {:#?}",
        eco.changes
    );

    eco.apply(&mut engine).unwrap();

    let b = engine.board().unwrap();
    let power = b
        .rules
        .netclasses()
        .iter()
        .find(|c| c.name == "Power")
        .expect("Power netclass imported");
    assert_eq!(power.clearance, Some(300_000));
    assert_eq!(power.track_width, Some(500_000));
    assert_eq!(power.via_diameter, Some(800_000));
    assert_eq!(power.via_drill, Some(400_000));
    assert_eq!(power.patterns, vec!["PWR_*" .to_owned()]);
    assert!(
        b.rules
            .net_to_class()
            .get("VCC")
            .is_some_and(|idxs| idxs.iter().any(|&i| b.rules.netclasses()[i].name == "Power")),
        "VCC should be assigned to Power netclass"
    );

    let usb = b
        .diff_pairs
        .iter()
        .find(|p| p.name == "USB")
        .expect("USB diff pair imported");
    assert_eq!(usb.positive, "USB_P");
    assert_eq!(usb.negative, "USB_N");
    assert_eq!(usb.source, PairSource::Explicit);

    let rs = RuleSet::parse(&b.custom_rules);
    let hv = rs
        .iter()
        .find(|r| r.name == "HV_clearance")
        .expect("HV_clearance directive imported");
    assert_eq!(hv.bound(&ticad_rules::model::RuleKind::Clearance), Some(450_000));

    let ddr = b
        .net_groups
        .group("DDR_DATA")
        .expect("DDR_DATA length group imported");
    assert_eq!(
        ddr.members,
        vec![Member::Net("D0".into()), Member::Net("D1".into())]
    );
    let matched = b
        .net_groups
        .matched
        .iter()
        .find(|m| m.group == "DDR_DATA")
        .expect("DDR_DATA matched spec imported");
    assert_eq!(matched.measure, Measure::Length);
    assert_eq!(matched.reference, Reference::Longest);
    assert_eq!(matched.tolerance, 500_000);

    // Single undo step reverts all four rule imports.
    engine.undo().unwrap();
    let b_undone = engine.board().unwrap();
    assert!(b_undone.rules.netclasses().iter().all(|c| c.name != "Power"));
    assert!(b_undone.diff_pairs.is_empty());
    assert!(RuleSet::parse(&b_undone.custom_rules).is_empty());
    assert!(b_undone.net_groups.groups.is_empty());
}

// req: REQ_RUL_026
#[test]
fn req_rul_026_rule_differences_reported_in_three_categories() {
    let d = Scratch::new("req_rul_026");
    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    // Populate board with board-only and shared (different-value) rules of all 4 kinds.
    engine
        .apply(vec![
            ticad_core::Op::SetNetclasses {
                classes: vec![
                    NetClass {
                        name: "BoardOnlyNC".into(),
                        clearance: Some(250_000),
                        track_width: None,
                        via_diameter: None,
                        via_drill: None,
                        diff_pair_gap: None,
                        microvia_diameter: None,
                        microvia_drill: None,
                        diff_pair_width: None,
                        diff_pair_via_gap: None,
                        priority: None,
                        patterns: vec![],
                    },
                    NetClass {
                        name: "SharedNC".into(),
                        clearance: Some(200_000),
                        track_width: None,
                        via_diameter: None,
                        via_drill: None,
                        diff_pair_gap: None,
                        microvia_diameter: None,
                        microvia_drill: None,
                        diff_pair_width: None,
                        diff_pair_via_gap: None,
                        priority: None,
                        patterns: vec![],
                    },
                ],
                net_to_class: Default::default(),
            },
            ticad_core::Op::SetPairs {
                diff_pairs: vec![
                    DiffPair {
                        name: "BOARD_DP".into(),
                        positive: "BP".into(),
                        negative: "BN".into(),
                        source: PairSource::Explicit,
                    },
                    DiffPair {
                        name: "SHARED_DP".into(),
                        positive: "A_P".into(),
                        negative: "A_N".into(),
                        source: PairSource::Explicit,
                    },
                ],
                pin_pairs: vec![],
            },
            ticad_core::Op::SetSetting {
                path: "rules.custom_text".into(),
                value: ticad_model::Value::Str(
                    "(version 1)\n(rule \"board_rule\" (constraint clearance (min 0.2mm)))\n(rule \"shared_rule\" (constraint clearance (min 0.2mm)))\n".into(),
                ),
            },
            ticad_core::Op::SetNetGroups(NetGroups {
                groups: vec![
                    NetGroup {
                        name: "BOARD_GRP".into(),
                        members: vec![Member::Net("N1".into())],
                    },
                    NetGroup {
                        name: "SHARED_GRP".into(),
                        members: vec![Member::Net("D0".into()), Member::Net("D1".into())],
                    },
                ],
                matched: vec![
                    MatchedGroup {
                        group: "BOARD_GRP".into(),
                        measure: Measure::Length,
                        reference: Reference::Longest,
                        tolerance: 200_000,
                    },
                    MatchedGroup {
                        group: "SHARED_GRP".into(),
                        measure: Measure::Length,
                        reference: Reference::Longest,
                        tolerance: 500_000,
                    },
                ],
            }),
        ])
        .unwrap();

    let net_src = netlist_with_rules(
        r#"
  (netclasses
    (netclass "NetlistOnlyNC" (clearance 0.35mm))
    (netclass "SharedNC" (clearance 0.4mm)))
  (diffpairs
    (diffpair "NETLIST_DP" (positive "NP") (negative "NN"))
    (diffpair "SHARED_DP" (positive "B_P") (negative "B_N")))
  (rules
    (rule "netlist_rule" (constraint clearance (min 0.35mm)))
    (rule "shared_rule" (constraint clearance (min 0.5mm))))
  (length_groups
    (group "NETLIST_GRP" (nets "M0" "M1") (tolerance 0.3mm))
    (group "SHARED_GRP" (nets "D0" "D1") (tolerance 1.0mm)))"#,
    );
    let net_path = d.join("b.net");
    std::fs::write(&net_path, &net_src).unwrap();
    let nl = read_netlist(&net_path).unwrap();

    let diff = rule_diff(engine.board().unwrap(), &nl);

    let has = |list: &[ticad_engine::eco::rules::RuleDiffEntry], kind: RuleDiffKind, name: &str| {
        list.iter().any(|e| e.kind == kind && e.name == name)
    };

    assert!(has(&diff.only_in_netlist, RuleDiffKind::NetClass, "NetlistOnlyNC"));
    assert!(has(&diff.only_in_netlist, RuleDiffKind::DiffPair, "NETLIST_DP"));
    assert!(has(&diff.only_in_netlist, RuleDiffKind::Directive, "netlist_rule"));
    assert!(has(&diff.only_in_netlist, RuleDiffKind::LengthGroup, "NETLIST_GRP"));

    assert!(has(&diff.only_on_board, RuleDiffKind::NetClass, "BoardOnlyNC"));
    assert!(has(&diff.only_on_board, RuleDiffKind::DiffPair, "BOARD_DP"));
    assert!(has(&diff.only_on_board, RuleDiffKind::Directive, "board_rule"));
    assert!(has(&diff.only_on_board, RuleDiffKind::LengthGroup, "BOARD_GRP"));

    assert!(has(&diff.different_value, RuleDiffKind::NetClass, "SharedNC"));
    assert!(has(&diff.different_value, RuleDiffKind::DiffPair, "SHARED_DP"));
    assert!(has(&diff.different_value, RuleDiffKind::Directive, "shared_rule"));
    assert!(has(&diff.different_value, RuleDiffKind::LengthGroup, "SHARED_GRP"));

    let report = engine.netlist_rule_diff(&net_path).unwrap();
    assert!(report.contains("only in netlist"), "missing category: {report}");
    assert!(report.contains("only on board"), "missing category: {report}");
    assert!(report.contains("different value"), "missing category: {report}");
    assert!(report.contains("NetlistOnlyNC"));
    assert!(report.contains("BoardOnlyNC"));
    assert!(report.contains("SharedNC"));
}

#[test]
fn board_originated_rules_not_overwritten() {
    let d = Scratch::new("board_origin");
    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    // Board-originated rules of all 4 kinds (including colliding names Power, USB, HV_clr, DDR).
    engine
        .apply(vec![
            ticad_core::Op::SetNetclasses {
                classes: vec![NetClass {
                    name: "Power".into(),
                    clearance: Some(200_000),
                    track_width: Some(300_000),
                    via_diameter: None,
                    via_drill: None,
                    diff_pair_gap: None,
                    microvia_diameter: None,
                    microvia_drill: None,
                    diff_pair_width: None,
                    diff_pair_via_gap: None,
                    priority: None,
                    patterns: vec![],
                }],
                net_to_class: Default::default(),
            },
            ticad_core::Op::SetPairs {
                diff_pairs: vec![DiffPair {
                    name: "USB".into(),
                    positive: "B_P".into(),
                    negative: "B_N".into(),
                    source: PairSource::Explicit,
                }],
                pin_pairs: vec![],
            },
            ticad_core::Op::SetSetting {
                path: "rules.custom_text".into(),
                value: ticad_model::Value::Str(
                    "(version 1)\n(rule \"HV_clr\" (constraint clearance (min 0.2mm)))\n".into(),
                ),
            },
            ticad_core::Op::SetNetGroups(NetGroups {
                groups: vec![NetGroup {
                    name: "DDR".into(),
                    members: vec![Member::Net("B0".into()), Member::Net("B1".into())],
                }],
                matched: vec![MatchedGroup {
                    group: "DDR".into(),
                    measure: Measure::Length,
                    reference: Reference::Longest,
                    tolerance: 200_000,
                }],
            }),
        ])
        .unwrap();

    // Netlist v1: collides on Power/USB/HV_clr/DDR and adds schematic-only SchNC/SCH_DP/sch_rule/SCH_GRP.
    let v1_src = netlist_with_rules(
        r#"
  (netclasses
    (netclass "Power" (clearance 0.5mm))
    (netclass "SchNC" (clearance 0.4mm)))
  (diffpairs
    (diffpair "USB" (positive "S_P") (negative "S_N"))
    (diffpair "SCH_DP" (positive "USB_P") (negative "USB_N")))
  (rules
    (rule "HV_clr" (constraint clearance (min 0.6mm)))
    (rule "sch_rule" (constraint clearance (min 0.5mm))))
  (length_groups
    (group "DDR" (nets "D0" "D1") (tolerance 0.8mm))
    (group "SCH_GRP" (nets "D0" "D1") (tolerance 0.4mm)))"#,
    );
    let v1_path = d.join("v1.net");
    std::fs::write(&v1_path, &v1_src).unwrap();
    engine.import_netlist_with(&v1_path, &[]).unwrap();

    let b1 = engine.board().unwrap();
    // Board-originated rules must remain untouched.
    assert_eq!(
        b1.rules.netclasses().iter().find(|c| c.name == "Power").unwrap().clearance,
        Some(200_000)
    );
    assert_eq!(
        b1.diff_pairs.iter().find(|p| p.name == "USB").unwrap().positive,
        "B_P"
    );
    assert_eq!(
        RuleSet::parse(&b1.custom_rules)
            .iter()
            .find(|r| r.name == "HV_clr")
            .unwrap()
            .bound(&ticad_rules::model::RuleKind::Clearance),
        Some(200_000)
    );
    assert_eq!(
        b1.net_groups.matched.iter().find(|m| m.group == "DDR").unwrap().tolerance,
        200_000
    );
    // Schematic-originated rules were added.
    assert!(b1.rules.netclasses().iter().any(|c| c.name == "SchNC"));
    assert!(b1.diff_pairs.iter().any(|p| p.name == "SCH_DP"));
    assert!(RuleSet::parse(&b1.custom_rules).iter().any(|r| r.name == "sch_rule"));
    assert!(b1.net_groups.group("SCH_GRP").is_some());

    // Save and reopen to verify origin persists across disk round-trip.
    engine.save(None).unwrap();
    engine.open(&board_path).unwrap();

    // Netlist v2: updates SchNC, removes SCH_DP/sch_rule/SCH_GRP, still collides on Power/USB/HV_clr/DDR.
    let v2_src = netlist_with_rules(
        r#"
  (netclasses
    (netclass "Power" (clearance 0.9mm))
    (netclass "SchNC" (clearance 0.7mm)))
  (diffpairs
    (diffpair "USB" (positive "S_P") (negative "S_N")))
  (rules
    (rule "HV_clr" (constraint clearance (min 0.9mm))))
  (length_groups
    (group "DDR" (nets "D0" "D1") (tolerance 0.9mm)))"#,
    );
    let v2_path = d.join("v2.net");
    std::fs::write(&v2_path, &v2_src).unwrap();
    engine.import_netlist_with(&v2_path, &[]).unwrap();

    let b2 = engine.board().unwrap();
    // Schematic-originated SchNC updated; removed schematic-originated rules are gone.
    assert_eq!(
        b2.rules.netclasses().iter().find(|c| c.name == "SchNC").unwrap().clearance,
        Some(700_000)
    );
    assert!(!b2.diff_pairs.iter().any(|p| p.name == "SCH_DP"));
    assert!(!RuleSet::parse(&b2.custom_rules).iter().any(|r| r.name == "sch_rule"));
    assert!(b2.net_groups.group("SCH_GRP").is_none());

    // Board-originated rules still untouched.
    assert_eq!(
        b2.rules.netclasses().iter().find(|c| c.name == "Power").unwrap().clearance,
        Some(200_000)
    );
    assert_eq!(
        b2.diff_pairs.iter().find(|p| p.name == "USB").unwrap().positive,
        "B_P"
    );
    assert_eq!(
        RuleSet::parse(&b2.custom_rules)
            .iter()
            .find(|r| r.name == "HV_clr")
            .unwrap()
            .bound(&ticad_rules::model::RuleKind::Clearance),
        Some(200_000)
    );
    assert_eq!(
        b2.net_groups.matched.iter().find(|m| m.group == "DDR").unwrap().tolerance,
        200_000
    );
}

#[test]
fn netclass_update_removes_stale_nets_and_replan_is_idempotent() {
    let d = Scratch::new("nc_stale_idempotent");
    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    // v1: Power has explicit (nets "VCC" "D0"), Signal has no (nets) and is assigned via per-net (class "Signal").
    let v1_src = r#"(export (version "E")
  (components)
  (libparts)
  (nets
    (net (code "1") (name "VCC"))
    (net (code "2") (name "D0"))
    (net (code "3") (name "D1") (class "Signal")))
  (netclasses
    (netclass "Power" (clearance 0.3mm) (nets "VCC" "D0"))
    (netclass "Signal" (clearance 0.2mm)))
)
"#;
    let v1_path = d.join("v1.net");
    std::fs::write(&v1_path, v1_src).unwrap();
    let nl1 = read_netlist(&v1_path).unwrap();
    let eco1 = plan_update(&engine.snapshot().unwrap(), &nl1, &PlanOptions::default()).unwrap();
    assert!(!eco1.changes.is_empty());
    eco1.apply(&mut engine).unwrap();

    // Re-planning the exact same netlist must report no rule changes (including Signal with per-net class).
    let replan1 = plan_update(&engine.snapshot().unwrap(), &nl1, &PlanOptions::default()).unwrap();
    assert!(
        replan1.changes.is_empty(),
        "expected idempotent re-plan after apply, got: {:#?}",
        replan1.changes
    );

    // v2: Power drops "D0" and keeps only "VCC".
    let v2_src = r#"(export (version "E")
  (components)
  (libparts)
  (nets
    (net (code "1") (name "VCC"))
    (net (code "2") (name "D0"))
    (net (code "3") (name "D1") (class "Signal")))
  (netclasses
    (netclass "Power" (clearance 0.3mm) (nets "VCC"))
    (netclass "Signal" (clearance 0.2mm)))
)
"#;
    let v2_path = d.join("v2.net");
    std::fs::write(&v2_path, v2_src).unwrap();
    let nl2 = read_netlist(&v2_path).unwrap();
    let eco2 = plan_update(&engine.snapshot().unwrap(), &nl2, &PlanOptions::default()).unwrap();
    eco2.apply(&mut engine).unwrap();

    let b = engine.board().unwrap();
    let power_idx = b.rules.netclasses().iter().position(|c| c.name == "Power").unwrap();
    let signal_idx = b.rules.netclasses().iter().position(|c| c.name == "Signal").unwrap();
    assert!(
        b.rules.net_to_class().get("VCC").is_some_and(|v| v.contains(&power_idx)),
        "VCC must remain in Power"
    );
    assert!(
        !b.rules.net_to_class().get("D0").is_some_and(|v| v.contains(&power_idx)),
        "stale net D0 must be removed from Power"
    );
    assert!(
        b.rules.net_to_class().get("D1").is_some_and(|v| v.contains(&signal_idx)),
        "per-net assigned D1 must remain in Signal"
    );

    // Re-planning v2 after apply must also be empty.
    let replan2 = plan_update(&engine.snapshot().unwrap(), &nl2, &PlanOptions::default()).unwrap();
    assert!(
        replan2.changes.is_empty(),
        "expected idempotent re-plan after v2 apply, got: {:#?}",
        replan2.changes
    );
}

#[test]
fn directive_update_replaces_in_place() {
    let d = Scratch::new("dir_in_place");
    let board_path = d.join("b.kicad_pcb");
    std::fs::write(&board_path, BLANK).unwrap();

    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();

    // Import v1 with sch_first.
    let v1_src = netlist_with_rules(
        r#"
  (rules
    (rule "sch_first" (constraint clearance (min 0.3mm))))"#,
    );
    let v1_path = d.join("v1.net");
    std::fs::write(&v1_path, &v1_src).unwrap();
    engine.import_netlist_with(&v1_path, &[]).unwrap();

    // Add a board-originated rule after sch_first.
    let existing = engine.board().unwrap().custom_rules.clone();
    engine
        .apply(vec![ticad_core::Op::SetSetting {
            path: "rules.custom_text".into(),
            value: ticad_model::Value::Str(format!(
                "{existing}\n(rule \"board_second\" (constraint clearance (min 0.25mm)))\n"
            )),
        }])
        .unwrap();

    // Update sch_first in v2 and add sch_third.
    let v2_src = netlist_with_rules(
        r#"
  (rules
    (rule "sch_first" (constraint clearance (min 0.5mm)))
    (rule "sch_third" (constraint clearance (min 0.4mm))))"#,
    );
    let v2_path = d.join("v2.net");
    std::fs::write(&v2_path, &v2_src).unwrap();
    engine.import_netlist_with(&v2_path, &[]).unwrap();

    let rs = RuleSet::parse(&engine.board().unwrap().custom_rules);
    let names: Vec<&str> = rs.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, vec!["sch_first", "board_second", "sch_third"]);
    assert_eq!(
        rs[0].bound(&ticad_rules::model::RuleKind::Clearance),
        Some(500_000)
    );
}
