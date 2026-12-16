//! T3.017: `route.complete`, completion of the active route under the registry (REQ_RTE_023,
//! ARCH_ROUTE_003).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;

/// The net ripped up and re-routed, and the pad the route starts on.
const NET: &str = "/DATA-RB7";
const START: &str = "U1.5";

/// A temporary copy of the pic_programmer board (an edited board gets a journal beside it).
struct BoardCopy {
    dir: PathBuf,
    board: PathBuf,
}

impl BoardCopy {
    fn new(tag: &str) -> Option<BoardCopy> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        if !src.join("pic_programmer.kicad_pcb").exists() {
            eprintln!("corpus board not available, skipping");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("ticad-route-complete-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl"] {
            let f = src.join(format!("pic_programmer.{ext}"));
            if f.exists() {
                std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
            }
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        Some(BoardCopy { dir, board })
    }
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// An engine on a copy of the board with `NET` ripped up and a route begun at `START`.
fn begun(tag: &str, reg: &Arc<Registry>) -> Option<(BoardCopy, Engine)> {
    let tmp = BoardCopy::new(tag)?;
    let mut e = Engine::new();
    e.open(&tmp.board).unwrap();
    e.set_dispatch(reg.clone());
    e.route_image.enabled = false;
    e.route_image.terse = false;
    e.rip_net(NET).unwrap();
    e.route_begin(START, Some("F.Cu"), None, None).unwrap();
    Some((tmp, e))
}

fn unrouted(e: &Engine, net: &str) -> usize {
    let b = e.board().unwrap();
    let n = b.net(net).unwrap();
    e.connectivity().unwrap().ratsnest.iter().filter(|r| r.net == n).count()
}

// req: REQ_RTE_023
#[test]
fn req_rte_023_completes_to_target_when_path_exists() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let Some((_tmp, mut e)) = begun("ok", &reg) else { return };
    let before = unrouted(&e, NET);
    assert!(before > 0);
    let violations = e.drc_violations(None).unwrap().len();
    let target = ticad_edit::commands::route_auto::default_target(&e).unwrap();
    assert!(!target.starts_with(START), "the target is another pad: {target}");

    // No target: the nearest pad of the active connection.
    let r = reg.invoke(&mut e, "route.complete", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains(&format!("reached pad {target}")), "{}", r.text);
    let b = e.board().unwrap();
    let (fi, pi) = b.find_pad(&target).unwrap();
    assert_eq!(e.route.as_ref().unwrap().head, b.footprints[fi].pads[pi].pos, "the head is on the target pad");
    let r = reg.invoke(&mut e, "route.commit", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(unrouted(&e, NET), before - 1, "one connection fewer to route");
    assert!(e.drc_violations(None).unwrap().len() < violations, "the completed route adds no violation and removes an unconnected item");

    // An explicit target works the same way, and `route.auto` (tl `>>`) is unchanged.
    let Some((_tmp2, mut e2)) = begun("explicit", &reg) else { return };
    let r = reg.invoke(&mut e2, "route.complete", Params::new().text("target", &target));
    assert!(!r.is_error && r.text.contains(&format!("reached pad {target}")), "{}", r.text);
    let Some((_tmp3, mut e3)) = begun("auto", &reg) else { return };
    let r = ticad_dsl::exec_line(&mut e3, &format!(">> {target}")).unwrap().reply;
    assert!(!r.is_error && r.text.contains(&format!("reached pad {target}")), "{}", r.text);
}

// req: REQ_RTE_023
#[test]
fn req_rte_023_reports_no_path_and_keeps_session() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let Some((_tmp, mut e)) = begun("nopath", &reg) else { return };
    // Step out of the pad first, so the session has a route in progress to keep.
    let r = reg.invoke(&mut e, "route.to", Params::new().text("x", "188.73").text("y", "118"));
    assert!(!r.is_error, "{}", r.text);
    let route = e.route.as_ref().unwrap();
    let (head, layer, tracks) = (route.head, route.layer, route.tracks.len());

    // A point off the board can never be reached legally.
    let r = reg.invoke(&mut e, "route.complete", Params::new().text("target", "-50,-50"));
    assert!(r.is_error);
    assert!(r.text.starts_with("no legal path to -50,-50: "), "{}", r.text);
    assert!(r.text.contains("furthest point reached 188.73,118 mm on F.Cu"), "{}", r.text);
    assert!(r.text.contains("the route stays open"), "{}", r.text);
    let route = e.route.as_ref().expect("the route session is still open");
    assert_eq!((route.head, route.layer, route.tracks.len()), (head, layer, tracks), "the route is as it was");

    // It can go on from there.
    let r = reg.invoke(&mut e, "route.complete", Params::new());
    assert!(!r.is_error, "{}", r.text);

    // Without a route there is nothing to complete.
    let Some((_tmp2, mut e2)) = begun("none", &reg) else { return };
    e2.route_abort().unwrap();
    let r = reg.invoke(&mut e2, "route.complete", Params::new());
    assert!(r.is_error && r.text.contains("no active route"), "{}", r.text);
}

// req: REQ_RTE_023
#[test]
fn req_rte_023_same_board_by_registry_tl_mcp() {
    let reg = Arc::new(ticad_edit::commands::registry());
    let seed = || ticad_core::set_uuid_sequence(Some((0x7e57_0017, 0)));

    // Registry.
    let Some((_t1, mut e)) = begun("registry", &reg) else { return };
    seed();
    let r = reg.invoke(&mut e, "route.complete", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert!(!reg.invoke(&mut e, "route.commit", Params::new()).is_error);
    let by_registry = ticad_testkit::saved_bytes(&mut e);

    // tl.
    let Some((_t2, mut e)) = begun("tl", &reg) else { return };
    seed();
    let r = ticad_dsl::exec_line(&mut e, "route.complete").unwrap().reply;
    assert!(!r.is_error, "{}", r.text);
    assert!(!ticad_dsl::exec_line(&mut e, "route.commit").unwrap().reply.is_error);
    let by_tl = ticad_testkit::saved_bytes(&mut e);

    // MCP (the commands run on the engine thread: seed it there).
    let Some((_t3, e)) = begun("mcp", &reg) else { return };
    let handle = ticad_mcp::spawn_engine(e);
    handle.query(move |_| ticad_core::set_uuid_sequence(Some((0x7e57_0017, 0))));
    let server = ticad_mcp::TicadServer::shared(handle.clone());
    let empty = serde_json::Map::new();
    for tool in ["route_complete", "route_commit"] {
        let v = serde_json::to_value(server.call_generated(tool, Some(&empty)).unwrap_or_else(|| panic!("no MCP tool {tool}"))).unwrap();
        assert!(!v["isError"].as_bool().unwrap_or(false), "{tool}: {v}");
    }
    let by_mcp = ticad_testkit::handle_saved_bytes(&handle);
    let _ = handle.close_clean();
    ticad_core::set_uuid_sequence(None);

    assert!(by_tl == by_registry, "tl and registry boards differ");
    assert!(by_mcp == by_registry, "MCP and registry boards differ");
}
