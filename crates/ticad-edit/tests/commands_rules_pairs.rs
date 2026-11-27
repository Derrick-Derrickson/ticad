//! Clearance-pair and matched-group commands through the full registry (REQ_RUL_031, REQ_RTE_069):
//! set and clear the object-pair table, define and delete matched groups, and report a tolerance
//! check. Every change is one undo step, and the file round trip keeps the new data. The corpus
//! board is only read; the tests that save copy it into a temporary directory first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::ops::Op;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::netgroup::{Measure, Reference};

fn corpus_dir() -> PathBuf {
    let rel = "corpus/boards/pic_programmer";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.is_dir()).expect("corpus board not found")
}

/// A temporary directory holding a copy of the corpus board (and its project file), removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn copy_of_board(tag: &str) -> (Scratch, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ticad-rules-pairs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch directory");
        let guard = Scratch(dir.clone());
        let src = corpus_dir();
        for f in ["pic_programmer.kicad_pcb", "pic_programmer.kicad_pro"] {
            std::fs::copy(src.join(f), dir.join(f)).expect("copy corpus file");
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        (guard, board)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine_on(board: &Path) -> Engine {
    let mut e = Engine::new();
    e.open(board).unwrap();
    e.set_dispatch(Arc::new(registry()));
    e
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) -> Reply {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    e.invoke(id, p)
}

fn ok(r: &Reply) {
    assert!(!r.is_error, "{}", r.text);
}

/// Two nets of the corpus board, each with at least one pad (for a net group).
fn two_nets(e: &Engine) -> (String, String) {
    let b = e.board().unwrap();
    let mut names: Vec<String> = Vec::new();
    for f in b.footprints.iter() {
        for p in f.pads.iter() {
            let n = b.net_name(p.net);
            if !n.is_empty() && !n.starts_with("unconnected-") && !names.iter().any(|x| x == n) {
                names.push(n.to_owned());
            }
        }
    }
    assert!(names.len() >= 2, "the corpus board has two named nets");
    (names[0].clone(), names[1].clone())
}

/// The violation count of a DRC run on the open board (the first number of the report).
fn drc_count(e: &mut Engine) -> usize {
    let text = e.drc(None, 100_000).map_err(|x| x.0).expect("drc runs");
    let n = text.strip_prefix("DRC ").and_then(|t| t.split(' ').next()).expect("a DRC report");
    n.parse().expect("a violation count")
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_clearance_pair_set_by_command_changes_drc() {
    let (_guard, board) = Scratch::copy_of_board("drc");
    let mut e = engine_on(&board);
    // The net classes of the corpus board set their own clearances, and a net class outranks the
    // pair table (precedence: custom rules, net class, pair table, board default). The temporary
    // copy clears them so that the pair cell is the value in force.
    let mut classes = e.board().unwrap().rules.netclasses().to_vec();
    classes.iter_mut().for_each(|c| c.clearance = None);
    let net_to_class = e.board().unwrap().rules.net_to_class().clone();
    e.apply(vec![Op::SetNetclasses { classes, net_to_class }]).map_err(|x| x.0).unwrap();
    let before = drc_count(&mut e);

    // A 5 mm track-to-track clearance is far above the gaps on the board, so DRC must now report more.
    ok(&call(&mut e, "clearance.set_pair", &[("a", "track"), ("b", "track"), ("mm", "5")]));
    assert_eq!(e.board().unwrap().rules.clearance_pairs, vec![("track".to_string(), "track".to_string(), 5_000_000)]);
    let with_pair = drc_count(&mut e);
    assert!(with_pair > before, "the 5 mm cell must add violations: {before} -> {with_pair}");

    // One command, one undo step: undo restores the empty table and the original report.
    e.undo().map_err(|x| x.0).unwrap();
    assert!(e.board().unwrap().rules.clearance_pairs.is_empty());
    assert_eq!(drc_count(&mut e), before);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_clearance_pair_set_by_command_round_trips_through_save() {
    let (_guard, board) = Scratch::copy_of_board("save");
    let mut e = engine_on(&board);
    ok(&call(&mut e, "clearance.set_pair", &[("a", "smd_pad"), ("b", "zone"), ("mm", "0.25")]));
    ok(&call(&mut e, "clearance.set_pair", &[("a", "track"), ("b", "via"), ("mm", "0.3")]));
    // Setting the same unordered pair again replaces its cell rather than adding one.
    ok(&call(&mut e, "clearance.set_pair", &[("a", "via"), ("b", "track"), ("mm", "0.35")]));
    ok(&call(&mut e, "clearance.clear_pair", &[("a", "smd_pad"), ("b", "zone")]));
    e.save(None).map_err(|x| x.0).unwrap();

    let re = engine_on(&board);
    assert_eq!(re.board().unwrap().rules.clearance_pairs, vec![("via".to_string(), "track".to_string(), 350_000)]);
    let saved = std::fs::read_to_string(board.with_extension("kicad_pro")).unwrap();
    assert!(saved.contains("\"clearance_pairs\""), "the project file carries the table");
}

// req: REQ_RTE_069
#[test]
fn req_rte_069_matched_group_by_command_reports_tolerance() {
    let (_guard, board) = Scratch::copy_of_board("matched");
    let mut e = engine_on(&board);
    let (n1, n2) = two_nets(&e);
    let members = format!("{n1},{n2}");
    ok(&call(&mut e, "netgroup.define", &[("name", "bus"), ("members", members.as_str())]));

    // Longest-member form: 0.5 mm tolerance on length.
    ok(&call(&mut e, "matched.set", &[("group", "bus"), ("measure", "length"), ("reference", "longest"), ("tolerance", "0.5")]));
    let m = e.board().unwrap().net_groups.matched[0].clone();
    assert_eq!((m.group.as_str(), m.measure, m.reference, m.tolerance), ("bus", Measure::Length, Reference::Longest, 500_000));

    // Lengths 10.0, 10.4, 9.0 mm: the longest is the reference, so 9.0 is outside the 0.5 mm band.
    let r = call(&mut e, "matched.check", &[("group", "bus"), ("values", "10.0,10.4,9.0")]);
    ok(&r);
    assert_eq!(r.text.matches("outside").count(), 1, "one member is outside: {}", r.text);
    assert_eq!(r.text.matches("within").count(), 2, "two members are within: {}", r.text);

    // Target form, then edit (set again) and delete. Each is one undo step.
    ok(&call(&mut e, "matched.set", &[("group", "bus"), ("measure", "delay"), ("reference", "120"), ("tolerance", "5")]));
    let m = e.board().unwrap().net_groups.matched[0].clone();
    assert_eq!((m.measure, m.reference, m.tolerance), (Measure::Delay, Reference::Target(120), 5));
    e.undo().map_err(|x| x.0).unwrap();
    assert_eq!(e.board().unwrap().net_groups.matched[0].tolerance, 500_000);
    ok(&call(&mut e, "matched.delete", &[("group", "bus")]));
    assert!(e.board().unwrap().net_groups.matched.is_empty());
    e.undo().map_err(|x| x.0).unwrap();

    // The matched group is saved with the board and reads back unchanged.
    e.save(None).map_err(|x| x.0).unwrap();
    let re = engine_on(&board);
    assert_eq!(re.board().unwrap().net_groups.matched, vec![m_longest(0.5)]);
}

fn m_longest(tol_mm: f64) -> ticad_model::netgroup::MatchedGroup {
    ticad_model::netgroup::MatchedGroup {
        group: "bus".into(),
        measure: Measure::Length,
        reference: Reference::Longest,
        tolerance: ticad_model::units::mm_f64(tol_mm),
    }
}
