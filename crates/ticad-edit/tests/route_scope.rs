//! `route.auto scope=` and `route.selected` on a corpus board (T3.018).
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};

fn engine() -> Engine {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // The corpus is not tracked: a worktree finds it in the main checkout.
    let path = [here.join("../..").join(rel), here.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()).expect("corpus board not found");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(commands::registry()));
    e.open(&path).unwrap();
    let r = e.invoke("route.unroute", Params::new().text("scope", "board"));
    assert!(!r.is_error, "{}", r.text);
    e
}

fn line(e: &mut Engine, l: &str) -> Reply {
    ticad_dsl::exec_line_mode(e, l, false).expect("a command line").reply
}

fn track_nets(e: &Engine) -> BTreeSet<String> {
    let b = e.board().unwrap();
    b.tracks.iter().map(|t| b.net_name(t.net).to_owned()).collect()
}

/// A net with exactly two pads, and those pads as "REF.PAD".
fn two_pad_net(e: &Engine) -> (String, String, String) {
    let b = e.board().unwrap();
    for name in b.nets.iter().filter(|n| !n.is_empty()) {
        let id = b.net(name).unwrap();
        let pads: Vec<String> = b.footprints.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == id).map(|p| format!("{}.{}", f.reference, p.number))).collect();
        if pads.len() == 2 {
            return (name.clone(), pads[0].clone(), pads[1].clone());
        }
    }
    panic!("no net with two pads");
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_route_auto_scope_is_one_undoable_change() {
    let mut e = engine();
    let (net, _, _) = two_pad_net(&e);
    assert!(track_nets(&e).is_empty());
    let history = e.s().unwrap().history().len();
    let r = line(&mut e, &format!("route.auto scope=net:{net}"));
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains("routed 1, failed 0, ripped up 0 tracks and 0 vias"), "{}", r.text);
    assert_eq!(track_nets(&e), BTreeSet::from([net]));
    assert_eq!(e.s().unwrap().history().len(), history + 1);
    assert!(!line(&mut e, "undo").is_error);
    assert!(track_nets(&e).is_empty());
}

// req: REQ_RTE_027
#[test]
fn req_rte_027_route_selected_takes_the_selection() {
    let mut e = engine();
    let (net, a, z) = two_pad_net(&e);
    let r = line(&mut e, &format!("route.selected {a}-{z}"));
    assert!(!r.is_error && r.text.contains("routed 1, failed 0"), "{}", r.text);
    assert_eq!(track_nets(&e), BTreeSet::from([net]));
    assert!(!line(&mut e, "undo").is_error);

    let reference = a.split('.').next().unwrap();
    let uuid = e.board().unwrap().footprints.iter().find(|f| f.reference == reference).unwrap().uuid.clone();
    let r = e.invoke("select.set", Params::new().text("items", &uuid));
    assert!(!r.is_error, "{}", r.text);
    let r = line(&mut e, "route.selected");
    assert!(!r.is_error && r.text.starts_with("route.selected in "), "{}", r.text);
    assert!(!track_nets(&e).is_empty(), "{}", r.text);
}

#[test]
fn route_auto_refuses_an_unclear_request() {
    let mut e = engine();
    for (l, why) in [
        ("route.auto", "needs a target"),
        ("route.auto R1.1 scope=all", "not both"),
        ("route.auto R1.1 rip=false", "applies to scope="),
        ("route.auto scope=net:nothing", "no net 'nothing'"),
        ("route.auto scope=bogus", "unknown scope"),
        ("route.selected", "nothing is selected"),
    ] {
        let r = line(&mut e, l);
        assert!(r.is_error && r.text.contains(why), "{l}: {}", r.text);
    }
    assert!(track_nets(&e).is_empty());
}

// req: REQ_RTE_027
#[test]
fn req_rte_027_route_selected_passes_over_other_selected_objects() {
    let mut e = engine();
    let (net, a, _) = two_pad_net(&e);
    let reference = a.split('.').next().unwrap();
    let b = e.board().unwrap();
    let footprint = b.footprints.iter().find(|f| f.reference == reference).unwrap().uuid.clone();
    let graphic = b.graphics.iter().next().expect("a board graphic").uuid.clone();
    let r = e.invoke("select.set", Params::new().text("items", &format!("{graphic} {footprint}")));
    assert!(!r.is_error, "{}", r.text);
    let r = line(&mut e, "route.selected");
    assert!(!r.is_error && !r.text.contains("routed 0,"), "{}", r.text);
    assert!(track_nets(&e).contains(&net), "{}", r.text);
}

#[test]
fn route_auto_takes_a_very_long_time_budget() {
    let mut e = engine();
    let (net, _, _) = two_pad_net(&e);
    let r = e.invoke("route.auto", Params::new().text("scope", &format!("net:{net}")).with("seconds", ticad_engine::command::Value::Num(1e300)));
    assert!(!r.is_error && r.text.contains("routed 1, failed 0"), "{}", r.text);
}
