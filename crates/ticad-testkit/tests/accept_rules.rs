//! Acceptance tests for command rules, net classes, pairs and groups (T1.144). Each command runs
//! through the parity kit: the three front-ends must save identical boards and leave identical
//! rule files, net classes, pairs and groups (`rules_state`), and the registry engine's state is
//! the one the checks below read. Every test opens a copy of a corpus board in a temp directory
//! that its guard removes; corpus boards are never written.

use std::path::{Path, PathBuf};

use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::netgroup::Member;
use ticad_rules::compclass::Side;
use ticad_rules::{RuleKind, RuleSet, Resolver};
use ticad_testkit::{corpus, parity_outcome, rules_state, saved_bytes};

/// A copy of corpus board `name` (with its project files) in a fresh temp directory. The
/// directory is removed when the guard is dropped.
struct Scratch {
    dir: PathBuf,
    board: PathBuf,
}

impl Scratch {
    fn of(name: &str, tag: &str) -> Scratch {
        let src = corpus(name);
        let dir = std::env::temp_dir().join(format!("ticad_t144_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let scratch = Scratch { dir: dir.clone(), board: dir.join(src.file_name().expect("board file name")) };
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
            let from = src.with_extension(ext);
            if from.exists() {
                std::fs::copy(&from, dir.join(from.file_name().expect("file name"))).expect("copy corpus file");
            }
        }
        scratch
    }

    /// A file of this scratch directory (it is removed with the directory).
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(p: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(p).unwrap_or_else(|err| panic!("open {}: {}", p.display(), err.0));
    e
}

/// Run a registry command on `e`, asserting that it succeeds.
fn run(e: &mut Engine, id: &str, params: Params) -> String {
    let reg = ticad_edit::commands::registry();
    let reply = reg.invoke(e, id, params);
    assert!(!reply.is_error, "{id} refused: {}", reply.text);
    reply.text
}

fn rules_of(e: &Engine) -> RuleSet {
    RuleSet::parse(&e.board().expect("board").custom_rules)
}

fn class_names(e: &Engine) -> Vec<String> {
    e.board().expect("board").rules.netclasses().iter().map(|c| c.name.clone()).collect()
}

/// The names of the classes a net is in, by the class model (patterns included).
fn classes_of_net(e: &Engine, net: &str) -> Vec<String> {
    let b = e.board().expect("board");
    let names = class_names(e);
    ticad_model::netclass::classes_of(b, net).into_iter().map(|k| names[k].clone()).collect()
}

/// The pads of net `net` as (reference, number), in board order.
fn pads_on(e: &Engine, net: &str) -> Vec<(String, String)> {
    let b = e.board().expect("board");
    let id = b.net(net).expect("net exists");
    b.footprints
        .iter()
        .flat_map(|f| f.pads.iter().filter(move |p| p.net == id && !p.uuid.is_empty()).map(move |p| (f.reference.clone(), p.number.clone())))
        .collect()
}

/// The reference of the first footprint of the board, and its index.
fn first_footprint(e: &Engine) -> (String, u32) {
    let b = e.board().expect("board");
    let f = b.footprints.iter().next().expect("the board has a footprint");
    (f.reference.clone(), 0)
}

// req: REQ_RUL_010
#[test]
fn req_rul_010_assign_rule_set_by_command() {
    use ticad_rules::sets::{Param, RuleSets};
    let s = Scratch::of("pic_programmer", "010");
    // Define the set on each front-end; the checked engine is the registry's.
    let define = Params::new().text("name", "fine").text("values", "clearance=0.15 track_width=0.2");
    let out = parity_outcome(&s.board, "ruleset.define", define.clone());
    let mut e = open(&s.board);
    run(&mut e, "ruleset.define", define);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let mm = ticad_model::units::mm_f64;
    assert_eq!(RuleSets::of_board(e.board().expect("board")).get("fine").expect("defined").values.clearance, Some(mm(0.15)));

    // Assign it to a net and to a class, from the state the definition left (saved as a step so
    // the parity run starts where the checked engine is).
    let step = s.file("step.kicad_pcb");
    e.save(Some(&step)).unwrap_or_else(|err| panic!("save: {}", err.0));
    let assign = Params::new().text("set", "fine").text("target", "net:GND");
    let out = parity_outcome(&step, "ruleset.assign", assign.clone());
    let mut g = open(&step);
    run(&mut g, "ruleset.assign", assign);
    assert_eq!(rules_state(&g), out.rules, "the assignment matches the registry's state");
    run(&mut g, "netclass.set", Params::new().text("name", "Bus").text("settings", "width=0.25"));
    run(&mut g, "ruleset.assign", Params::new().text("set", "fine").text("target", "class:Bus"));
    let value = |e: &Engine, net: &str, classes: &[&str], p| RuleSets::of_board(e.board().expect("board")).value(net, classes, p);
    assert_eq!(value(&g, "GND", &[], Param::Clearance), Some(mm(0.15)));
    assert_eq!(value(&g, "/DATA-RB7", &["Bus"], Param::TrackWidth), Some(mm(0.2)), "a class reaches the set by reference");
    assert_eq!(value(&g, "/DATA-RB7", &[], Param::TrackWidth), None, "an unassigned net gets nothing");

    // One edit of the set through object.set changes the value for every assignee.
    run(&mut g, "object.set", Params::new().text("target", "ruleset:fine").text("props", "TrackWidth=0.3mm"));
    assert_eq!(value(&g, "GND", &[], Param::TrackWidth), Some(mm(0.3)));
    assert_eq!(value(&g, "/DATA-RB7", &["Bus"], Param::TrackWidth), Some(mm(0.3)));
    assert!(run(&mut g, "object.get", Params::new().text("target", "ruleset:fine").text("prop", "TrackWidth")).contains("0.3"));

    // The sets are stored with the design: saved, re-opened, and one undo step per command.
    let saved = s.file("saved.kicad_pcb");
    g.save(Some(&saved)).unwrap_or_else(|err| panic!("save: {}", err.0));
    let r = open(&saved);
    assert_eq!(value(&r, "GND", &[], Param::TrackWidth), Some(mm(0.3)), "the re-opened board keeps the set and its assignment");
    g.undo().expect("undo the set edit");
    assert_eq!(value(&g, "GND", &[], Param::TrackWidth), Some(mm(0.2)));

    // Refusals.
    let reg = ticad_edit::commands::registry();
    for (set, target) in [("nope", "net:GND"), ("fine", "net:NoSuchNet"), ("fine", "class:NoSuchClass"), ("fine", "GND")] {
        let reply = reg.invoke(&mut g, "ruleset.assign", Params::new().text("set", set).text("target", target));
        assert!(reply.is_error, "ruleset.assign {set} {target} is refused");
    }
    let reply = reg.invoke(&mut g, "ruleset.define", Params::new().text("name", "fine").text("values", "clearance=0.1"));
    assert!(reply.is_error, "a second set of the same name is refused");
}

// req: REQ_RUL_027
#[test]
fn req_rul_027_set_net_class_parameters_by_command() {
    let s = Scratch::of("pic_programmer", "027");
    let settings = "clearance=0.15 width=0.25 via=0.6/0.3 diffwidth=0.2 diffgap=0.15 viagap=0.5 microvia=0.3/0.1";
    let params = Params::new().text("name", "Bus").text("settings", settings);
    let out = parity_outcome(&s.board, "netclass.set", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "netclass.set", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let b = e.board().expect("board");
    let c = b.rules.netclasses().iter().find(|c| c.name == "Bus").expect("the class was created");
    let mm = ticad_model::units::mm_f64;
    assert_eq!(c.clearance, Some(mm(0.15)));
    assert_eq!(c.track_width, Some(mm(0.25)));
    assert_eq!((c.via_diameter, c.via_drill), (Some(mm(0.6)), Some(mm(0.3))));
    assert_eq!(c.diff_pair_width, Some(mm(0.2)));
    assert_eq!(c.diff_pair_gap, Some(mm(0.15)));
    assert_eq!(c.diff_pair_via_gap, Some(mm(0.5)));
    assert_eq!((c.microvia_diameter, c.microvia_drill), (Some(mm(0.3)), Some(mm(0.1))));
}

// req: REQ_RUL_028
#[test]
fn req_rul_028_add_net_to_second_class_by_command() {
    let s = Scratch::of("pic_programmer", "028");
    // The first class is set on a copy, which is saved next to the scratch board; the second
    // assignment then runs through the parity kit on that saved step.
    let step1 = s.file("step1.kicad_pcb");
    let mut e = open(&s.board);
    run(&mut e, "netclass.assign", Params::new().text("pattern", "/DATA-RB7").text("class", "Bus"));
    e.save(Some(&step1)).unwrap_or_else(|err| panic!("save step 1: {}", err.0));
    let params = Params::new().text("pattern", "/DATA-RB7").text("class", "Fast");
    let out = parity_outcome(&step1, "netclass.assign", params.clone());
    let mut f = open(&step1);
    run(&mut f, "netclass.assign", params);
    assert_eq!(rules_state(&f), out.rules, "the checked engine is the one the parity run compared");
    // The second class is added while the net keeps its first one.
    let got = classes_of_net(&f, "/DATA-RB7");
    assert!(got.contains(&"Bus".to_string()) && got.contains(&"Fast".to_string()), "classes of the net: {got:?}");
}

// req: REQ_RUL_029
#[test]
fn req_rul_029_assign_by_pattern_by_command() {
    let s = Scratch::of("pic_programmer", "029");
    let params = Params::new().text("pattern", "/CLOCK-*").text("class", "Clock");
    let out = parity_outcome(&s.board, "netclass.assign", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "netclass.assign", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    assert!(classes_of_net(&e, "/CLOCK-RB6").contains(&"Clock".to_string()));
    assert!(!classes_of_net(&e, "GND").contains(&"Clock".to_string()), "GND does not match /CLOCK-*");
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_set_pair_table_cell_by_command() {
    let s = Scratch::of("pic_programmer", "031");
    // A cell of the pair table is a clearance rule whose scopes name the two object types (KiCad's
    // A.Type / B.Type form). Both orders of the pair are one rule.
    let params = Params::new()
        .text("name", "track_via")
        .text("kind", "clearance")
        .text("scope_a", "A.Type == 'track'")
        .text("scope_b", "B.Type == 'via'")
        .text("values", "min=0.25");
    let out = parity_outcome(&s.board, "rule.add", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "rule.add", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let r = rules_of(&e).iter().find(|r| r.name == "track_via").cloned().expect("the cell is a rule");
    assert_eq!(r.kind, RuleKind::Clearance);
    assert!(r.condition.is_some(), "the cell's scopes are kept");
    assert_eq!(r.values.0.len(), 1, "one value set for the cell");
}

// req: REQ_BRD_156
#[test]
fn req_brd_156_restrict_component_side_by_command() {
    let s = Scratch::of("pic_programmer", "156");
    let mut e = open(&s.board);
    let (reference, fp) = first_footprint(&e);
    let params = Params::new()
        .text("name", "bottom_only")
        .text("kind", "allowed_side")
        .text("scope_a", &format!("A.Component == '{reference}'"))
        .text("scope_b", "-")
        .text("values", "bottom");
    let out = parity_outcome(&s.board, "rule.add", params.clone());
    run(&mut e, "rule.add", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let b = e.board().expect("board");
    let limits = Resolver::new(b).placement_limits(b, fp);
    assert!(limits.allows(Side::Bottom, 0.0), "the bottom side is allowed");
    assert!(!limits.allows(Side::Top, 0.0), "the top side is refused for {reference}");
}

// req: REQ_BRD_158
#[test]
fn req_brd_158_restrict_class_rotations_by_command() {
    let s = Scratch::of("pic_programmer", "158");
    let mut e = open(&s.board);
    let (reference, fp) = first_footprint(&e);
    let params = Params::new()
        .text("name", "right_angles")
        .text("kind", "allowed_rotation")
        .text("scope_a", &format!("A.Component == '{reference}'"))
        .text("scope_b", "-")
        .text("values", "0 90 180 270");
    let out = parity_outcome(&s.board, "rule.add", params.clone());
    run(&mut e, "rule.add", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let b = e.board().expect("board");
    let limits = Resolver::new(b).placement_limits(b, fp);
    assert!(limits.allows(Side::Top, 90.0) && limits.allows(Side::Top, 270.0), "right angles are allowed");
    assert!(!limits.allows(Side::Top, 45.0), "45 degrees is refused for {reference}");
}

// req: REQ_RUL_023
#[test]
fn req_rul_023_load_profile_by_command() {
    let s = Scratch::of("pic_programmer", "023");
    let profile = s.file("generic-class2.toml");
    std::fs::write(
        &profile,
        "name = \"generic-class2\"\ndescription = \"test profile\"\n\n[limits]\nmin_track = \"0.127mm\"\nmin_space = \"0.127mm\"\nmin_drill = \"0.2mm\"\n",
    )
    .expect("write the profile");
    let params = Params::new().text("file", profile.to_str().expect("utf-8 path"));
    let out = parity_outcome(&s.board, "rules.load_profile", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "rules.load_profile", params.clone());
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let loaded: Vec<String> = rules_of(&e).iter().map(|r| r.name.clone()).filter(|n| n.starts_with("profile:generic-class2:")).collect();
    assert_eq!(loaded.len(), 3, "one rule per limit: {loaded:?}");
    // Loading the same profile again replaces its rules; the board does not hold two copies.
    run(&mut e, "rules.load_profile", params);
    assert_eq!(rules_of(&e).iter().filter(|r| r.name.starts_with("profile:generic-class2:")).count(), 3);
}

// req: REQ_RUL_035
#[test]
fn req_rul_035_define_pair_from_two_nets_by_command() {
    let s = Scratch::of("pic_programmer", "035");
    let params = Params::new().text("name", "usb1").text("positive", "/DATA-RB7").text("negative", "/CLOCK-RB6");
    let out = parity_outcome(&s.board, "diffpair.define", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "diffpair.define", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let b = e.board().expect("board");
    let pair = ticad_model::diffpair::pair_of(b, "/CLOCK-RB6").expect("the negative net is in a pair");
    assert_eq!((pair.name.as_str(), pair.positive.as_str(), pair.negative.as_str()), ("usb1", "/DATA-RB7", "/CLOCK-RB6"));
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_define_net_group_by_command() {
    let s = Scratch::of("pic_programmer", "038");
    let params = Params::new().text("name", "dq").text("members", "/DATA-RB7,/CLOCK-RB6");
    let out = parity_outcome(&s.board, "netgroup.define", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "netgroup.define", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let g = e.board().expect("board").net_groups.group("dq").expect("group defined");
    assert_eq!(g.members, vec![Member::Net("/DATA-RB7".into()), Member::Net("/CLOCK-RB6".into())]);
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_define_pin_pair_by_command() {
    let s = Scratch::of("pic_programmer", "039");
    let pads = pads_on(&open(&s.board), "GND");
    assert!(pads.len() >= 2, "the GND net has two pads with UUIDs");
    let (a, b) = (format!("{}.{}", pads[0].0, pads[0].1), format!("{}.{}", pads[1].0, pads[1].1));
    let params = Params::new().text("name", "gnd_pair").text("net", "GND").text("from", &a).text("to", &b);
    let out = parity_outcome(&s.board, "pinpair.define", params.clone());
    let mut e = open(&s.board);
    run(&mut e, "pinpair.define", params);
    assert_eq!(rules_state(&e), out.rules, "the checked engine is the one the parity run compared");
    let p = ticad_rules::pinpair::find(e.board().expect("board"), "gnd_pair").expect("pin pair defined");
    assert_eq!(p.net, "GND");
}

#[test]
fn rule_edits_undo_and_rewrite_rule_file() {
    let s = Scratch::of("pic_programmer", "undo");
    let rule_file = s.file("pic_programmer.kicad_dru");
    let mut e = open(&s.board);
    let before = saved_bytes(&mut e);
    let before_rules = rules_state(&e);

    run(&mut e, "rule.add", Params::new().text("name", "fine_pitch").text("kind", "clearance").text("scope_a", "A.NetClass == 'fine'").text("values", "min=0.1"));
    run(&mut e, "rule.enable", Params::new().text("name", "fine_pitch").text("state", "off"));
    // Save onto the scratch copy: the rule file is written next to it.
    e.save(Some(&s.board)).unwrap_or_else(|err| panic!("save: {}", err.0));
    let text = std::fs::read_to_string(&rule_file).expect("the save wrote the rule file");
    assert!(text.contains("fine_pitch"), "the new rule is in the file on disk:\n{text}");
    assert!(!rules_of(&e).iter().find(|r| r.name == "fine_pitch").expect("in the model").enabled);
    let reopened = open(&s.board);
    assert!(rules_of(&reopened).iter().any(|r| r.name == "fine_pitch" && !r.enabled), "the file re-opens with the rule disabled");

    run(&mut e, "rule.remove", Params::new().text("name", "fine_pitch"));
    // Two edits, two undo steps back to the start.
    e.undo().expect("undo the removal");
    e.undo().expect("undo the disable");
    e.undo().expect("undo the addition");
    assert_eq!(rules_state(&e), before_rules, "the rule model is back to the start");
    assert_eq!(saved_bytes(&mut e), before, "the board is back to the start");
    e.save(Some(&s.board)).unwrap_or_else(|err| panic!("save after undo: {}", err.0));
    let after = std::fs::read_to_string(&rule_file).unwrap_or_default();
    assert!(!after.contains("fine_pitch"), "after undo and save the file no longer has the rule:\n{after}");
    let reopened = open(&s.board);
    assert!(rules_of(&reopened).iter().all(|r| r.name != "fine_pitch"), "the re-opened board has no fine_pitch rule");
    assert_eq!(rules_state(&reopened), before_rules, "the re-opened rules are the starting rules");
}

#[test]
fn rule_add_refuses_a_bad_scope_expression() {
    let s = Scratch::of("pic_programmer", "scope");
    let mut e = open(&s.board);
    let reg = ticad_edit::commands::registry();
    let bad = |scope_a: &str, scope_b: &str| {
        Params::new().text("name", "bad").text("kind", "clearance").text("scope_a", scope_a).text("scope_b", scope_b).text("values", "min=0.1")
    };
    // An unfinished scope: the position is where the expression ran out, in the argument typed.
    let reply = reg.invoke(&mut e, "rule.add", bad("A.NetClass ==", "-"));
    assert!(reply.is_error, "an unfinished scope is refused");
    assert_eq!(reply.text, "rule.add: scope_a: unexpected token None at position 13", "scope_a and its position are named");
    // A missing ')' in the second scope names scope_b and the position of the end of its text.
    let reply = reg.invoke(&mut e, "rule.add", bad("-", "(B.Via_Type == 'x'"));
    assert!(reply.is_error, "a missing parenthesis is refused");
    assert_eq!(reply.text, "rule.add: scope_b: expected ) at position 18", "scope_b and its position are named");
    assert!(rules_of(&e).iter().all(|r| r.name != "bad"), "a refused rule is not added");
}

/// The generic object commands reach the rule objects through their property tables (T1.144):
/// a rule, a net class, a differential pair and a net group are read and written by name, a
/// read-only property is refused, and a write reaches the same saved state in every front-end.
#[test]
fn object_commands_reach_rule_objects() {
    let s = Scratch::of("pic_programmer", "reflect");
    let mut e = open(&s.board);
    run(&mut e, "rule.add", Params::new().text("name", "fine_pitch").text("kind", "clearance").text("scope_a", "A.NetClass == 'fine'").text("values", "min=0.1"));
    run(&mut e, "netclass.set", Params::new().text("name", "Bus").text("settings", "width=0.25"));
    run(&mut e, "diffpair.define", Params::new().text("name", "usb1").text("positive", "/DATA-RB7").text("negative", "/CLOCK-RB6"));
    run(&mut e, "netgroup.define", Params::new().text("name", "dq").text("members", "/DATA-RB7,/CLOCK-RB6"));
    let step1 = s.file("step1.kicad_pcb");
    e.save(Some(&step1)).unwrap_or_else(|err| panic!("save: {}", err.0));

    // A rule's Enabled property, written through object.set on each front-end.
    let set = Params::new().text("target", "rule:fine_pitch").text("props", "Enabled=off");
    let out = parity_outcome(&step1, "object.set", set.clone());
    let mut f = open(&step1);
    run(&mut f, "object.set", set);
    assert_eq!(rules_state(&f), out.rules, "the checked engine is the one the parity run compared");
    assert!(rules_of(&f).iter().any(|r| r.name == "fine_pitch" && !r.enabled), "the rule is disabled");
    let got = run(&mut f, "object.get", Params::new().text("target", "rule:fine_pitch").text("prop", "Enabled"));
    assert!(got.contains("off") || got.contains("false"), "Enabled reads back as off: {got}");

    // A net class's width through the same commands, from the state the first write left (saved
    // as the next step, so the parity run starts where the checked engine is).
    let step2 = s.file("step2.kicad_pcb");
    f.save(Some(&step2)).unwrap_or_else(|err| panic!("save: {}", err.0));
    let set = Params::new().text("target", "netclass:Bus").text("props", "TrackWidth=0.3mm");
    let out = parity_outcome(&step2, "object.set", set.clone());
    let mut g = open(&step2);
    run(&mut g, "object.set", set);
    assert_eq!(rules_state(&g), out.rules, "the net class write matches the registry's state");
    let bus = g.board().expect("board").rules.netclasses().iter().find(|c| c.name == "Bus").expect("class").track_width;
    assert_eq!(bus, Some(ticad_model::units::mm_f64(0.3)));
    assert!(run(&mut g, "object.get", Params::new().text("target", "netclass:Bus").text("prop", "TrackWidth")).contains("0.3"));
    let mut f = g;

    // The pair and the group read by name, and their names are read-only.
    assert!(run(&mut f, "object.get", Params::new().text("target", "diffpair:usb1")).contains("Negative=/CLOCK-RB6"));
    assert!(run(&mut f, "object.get", Params::new().text("target", "netgroup:dq").text("prop", "Members")).contains("/DATA-RB7"));
    let reg = ticad_edit::commands::registry();
    let reply = reg.invoke(&mut f, "object.set", Params::new().text("target", "diffpair:usb1").text("props", "Positive=/X"));
    assert!(reply.is_error && reply.text.contains("read-only"), "a pair's positive net is read-only: {}", reply.text);
    let reply = reg.invoke(&mut f, "object.get", Params::new().text("target", "rule:nope"));
    assert!(reply.is_error, "an unknown rule object is refused");
}

/// A pin pair is read by name through object.get; its properties are read-only.
#[test]
fn object_commands_reach_pin_pairs() {
    let s = Scratch::of("pic_programmer", "pinobj");
    let mut e = open(&s.board);
    let pads = pads_on(&e, "GND");
    let (a, b) = (format!("{}.{}", pads[0].0, pads[0].1), format!("{}.{}", pads[1].0, pads[1].1));
    run(&mut e, "pinpair.define", Params::new().text("name", "gnd_pair").text("net", "GND").text("from", &a).text("to", &b));
    assert!(run(&mut e, "object.get", Params::new().text("target", "pinpair:gnd_pair")).contains("Net=GND"));
    assert_eq!(run(&mut e, "object.get", Params::new().text("target", "pinpair:gnd_pair").text("prop", "Net")), "GND");
    let reg = ticad_edit::commands::registry();
    let reply = reg.invoke(&mut e, "object.set", Params::new().text("target", "pinpair:gnd_pair").text("props", "Net=VCC"));
    assert!(reply.is_error && reply.text.contains("read-only"), "a pin pair's net is read-only: {}", reply.text);
    let reply = reg.invoke(&mut e, "object.get", Params::new().text("target", "pinpair:nope"));
    assert!(reply.is_error, "an unknown pin pair is refused");
}
