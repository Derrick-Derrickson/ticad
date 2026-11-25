//! Rule-set export and import (REQ_RUL_021): a subset written from one corpus board and read into
//! another, one undo step, and no silent overwrite. The corpus is only copied: every board is
//! opened in a temp directory that the test removes.

use std::path::{Path, PathBuf};
use ticad_core::ops::Op;
use ticad_core::Session;
use ticad_model::reflect::Value;
use ticad_model::NetClass;
use ticad_rules::exchange::{export_text, group_names, plan_import, select, Mode, Plan, Selection};
use ticad_rules::file::{parse_rules_checked, write_rules};
use ticad_rules::{Rule, RuleSet};

/// Removes the temp directory when the test ends, also when it panics.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn boards_root() -> PathBuf {
    if let Some(root) = std::env::var_os("TICAD_CORPUS") {
        return PathBuf::from(root);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join("corpus/boards"))
        .find(|p| p.exists())
        .expect("corpus boards not found")
}

/// Copies the project directory `dir` of the corpus into a temp directory and opens its board.
fn open_copy(dir: &str, tag: &str) -> (TempDir, Session) {
    let src = boards_root().join(dir);
    let tmp =
        TempDir(std::env::temp_dir().join(format!("ticad_exchange_{}_{tag}", std::process::id())));
    std::fs::create_dir_all(&tmp.0).unwrap();
    for e in std::fs::read_dir(&src).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        if name.to_string_lossy().starts_with('~') || !e.file_type().unwrap().is_file() {
            continue;
        }
        std::fs::copy(e.path(), tmp.0.join(&name)).unwrap();
    }
    let pcb = std::fs::read_dir(&tmp.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "kicad_pcb"))
        .expect("a board file in the copy");
    let s = Session::open(&pcb).unwrap();
    (tmp, s)
}

fn names(rs: &[Rule]) -> Vec<String> {
    rs.iter().map(|r| r.name.clone()).collect()
}

fn state(s: &Session) -> (String, Vec<NetClass>) {
    (
        s.board.custom_rules.clone(),
        s.board.rules.netclasses().to_vec(),
    )
}

/// The commit an import makes: the rules text and the net classes, as one undo step.
fn apply_plan(s: &mut Session, plan: &Plan) {
    let ops = vec![
        Op::SetSetting {
            path: "rules.custom_text".into(),
            value: Value::Str(write_rules(&plan.rules)),
        },
        Op::SetNetclasses {
            classes: plan.classes.clone(),
            net_to_class: s.board.rules.net_to_class().clone(),
        },
    ];
    s.apply(ops).unwrap();
}

fn groups_of(s: &Session) -> Vec<String> {
    group_names(&s.board.net_groups)
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_export_subset_and_import_into_another_board() {
    let (_src_dir, src) = open_copy("vme-wren", "src");
    let (_dst_dir, mut dst) = open_copy("jetson-agx-thor-baseboard", "dst");
    let src_rules = RuleSet::parse(&src.board.custom_rules);
    assert!(src
        .board
        .rules
        .netclasses()
        .iter()
        .any(|c| c.name == "zse_50r"));
    assert!(
        !dst.board
            .rules
            .netclasses()
            .iter()
            .any(|c| c.name == "zse_50r"),
        "the target must lack the class"
    );

    // Two rules and a net class of the source board.
    let sel = select(
        &src_rules,
        src.board.rules.netclasses(),
        &["zse_50R_outer", "zse_50R_inner", "zse_50r"],
    );
    assert!(sel.unmatched.is_empty());
    let text = export_text(&sel);
    let (exported, errors) = parse_rules_checked(&text);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(names(&exported), ["zse_50R_outer", "zse_50R_inner"]);
    assert!(
        text.contains("zse_50r"),
        "the net class is written with the rules"
    );

    // Import into the other board: one plan, no clash, nothing the target cannot satisfy.
    let before = state(&dst);
    let dst_rules = RuleSet::parse(&dst.board.custom_rules);
    let plan = plan_import(
        &text,
        &dst_rules,
        dst.board.rules.netclasses(),
        &groups_of(&dst),
        &[],
        Mode::Merge,
    )
    .unwrap();
    assert!(plan.clashes.is_empty(), "{:?}", plan.clashes);
    assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
    assert_eq!((plan.added_rules, plan.added_classes), (2, 1));
    apply_plan(&mut dst, &plan);

    // They resolve there: the rules are in the target's rule set and the class is in its netclasses.
    let after = RuleSet::parse(&dst.board.custom_rules);
    assert!(after.iter().any(|r| r.name == "zse_50R_outer"));
    assert!(after.iter().any(|r| r.name == "zse_50R_inner"));
    assert!(dst
        .board
        .rules
        .netclasses()
        .iter()
        .any(|c| c.name == "zse_50r"));

    // One undo removes them.
    assert!(dst.undo());
    assert_eq!(state(&dst), before);
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_import_never_overwrites_silently() {
    let (_src_dir, src) = open_copy("vme-wren", "clash_src");
    let (_dst_dir, mut dst) = open_copy("jetson-agx-thor-baseboard", "clash_dst");
    let src_rules = RuleSet::parse(&src.board.custom_rules);
    let sel = select(
        &src_rules,
        src.board.rules.netclasses(),
        &["zse_50R_outer", "zse_50r"],
    );
    let text = export_text(&sel);

    // The file's version of the rule differs from the target's: width opt 0.3 mm.
    let mut changed = sel.rules.clone();
    let w = changed[0]
        .values
        .0
        .iter_mut()
        .find(|(_, v)| v.opt.is_some())
        .expect("a width value");
    w.1.opt = Some(300_000);
    let other_text = export_text(&Selection {
        rules: changed,
        ..sel.clone()
    });

    let dst_rules = RuleSet::parse(&dst.board.custom_rules);
    let target_zse = dst_rules
        .iter()
        .find(|r| r.name == "zse_50R_outer")
        .cloned();
    assert!(
        target_zse.is_none(),
        "the target lacks the rule, so the first import adds it"
    );
    let first = plan_import(
        &text,
        &dst_rules,
        dst.board.rules.netclasses(),
        &groups_of(&dst),
        &[],
        Mode::Merge,
    )
    .unwrap();
    apply_plan(&mut dst, &first);
    let kept = state(&dst);

    // Merge: the clashing rule and class keep the target's values and the clash is reported.
    let dst_rules = RuleSet::parse(&dst.board.custom_rules);
    let plan = plan_import(
        &other_text,
        &dst_rules,
        dst.board.rules.netclasses(),
        &groups_of(&dst),
        &[],
        Mode::Merge,
    )
    .unwrap();
    assert_eq!(plan.clashes.len(), 1, "{:?}", plan.clashes);
    assert!(plan.clashes[0].contains("zse_50R_outer"));
    assert!(!plan.changed, "a kept rule changes nothing");
    assert_eq!(state(&dst), kept);

    // Replace: the file's rule takes the place of the target's, and that is reported too.
    let plan = plan_import(
        &other_text,
        &dst_rules,
        dst.board.rules.netclasses(),
        &groups_of(&dst),
        &[],
        Mode::Replace,
    )
    .unwrap();
    assert_eq!(plan.clashes.len(), 1, "{:?}", plan.clashes);
    assert!(plan.clashes[0].contains("replaced"));
    assert!(plan.changed);
    apply_plan(&mut dst, &plan);
    let replaced = RuleSet::parse(&dst.board.custom_rules);
    assert_eq!(
        replaced
            .iter()
            .filter(|r| r.name == "zse_50R_outer")
            .count(),
        1
    );
    assert!(replaced.iter().any(
        |r| r.name == "zse_50R_outer" && r.values.0.iter().any(|(_, v)| v.opt == Some(300_000))
    ));
    assert!(dst.undo());
    assert_eq!(state(&dst), kept);
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_import_reports_references_the_target_lacks() {
    let text = "(version 1)\n\n(rule \"needs_group\"\n\t(constraint clearance (min 0.1mm) )\n\t(condition \"A.inNetGroup('Missing') && A.NetClass == 'Nowhere'\" )\n)\n";
    let target = RuleSet::default();
    let plan = plan_import(text, &target, &[], &[], &[], Mode::Merge).unwrap();
    assert_eq!(plan.unresolved.len(), 2, "{:?}", plan.unresolved);
    assert!(plan.unresolved.iter().any(|m| m.contains("Nowhere")));
    assert!(plan.unresolved.iter().any(|m| m.contains("Missing")));
}

fn class(name: &str) -> NetClass {
    NetClass {
        name: name.into(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    }
}

fn class_names(cs: &[NetClass]) -> Vec<String> {
    cs.iter().map(|c| c.name.clone()).collect()
}

const B_SIDE_RULES: &str = "(version 1)\n\n(rule \"hv_lv\"\n\t(constraint clearance (min 0.5mm) )\n\t(condition \"A.NetClass == 'HV' && B.NetClass == 'LV'\" )\n)\n\n(rule \"zse\"\n\t(constraint clearance (min 0.2mm) )\n\t(condition \"A.hasNetclass('zse*')\" )\n)\n";

// req: REQ_RUL_021
#[test]
fn req_rul_021_select_follows_b_side_and_functions_and_wildcards() {
    let rs = RuleSet::parse(B_SIDE_RULES);
    let classes = vec![class("HV"), class("LV"), class("zse_50r"), class("zse_20r"), class("Other")];

    // `B.NetClass == 'LV'` brings the LV class with the HV one.
    let sel = select(&rs, &classes, &["hv_lv"]);
    assert!(sel.unmatched.is_empty(), "{:?}", sel.unmatched);
    assert_eq!(class_names(&sel.classes), ["HV", "LV"]);

    // `hasNetclass('zse*')` brings the classes the pattern matches, and no others.
    let sel = select(&rs, &classes, &["zse"]);
    assert_eq!(class_names(&sel.classes), ["zse_50r", "zse_20r"]);

    // A wildcard term is matched against the class names, not taken as a literal name.
    let sel = select(&rs, &classes, &["zse*"]);
    assert!(sel.unmatched.is_empty(), "{:?}", sel.unmatched);
    assert_eq!(class_names(&sel.classes), ["zse_50r", "zse_20r"]);
    let sel = select(&rs, &classes, &["nothing*"]);
    assert_eq!(sel.unmatched, ["nothing*"]);
}

// req: REQ_RUL_021
#[test]
fn req_rul_021_import_reports_component_classes_the_target_lacks() {
    let rs = RuleSet::parse(
        "(version 1)\n\n(rule \"power\"\n\t(constraint clearance (min 0.3mm) )\n\t(condition \"A.NetClass == 'HV' && B.ComponentClass == 'Power'\" )\n)\n",
    );
    let sel = select(&rs, &[], &["power"]);
    let text = export_text(&Selection {
        classes: vec![class("HV")],
        ..sel.clone()
    });
    assert_eq!(sel.comps, ["Power"]);

    let plan = plan_import(&text, &RuleSet::default(), &[], &[], &[], Mode::Merge).unwrap();
    assert_eq!(plan.unresolved.len(), 1, "{:?}", plan.unresolved);
    assert!(plan.unresolved[0].contains("component class Power"));

    // A target with the class on a footprint has nothing to report.
    let comps = vec!["Power".to_string()];
    let plan = plan_import(&text, &RuleSet::default(), &[], &[], &comps, Mode::Merge).unwrap();
    assert!(plan.unresolved.is_empty(), "{:?}", plan.unresolved);
}
