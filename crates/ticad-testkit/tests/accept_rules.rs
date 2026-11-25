//! Acceptance tests for command rules, net classes, pairs and groups (T1.144). Each command runs
//! through the parity kit (registry, tl and MCP must save identical boards); the result is read
//! back from the saved bytes. Every test opens a copy of a corpus board in a temp directory that
//! its guard removes.

use std::path::{Path, PathBuf};

use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::netgroup::Member;
use ticad_rules::RuleSet;
use ticad_testkit::{corpus, parity, saved_bytes};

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

    /// Write saved bytes next to the copy and open them.
    fn reopen(&self, bytes: &[u8]) -> Engine {
        let p = self.dir.join("after.kicad_pcb");
        std::fs::write(&p, bytes).expect("write saved board");
        let mut e = Engine::new();
        e.open(&p).unwrap_or_else(|err| panic!("reopen: {}", err.0));
        e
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

// req: REQ_RUL_028
#[test]
fn req_rul_028_add_net_to_second_class_by_command() {
    let s = Scratch::of("pic_programmer", "028");
    // The command's effect through all three front-ends (net classes live in the project file, so
    // the check reads the open engine, not the saved board bytes).
    parity(&s.board, "netclass.assign", Params::new().text("pattern", "/DATA-RB7").text("class", "Fast"));
    let mut e = open(&s.board);
    run(&mut e, "netclass.assign", Params::new().text("pattern", "/DATA-RB7").text("class", "Bus"));
    run(&mut e, "netclass.assign", Params::new().text("pattern", "/DATA-RB7").text("class", "Fast"));
    // The second class is added while the net keeps its first one.
    let got = classes_of_net(&e, "/DATA-RB7");
    assert!(got.contains(&"Bus".to_string()) && got.contains(&"Fast".to_string()), "classes of the net: {got:?}");
}

// req: REQ_RUL_029
#[test]
fn req_rul_029_assign_by_pattern_by_command() {
    let s = Scratch::of("pic_programmer", "029");
    parity(&s.board, "netclass.assign", Params::new().text("pattern", "/CLOCK-*").text("class", "Clock"));
    let mut e = open(&s.board);
    run(&mut e, "netclass.assign", Params::new().text("pattern", "/CLOCK-*").text("class", "Clock"));
    assert!(classes_of_net(&e, "/CLOCK-RB6").contains(&"Clock".to_string()));
    assert!(!classes_of_net(&e, "GND").contains(&"Clock".to_string()), "GND does not match /CLOCK-*");
}

// req: REQ_RUL_035
#[test]
fn req_rul_035_define_pair_from_two_nets_by_command() {
    let s = Scratch::of("pic_programmer", "035");
    let bytes = parity(&s.board, "diffpair.define", Params::new().text("name", "usb1").text("positive", "/DATA-RB7").text("negative", "/CLOCK-RB6"));
    let reopened = s.reopen(&bytes);
    let b = reopened.board().expect("board");
    let pair = ticad_model::diffpair::pair_of(b, "/CLOCK-RB6").expect("the negative net is in a pair");
    assert_eq!((pair.name.as_str(), pair.positive.as_str(), pair.negative.as_str()), ("usb1", "/DATA-RB7", "/CLOCK-RB6"));
}

// req: REQ_RUL_038
#[test]
fn req_rul_038_define_net_group_by_command() {
    let s = Scratch::of("pic_programmer", "038");
    let bytes = parity(&s.board, "netgroup.define", Params::new().text("name", "dq").text("members", "/DATA-RB7,/CLOCK-RB6"));
    let reopened = s.reopen(&bytes);
    let g = reopened.board().expect("board").net_groups.group("dq").expect("group saved");
    assert_eq!(g.members, vec![Member::Net("/DATA-RB7".into()), Member::Net("/CLOCK-RB6".into())]);
}

// req: REQ_RUL_039
#[test]
fn req_rul_039_define_pin_pair_by_command() {
    let s = Scratch::of("pic_programmer", "039");
    let pads = pads_on(&open(&s.board), "GND");
    assert!(pads.len() >= 2, "the GND net has two pads with UUIDs");
    let (a, b) = (format!("{}.{}", pads[0].0, pads[0].1), format!("{}.{}", pads[1].0, pads[1].1));
    let bytes = parity(&s.board, "pinpair.define", Params::new().text("name", "gnd_pair").text("net", "GND").text("from", &a).text("to", &b));
    let reopened = s.reopen(&bytes);
    let p = ticad_rules::pinpair::find(reopened.board().expect("board"), "gnd_pair").expect("pin pair saved");
    assert_eq!(p.net, "GND");
}

#[test]
fn rule_edits_undo_and_rewrite_rule_file() {
    let s = Scratch::of("pic_programmer", "undo");
    let mut e = open(&s.board);
    let before = saved_bytes(&mut e);
    run(&mut e, "rule.add", Params::new().text("name", "fine_pitch").text("kind", "clearance").text("scope_a", "A.NetClass == 'fine'").text("values", "min=0.1"));
    let rules = |e: &Engine| RuleSet::parse(&e.board().expect("board").custom_rules);
    let r = rules(&e).iter().find(|r| r.name == "fine_pitch").cloned().expect("rule in the file");
    assert!(r.enabled && r.condition.is_some());
    run(&mut e, "rule.enable", Params::new().text("name", "fine_pitch").text("state", "off"));
    assert!(!rules(&e).iter().find(|r| r.name == "fine_pitch").expect("still there").enabled);
    run(&mut e, "rule.remove", Params::new().text("name", "fine_pitch"));
    assert!(rules(&e).iter().all(|r| r.name != "fine_pitch"));
    // Three edits, three undo steps: the board's bytes return to the original.
    for _ in 0..3 {
        e.undo().expect("undo");
    }
    assert_eq!(saved_bytes(&mut e), before);
}

#[test]
fn rule_add_refuses_a_bad_scope_expression() {
    let s = Scratch::of("pic_programmer", "scope");
    let mut e = open(&s.board);
    let reg = ticad_edit::commands::registry();
    let reply = reg.invoke(&mut e, "rule.add", Params::new().text("name", "bad").text("kind", "clearance").text("scope_a", "A.NetClass ==").text("values", "min=0.1"));
    assert!(reply.is_error, "an unfinished scope is refused");
    assert!(RuleSet::parse(&e.board().expect("board").custom_rules).iter().all(|r| r.name != "bad"));
}
