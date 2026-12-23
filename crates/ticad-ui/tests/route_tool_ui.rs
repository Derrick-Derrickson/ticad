//! UI input, keymap, and per-poll/on_command_result wiring tests for `RouteTool`
//! (T2.545, REQ_RTE_008).

mod common;

use std::time::{Duration, Instant};
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::tools::route::RouteTool;
use ticad_edit::Key as ToolKey;
use ticad_engine::command::{Params, Value};
use ticad_model::units::Point;
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::input::map_tool_key;
use ticad_ui::testkit::UiTestKit;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_ui_route_tool_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settle_async(kit: &mut UiTestKit) {
    let deadline = Instant::now() + Duration::from_secs(5);
    for i in 0..50 {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        let pending = kit.shell().state.editor.tools.has_pending_work();
        if i >= 6 && (!pending || Instant::now() >= deadline) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn press_canvas_key(kit: &mut UiTestKit, key: egui::Key) {
    kit.feed_event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    settle_async(kit);
}

fn active_route_tool(kit: &UiTestKit) -> &RouteTool {
    kit.shell()
        .state
        .editor
        .tools
        .active()
        .and_then(|t| t.as_any())
        .and_then(|a| a.downcast_ref::<RouteTool>())
        .expect("active tool must be RouteTool")
}

// req: REQ_RTE_008
#[test]
fn route_tool_ui_keymap_and_poll_wiring_stay_in_sync() {
    let dir = TempDir::new("wiring");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let mut eng = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    eng.save(Some(&pcb_path)).unwrap();

    let mut kit = UiTestKit::with_corpus_board(&pcb_path, [1280, 800])
        .expect("headless UiTestKit opens board");
    let lp_reply = kit.shell().state.handle.invoke_wait(
        "route.layer_pair",
        Params::new()
            .text("name", "sig")
            .text("a", "F.Cu")
            .text("b", "B.Cu"),
    );
    assert!(!lp_reply.is_error, "route.layer_pair failed: {}", lp_reply.text);
    let up_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.use_pair", Params::new().text("name", "sig"));
    assert!(!up_reply.is_error, "route.use_pair failed: {}", up_reply.text);
    settle_async(&mut kit);

    // Activate RouteTool and start routing on pad U1.1.
    let snap = kit.shell().state.snapshot.clone().expect("snapshot");
    let (fi, pi) = snap.board.find_pad("U1.1").expect("U1.1");
    let start_pt = snap.board.footprints[fi].pads[pi].pos;
    kit.shell_mut()
        .state
        .editor
        .activate_tool(Box::new(RouteTool::new(AppearanceHandle::default())), &snap);
    let begin_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.begin", Params::new().text("from", "U1.1"));
    assert!(!begin_reply.is_error, "route.begin failed: {}", begin_reply.text);
    assert!(
        kit.shell().state.handle.active_route().is_some(),
        "engine handle must have active_route after route.begin"
    );
    settle_async(&mut kit);

    assert!(
        active_route_tool(&kit).route().is_some(),
        "RouteTool session must be active after route.begin"
    );

    // 1. Pressing 'W' in the real UI keymap path cycles conflict mode and syncs to RouteTool.
    let initial_mode = kit.shell().state.handle.route_settings().conflict_mode;
    press_canvas_key(&mut kit, egui::Key::W);
    let after_w_mode = kit.shell().state.handle.route_settings().conflict_mode;
    assert_ne!(after_w_mode, initial_mode, "W must cycle engine conflict mode");
    assert_eq!(
        active_route_tool(&kit).conflict_mode(),
        after_w_mode,
        "per-poll route_settings sync must update RouteTool conflict mode"
    );

    // 2. Pressing '/' in the real UI keymap path toggles posture and syncs to RouteTool.
    press_canvas_key(&mut kit, egui::Key::Slash);
    assert!(
        active_route_tool(&kit)
            .route()
            .expect("active route")
            .has_manual_posture(),
        "'/' via keymap must toggle posture on engine and sync to RouteTool"
    );

    // 3. External `route.to` + pressing 'V' in the real UI keymap path invokes `route.via` and resyncs layer & vias.
    let seg_pt = Point::mm(ticad_model::to_mm(start_pt.x), 25.0);
    let to_reply = kit.shell().state.handle.invoke_wait(
        "route.to",
        Params::new()
            .with("x", Value::Length(seg_pt.x))
            .with("y", Value::Length(seg_pt.y)),
    );
    assert!(!to_reply.is_error, "route.to failed: {}", to_reply.text);
    settle_async(&mut kit);
    assert_eq!(active_route_tool(&kit).route().unwrap().head, seg_pt);

    let initial_layer = active_route_tool(&kit).route().unwrap().layer;
    press_canvas_key(&mut kit, egui::Key::V);
    let via_deadline = Instant::now() + Duration::from_secs(2);
    while kit
        .shell()
        .state
        .handle
        .active_route()
        .is_some_and(|r| r.vias.is_empty())
        && Instant::now() < via_deadline
    {
        std::thread::sleep(Duration::from_millis(5));
        settle_async(&mut kit);
    }
    let eng_route = kit
        .shell()
        .state
        .handle
        .active_route()
        .expect("engine active route");
    let tool_route = active_route_tool(&kit).route().expect("tool active route");
    assert_ne!(eng_route.layer, initial_layer, "route.via must switch layer");
    assert_eq!(tool_route.layer, eng_route.layer);
    assert_eq!(tool_route.vias.len(), eng_route.vias.len());
    assert_eq!(tool_route.vias.len(), 1);

    // 4. Backspace (`tool.back`) falls through to engine and resyncs.
    press_canvas_key(&mut kit, egui::Key::Backspace);
    let back_deadline = Instant::now() + Duration::from_secs(2);
    while kit
        .shell()
        .state
        .handle
        .active_route()
        .is_some_and(|r| !r.vias.is_empty())
        && Instant::now() < back_deadline
    {
        std::thread::sleep(Duration::from_millis(5));
        settle_async(&mut kit);
    }
    let eng_after_back = kit.shell().state.handle.active_route().unwrap();
    let tool_after_back = active_route_tool(&kit).route().unwrap();
    assert_eq!(tool_after_back.head, eng_after_back.head);
    assert_eq!(tool_after_back.layer, eng_after_back.layer);
    assert_eq!(tool_after_back.vias.len(), 0);
    assert_eq!(tool_after_back.tracks.len(), eng_after_back.tracks.len());
    assert_eq!(tool_after_back.tracks.len(), 1);
}

#[test]
fn map_tool_key_forwards_char_keys_when_unbound() {
    assert_eq!(map_tool_key(egui::Key::W), Some(ToolKey::Char('w')));
    assert_eq!(map_tool_key(egui::Key::Slash), Some(ToolKey::Char('/')));
    assert_eq!(map_tool_key(egui::Key::V), Some(ToolKey::Char('v')));
    assert_eq!(map_tool_key(egui::Key::U), Some(ToolKey::Char('u')));
    assert_eq!(map_tool_key(egui::Key::Period), Some(ToolKey::Char('.')));
}

fn click_in_toolbox(kit: &mut UiTestKit, name: &str) {
    let toolbox = kit.regions().toolbox.expect("toolbox region");
    let node = kit
        .find_all_by_name(name)
        .into_iter()
        .find(|n| n.bounds.is_some_and(|b| toolbox.intersects(b)))
        .unwrap_or_else(|| panic!("missing '{name}' in toolbox {toolbox:?}"));
    let bounds = node.bounds.expect("toolbox button bounds");
    kit.click_pos(bounds.center());
}

#[test]
fn interactive_route_tool_activates_from_ui() {
    let dir = TempDir::new("activate_ui");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let mut eng = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "1"), ("U2", "1")])
        .build();
    eng.save(Some(&pcb_path)).unwrap();

    let mut kit = UiTestKit::with_corpus_board(&pcb_path, [1280, 800])
        .expect("headless UiTestKit opens board");
    kit.render_initial();

    // Toolbox contains Select, Move, Route, Draw and clicking Route activates RouteTool.
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("select"));
    click_in_toolbox(&mut kit, "Route");
    settle_async(&mut kit);
    assert_eq!(
        kit.shell().state.editor.active_tool_id(),
        Some("route"),
        "clicking Route in toolbox must activate RouteTool"
    );

    // Clicking Draw in toolbox activates DrawTool.
    click_in_toolbox(&mut kit, "Draw");
    settle_async(&mut kit);
    assert_eq!(
        kit.shell().state.editor.active_tool_id(),
        Some("draw"),
        "clicking Draw in toolbox must activate DrawTool"
    );

    // Clicking Move in toolbox activates MoveTool.
    click_in_toolbox(&mut kit, "Move");
    settle_async(&mut kit);
    assert_eq!(
        kit.shell().state.editor.active_tool_id(),
        Some("move"),
        "clicking Move in toolbox must activate MoveTool"
    );

    // Pressing 'X' on the canvas activates RouteTool via keymap.
    click_in_toolbox(&mut kit, "Select");
    settle_async(&mut kit);
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("select"));
    let rect = kit.regions().canvas.expect("canvas rect");
    kit.click_pos(rect.center());
    press_canvas_key(&mut kit, egui::Key::X);
    assert_eq!(
        kit.shell().state.editor.active_tool_id(),
        Some("route"),
        "pressing X on canvas must activate RouteTool"
    );
}

#[test]
fn route_pair_from_the_menu_routes_both_legs_on_the_canvas() {
    let dir = TempDir::new("pair");
    let pcb_path = dir.0.join("board.kicad_pcb");
    let mut eng = BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, 40.0)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
        .build();
    eng.save(Some(&pcb_path)).unwrap();

    let mut kit = UiTestKit::with_corpus_board(&pcb_path, [1280, 800])
        .expect("headless UiTestKit opens board");
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    let reply = kit.shell().state.handle.invoke_wait(
        "netclass.set",
        Params::new().text("name", "DP").text("settings", settings),
    );
    assert!(!reply.is_error, "netclass.set failed: {}", reply.text);
    settle_async(&mut kit);

    // The menu and palette send `route.pair` with no pad: the route tool opens in pair mode.
    kit.shell_mut().state.send_command("route.pair", Params::new());
    settle_async(&mut kit);
    assert!(active_route_tool(&kit).pair_mode());
    assert!(kit.shell().state.handle.active_pair_route().is_none());

    // A pair started elsewhere reaches the tool through the per-poll sync.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.pair", Params::new().text("from", "J1.1"));
    assert!(!reply.is_error, "route.pair failed: {}", reply.text);
    let reply = kit.shell().state.handle.invoke_wait(
        "route.to",
        Params::new()
            .with("x", Value::Length(Point::mm(30.0, 40.0).x))
            .with("y", Value::Length(Point::mm(30.0, 40.0).y)),
    );
    assert!(!reply.is_error, "route.to failed: {}", reply.text);
    settle_async(&mut kit);
    let head = |kit: &UiTestKit| active_route_tool(kit).pair_route().map(|p| p.head());
    assert_eq!(head(&kit), Some(Point::mm(30.0, 40.0)));

    // 'V' is the route via, not the view's layer-pair toggle, and Backspace takes it back.
    let vias = |kit: &UiTestKit| {
        active_route_tool(kit)
            .pair_route()
            .map_or(0, |p| p.routes().iter().map(|r| r.vias.len()).sum())
    };
    press_canvas_key(&mut kit, egui::Key::V);
    let deadline = Instant::now() + Duration::from_secs(5);
    while vias(&kit) != 2 && Instant::now() < deadline {
        settle_async(&mut kit);
    }
    assert_eq!(vias(&kit), 2);
    press_canvas_key(&mut kit, egui::Key::Backspace);
    let deadline = Instant::now() + Duration::from_secs(5);
    while vias(&kit) != 0 && Instant::now() < deadline {
        settle_async(&mut kit);
    }
    assert_eq!(vias(&kit), 0);
    assert_eq!(head(&kit), Some(Point::mm(30.0, 40.0)));
}
