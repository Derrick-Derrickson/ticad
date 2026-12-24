//! Menubar, toolbars, toolbox, context menus, and tooltips tests
//! (T2.032, REQ_UI_195, REQ_UI_268, UIG-007..011, UIG-035, UIG-038, UIG-067, UIG-118..120).

mod common;

use std::collections::HashMap;
use std::time::Duration;
use ticad_edit::context::SelectionState;
use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
use ticad_edit::{CommandSpec, ContextSpec, MenuModel, Node, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::units::Point;
use ticad_ui::menus::{
    GUIDE_MENUS, ToolEntry, ToolStage, command_tooltip, format_tooltip_text, normalize_guide_menus,
};
use ticad_ui::app::HeadlessShell;
use ticad_ui::testkit::UiTestKit;

fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn right_click(kit: &mut UiTestKit, pos: egui::Pos2) {
    kit.feed_event(egui::Event::PointerMoved(pos));
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

fn hover_at(kit: &mut UiTestKit, pos: egui::Pos2) {
    kit.feed_event(egui::Event::PointerMoved(pos));
    kit.step_frames(4);
}

fn count_commands_in_tree(nodes: &[Node], counts: &mut HashMap<String, usize>) {
    for node in nodes {
        match node {
            Node::Command(id) => *counts.entry(id.clone()).or_insert(0) += 1,
            Node::Menu { children, .. } => count_commands_in_tree(children, counts),
            Node::Separator => {}
        }
    }
}

fn collect_menu_texts(kit: &UiTestKit) -> Vec<String> {
    kit.widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect()
}

struct DummyRouteTool;

impl Tool for DummyRouteTool {
    fn id(&self) -> &str {
        "route"
    }

    fn title(&self) -> &str {
        "Route"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &ticad_core::Snapshot) -> ToolStep {
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }
}

fn register_test_context_commands(reg: &mut Registry) {
    let mut track_cmd = CommandSpec::new("test.track_action", "Inspect Track");
    track_cmd.description = "Inspect the track under the cursor.".into();
    track_cmd.keywords = vec!["track".into()];
    track_cmd.menu = Some("Route/Inspect Track".into());
    track_cmd.example = Some("test.track_action".into());
    track_cmd.read_only = true;
    track_cmd.context = Some(ContextSpec {
        cursor_kinds: vec!["track".into()],
        selection_kinds: vec![],
        selection: SelectionState::Any,
        tools: vec![],
    });
    reg.register(track_cmd, Box::new(|_, _| Reply::text("ok")))
        .expect("register test.track_action");

    let mut fp_cmd = CommandSpec::new("test.footprint_action", "Align Footprint");
    fp_cmd.description = "Align the selected footprint.".into();
    fp_cmd.keywords = vec!["footprint".into()];
    fp_cmd.menu = Some("Place/Align Footprint".into());
    fp_cmd.example = Some("test.footprint_action".into());
    fp_cmd.read_only = true;
    fp_cmd.context = Some(ContextSpec {
        cursor_kinds: vec![],
        selection_kinds: vec!["footprint".into()],
        selection: SelectionState::NonEmpty,
        tools: vec![],
    });
    reg.register(fp_cmd, Box::new(|_, _| Reply::text("ok")))
        .expect("register test.footprint_action");

    let mut route_cmd = CommandSpec::new("test.route_action", "Switch Route Posture");
    route_cmd.description = "Switch the active route corner posture.".into();
    route_cmd.keywords = vec!["route".into()];
    route_cmd.menu = Some("Route/Switch Route Posture".into());
    route_cmd.example = Some("test.route_action".into());
    route_cmd.read_only = true;
    route_cmd.context = Some(ContextSpec {
        cursor_kinds: vec![],
        selection_kinds: vec![],
        selection: SelectionState::Any,
        tools: vec!["route".into()],
    });
    reg.register(route_cmd, Box::new(|_, _| Reply::text("ok")))
        .expect("register test.route_action");
}

fn register_test_tooltip_command(reg: &mut Registry) {
    let mut cmd = CommandSpec::new("test.tip_action", "Run Tip Action");
    cmd.description = "Perform the test tooltip action.".into();
    cmd.keywords = vec!["tip".into(), "test".into()];
    cmd.menu = Some("Tools/Run Tip Action".into());
    cmd.toolbar = Some("test".into());
    cmd.bindings = vec!["Ctrl+Shift+T".into()];
    cmd.example = Some("test.tip_action".into());
    cmd.read_only = true;
    reg.register(cmd, Box::new(|_, _| Reply::text("ok")))
        .expect("register test.tip_action");
}

#[test]
fn menubar_has_guide_menus_in_order() {
    let reg = ticad_edit::commands::registry();
    let model = MenuModel::new(&reg);
    let normalized = normalize_guide_menus(model.tree());
    let names: Vec<&str> = normalized
        .iter()
        .filter_map(|n| match n {
            Node::Menu { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(names, GUIDE_MENUS);

    // Also verify in the real shell UI that all 9 menus appear in left-to-right order,
    // and hiding the menubar shows the trailing menu button on the toolbar (UIG-010).
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    let mut prev_x = -1.0f32;
    for title in GUIDE_MENUS {
        // The Route menu's name differs from the toolbox's Route tool (UIG-131).
        let published = if title == "Route" { "Route menu" } else { title };
        let node = kit
            .find_by_name(published)
            .unwrap_or_else(|| panic!("top-level menu {title:?} missing from menubar"));
        let bounds = node.bounds.expect("menu button has bounds");
        assert!(
            bounds.left() >= prev_x,
            "menu {title:?} at x={} is not after previous x={prev_x}",
            bounds.left()
        );
        prev_x = bounds.right();
    }

    // Hide menubar -> menubar region disappears and toolbar shows trailing Menu button.
    kit.shell_mut().menubar_visible = false;
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(10.0, 10.0)));
    kit.settle();
    assert!(
        kit.regions().menubar.is_none(),
        "hidden menubar must not occupy menubar region"
    );
    let menu_btn = kit
        .find_by_name("Menu")
        .expect("hidden menubar must show Menu button on toolbar");
    let toolbar_rect = kit.regions().toolbar.expect("toolbar region present");
    let btn_bounds = menu_btn.bounds.expect("Menu button bounds");
    assert!(
        toolbar_rect.intersects(btn_bounds),
        "Menu button {btn_bounds:?} must sit inside toolbar {toolbar_rect:?}"
    );
}

#[test]
fn every_registry_command_is_in_exactly_one_menu() {
    let reg = ticad_edit::commands::registry();
    let model = MenuModel::new(&reg);
    let normalized = normalize_guide_menus(model.tree());

    assert_eq!(normalized.len(), GUIDE_MENUS.len());
    let mut counts: HashMap<String, usize> = HashMap::new();
    for top in &normalized {
        assert!(matches!(top, Node::Menu { .. }));
        count_commands_in_tree(std::slice::from_ref(top), &mut counts);
    }

    for spec in reg.iter() {
        let c = counts.get(&spec.id).copied().unwrap_or(0);
        assert_eq!(
            c, 1,
            "command '{}' appears {c} times in menubar (expected exactly 1)",
            spec.id
        );
    }
}

#[test]
fn disabled_command_shows_reason() {
    let mut reg = ticad_edit::commands::registry();
    let mut disabled_cmd = CommandSpec::new("test.disabled_action", "Disabled Action");
    disabled_cmd.description = "Action disabled for testing.".into();
    disabled_cmd.keywords = vec!["disabled".into()];
    disabled_cmd.menu = Some("Tools/Disabled Action".into());
    disabled_cmd.toolbar = Some("test".into());
    disabled_cmd.example = Some("test.disabled_action".into());
    disabled_cmd.read_only = true;
    reg.register_with(
        disabled_cmd,
        Box::new(|_, _| Reply::text("ok")),
        Some(Box::new(|_| Err("No board is open".into()))),
    )
    .expect("register disabled command");

    let mut engine = Engine::new();
    engine.set_dispatch(std::sync::Arc::new(reg));
    let dispatcher = engine.dispatcher();
    let reg_ref = dispatcher
        .as_ref()
        .and_then(|d| d.as_any().downcast_ref::<Registry>())
        .expect("registry dispatcher");

    let tip = command_tooltip(reg_ref, &engine, "test.disabled_action")
        .expect("tooltip exists for disabled command");
    assert_eq!(tip.disabled_reason.as_deref(), Some("No board is open"));
    let text = format_tooltip_text(&tip);
    assert!(
        text.contains("No board is open"),
        "formatted tooltip {text:?} must include disabled reason"
    );

    // Also verify in the real UI: disabled command is present (not hidden) in toolbar & menu,
    // marked disabled in AccessKit, and hovering it shows its disabled reason.
    let mut kit = UiTestKit::with_engine(engine, UiTestKit::DEFAULT_SIZE)
        .expect("UiTestKit starts with custom engine");
    kit.render_initial();

    let tb_node = kit
        .find_by_name("Disabled Action")
        .expect("disabled command must be shown (not hidden) in toolbar");
    assert!(
        tb_node.disabled,
        "toolbar button for disabled command must be marked disabled"
    );
    let tb_bounds = tb_node.bounds.expect("disabled toolbar button bounds");
    hover_at(&mut kit, tb_bounds.center());
    let hovered_tip = kit
        .shell()
        .menus
        .last_tooltip()
        .expect("hovering disabled toolbar button records tooltip");
    assert_eq!(
        hovered_tip.disabled_reason.as_deref(),
        Some("No board is open")
    );
}

// req: REQ_UI_195
#[test]
fn req_ui_195_right_click_and_hotkey_open_context_menu_for_object_selection_and_tool() {
    let mut engine = ticad_dsl::front_end_engine();
    let mut reg = ticad_edit::commands::registry();
    register_test_context_commands(&mut reg);
    engine.set_dispatch(std::sync::Arc::new(reg));

    // Copy corpus board to a temp dir so corpus/boards stays untouched.
    let temp_dir = std::env::temp_dir().join(format!("ticad-ui-menus-195-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(&temp_dir).unwrap();
    let board_copy = temp_dir.join("ecc83-pp.kicad_pcb");
    std::fs::copy(
        common::corpus_board("ecc83/ecc83-pp.kicad_pcb"),
        &board_copy,
    )
    .unwrap();
    engine.open(&board_copy).expect("open copied corpus board");

    let mut kit = UiTestKit::with_engine(engine, UiTestKit::DEFAULT_SIZE)
        .expect("UiTestKit starts with corpus board copy");
    kit.render_initial();

    // Locate a track midpoint (not covered by a pad/via) and a footprint UUID from the loaded snapshot.
    let snap = kit.shell().state.snapshot.clone().expect("board snapshot");
    let mut app = ticad_edit::appearance::Appearance::default();
    for l in &snap.board.layers {
        app.set_layer_visible(l.id, true);
    }
    let track_board_pt = snap
        .board
        .tracks
        .iter()
        .map(|t| match t.geom {
            ticad_model::TrackGeom::Segment { a, b } => {
                Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
            }
            ticad_model::TrackGeom::Arc { mid, .. } => mid,
        })
        .find(|&pt| {
            ticad_edit::pick(pt, 100_000, &ticad_edit::pick::Filter::all(), &app, &snap)
                .first()
                .is_some_and(|c| c.kind == ticad_model::item::ItemKind::Track)
        })
        .expect("board has an exposed track midpoint");
    let footprint_uuid = snap
        .board
        .footprints
        .iter()
        .next()
        .expect("board has a footprint")
        .uuid
        .clone();

    let canvas_rect = kit.regions().canvas.expect("canvas region");
    let viewport = ticad_edit::view::ViewportSize::new(
        canvas_rect.width() as f64,
        canvas_rect.height() as f64,
    );
    let track_screen = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(track_board_pt, viewport);
    let track_pos = egui::pos2(
        canvas_rect.left() + track_screen.x as f32,
        canvas_rect.top() + track_screen.y as f32,
    );

    // 1. Over a track, by right-click.
    right_click(&mut kit, track_pos);
    assert!(
        kit.shell().menus.is_context_menu_open(),
        "right-click on canvas must open context menu"
    );
    let items_track: Vec<String> = kit
        .shell()
        .menus
        .context_menu_items()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(
        items_track.contains(&"test.track_action".to_string()),
        "track context menu missing test.track_action: {items_track:?}"
    );
    assert!(
        !items_track.contains(&"test.footprint_action".to_string()),
        "track context menu must not contain footprint action: {items_track:?}"
    );
    assert!(
        !items_track.contains(&"test.route_action".to_string()),
        "track context menu must not contain route action: {items_track:?}"
    );
    // Close via Escape.
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();
    assert!(!kit.shell().menus.is_context_menu_open());

    // 2. With a footprint selected (and pointer away from any track), by Menu key.
    {
        let ed = &mut kit.shell_mut().state.editor;
        if let Some(shared) = ed.shared_selection() {
            shared.replace([footprint_uuid.clone()]);
        }
        ed.selection.replace(vec![footprint_uuid]);
    }
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(
        canvas_rect.left() + 4.0,
        canvas_rect.top() + 4.0,
    )));
    kit.settle();
    kit.feed_event(key_event(egui::Key::Menu, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        kit.shell().menus.is_context_menu_open(),
        "Menu key must open context menu"
    );
    let items_fp: Vec<String> = kit
        .shell()
        .menus
        .context_menu_items()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(
        items_fp.contains(&"test.footprint_action".to_string()),
        "footprint context menu missing test.footprint_action: {items_fp:?}"
    );
    assert!(
        !items_fp.contains(&"test.track_action".to_string()),
        "footprint context menu must not contain track action: {items_fp:?}"
    );
    assert!(
        !items_fp.contains(&"test.route_action".to_string()),
        "footprint context menu must not contain route action: {items_fp:?}"
    );
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();

    // 3. During an active route tool (selection cleared), by Shift+F10 and right-click.
    {
        let ed = &mut kit.shell_mut().state.editor;
        if let Some(shared) = ed.shared_selection() {
            shared.clear();
        }
        ed.selection.clear();
    }
    kit.shell_mut()
        .state
        .editor
        .activate_tool(Box::new(DummyRouteTool), &snap);
    kit.feed_event(key_event(egui::Key::F10, egui::Modifiers::SHIFT));
    kit.settle();
    assert!(
        kit.shell().menus.is_context_menu_open(),
        "Shift+F10 must open context menu"
    );
    let items_route: Vec<String> = kit
        .shell()
        .menus
        .context_menu_items()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(
        items_route.contains(&"test.route_action".to_string()),
        "route context menu missing test.route_action: {items_route:?}"
    );
    assert!(
        !items_route.contains(&"test.track_action".to_string()),
        "route context menu must not contain track action: {items_route:?}"
    );
    assert!(
        !items_route.contains(&"test.footprint_action".to_string()),
        "route context menu must not contain footprint action: {items_route:?}"
    );

    // Also verify the context menu items appear as live accessible widgets, and keyboard open
    // moves focus to the first enabled item.
    let tree_names = collect_menu_texts(&kit);
    assert!(
        tree_names.iter().any(|n| n == "Switch Route Posture"),
        "context menu item not found in widget tree"
    );
    let focused_label = kit.focused_node().and_then(|n| n.name);
    assert_ne!(
        focused_label.as_deref(),
        Some("Board canvas"),
        "opening context menu from keyboard must move focus off the canvas"
    );
    assert!(
        focused_label
            .as_deref()
            .is_some_and(|l| tree_names.iter().any(|n| n == l)),
        "focus must land on a context menu item, got {focused_label:?}"
    );

    // Pressing Escape dismisses the context menu without cancelling the active route tool.
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        !kit.shell().menus.is_context_menu_open(),
        "Escape must close the context menu"
    );
    assert_eq!(
        kit.shell().state.editor.active_tool_id(),
        Some("route"),
        "closing context menu with Escape must not cancel the active route tool"
    );

    drop(kit);
    let _ = std::fs::remove_dir_all(&temp_dir);
}

// req: REQ_UI_268
#[test]
fn req_ui_268_hover_shows_tooltip_with_description_and_hotkey() {
    let mut reg = ticad_edit::commands::registry();
    register_test_tooltip_command(&mut reg);
    let mut engine = Engine::new();
    engine.set_dispatch(std::sync::Arc::new(reg));

    let mut kit = UiTestKit::with_engine(engine, UiTestKit::DEFAULT_SIZE)
        .expect("UiTestKit starts with tooltip test engine");
    kit.render_initial();

    // 1. Hover over the toolbar button for test.tip_action.
    let tb_btn = kit
        .find_by_name("Run Tip Action")
        .expect("toolbar button for test.tip_action present");
    let tb_bounds = tb_btn.bounds.expect("toolbar button bounds");
    hover_at(&mut kit, tb_bounds.center());

    let tip = kit
        .shell()
        .menus
        .last_tooltip()
        .expect("hovering toolbar button produces tooltip")
        .clone();
    assert_eq!(tip.description, "Perform the test tooltip action.");
    assert_eq!(tip.binding.as_deref(), Some("Ctrl+Shift+T"));
    let tip_text = format_tooltip_text(&tip);
    assert!(tip_text.contains("Perform the test tooltip action."));
    assert!(tip_text.contains("Ctrl+Shift+T"));

    // 2. Open Tools menu and hover over the menu entry.
    kit.click_by_name("Tools").expect("click Tools menu");
    let menu_item = kit
        .find_all_by_name("Run Tip Action")
        .into_iter()
        .find(|n| !tb_bounds.intersects(n.bounds.unwrap_or(egui::Rect::NOTHING)))
        .expect("Run Tip Action menu entry visible in open Tools menu");
    hover_at(
        &mut kit,
        menu_item.bounds.expect("menu entry bounds").center(),
    );
    let menu_tip = kit
        .shell()
        .menus
        .last_tooltip()
        .expect("hovering menu entry produces tooltip")
        .clone();
    assert_eq!(menu_tip.description, "Perform the test tooltip action.");
    assert_eq!(menu_tip.binding.as_deref(), Some("Ctrl+Shift+T"));

    // Close menu.
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();

    // 3. Rebind the command and verify the tooltip updates to the new hotkey.
    let mut bind_params = Params::new();
    bind_params
        .0
        .insert("context".into(), Value::Text("canvas".into()));
    bind_params
        .0
        .insert("key".into(), Value::Text("Ctrl+Alt+T".into()));
    bind_params
        .0
        .insert("command".into(), Value::Text("test.tip_action".into()));
    kit.shell_mut().state.send_command("keys.bind", bind_params);
    kit.step_frames(6);

    hover_at(&mut kit, tb_bounds.center());
    let rebound_tip = kit
        .shell()
        .menus
        .last_tooltip()
        .expect("hovering toolbar button after rebind produces tooltip")
        .clone();
    assert_eq!(rebound_tip.binding.as_deref(), Some("Ctrl+Alt+T"));
    let rebound_text = format_tooltip_text(&rebound_tip);
    assert!(
        rebound_text.contains("Ctrl+Alt+T"),
        "rebound tooltip {rebound_text:?} must contain new hotkey"
    );
}

#[test]
fn toolbox_shows_registered_tools_and_checks_active_tool() {
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.shell_mut().menus.register_tool(ToolEntry {
        id: "route".into(),
        title: "Route".into(),
        stage: ToolStage::Route,
        binding: Some("X".into()),
        icon: Some("route".into()),
        command_id: None,
    });
    kit.render_initial();

    let toolbox_rect = kit.regions().toolbox.expect("toolbox region present");
    let select_btn = kit
        .find_all_by_name("Select")
        .into_iter()
        .find(|n| n.bounds.is_some_and(|b| toolbox_rect.intersects(b)))
        .expect("Select tool button present in toolbox");
    let route_btn = kit
        .find_all_by_name("Route")
        .into_iter()
        .find(|n| n.bounds.is_some_and(|b| toolbox_rect.intersects(b)))
        .expect("Route tool button present in toolbox");
    assert!(toolbox_rect.intersects(select_btn.bounds.expect("Select bounds")));
    let route_bounds = route_btn.bounds.expect("Route bounds");
    assert!(toolbox_rect.intersects(route_bounds));

    // Clicking Route makes it the active tool.
    kit.click_pos(route_bounds.center());
    assert_eq!(kit.shell().state.active_tool, "Route");
}

#[test]
fn menubar_toggle_and_status_hint() {
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();
    assert!(kit.shell().menubar_visible);
    assert!(kit.regions().menubar.is_some());

    // Open Settings -> Show Menubar to hide the menubar (UIG-010).
    kit.click_by_name("Settings").expect("open Settings menu");
    kit.click_by_name("Show Menubar")
        .expect("toggle Show Menubar off");
    assert!(!kit.shell().menubar_visible);
    assert!(kit.regions().menubar.is_none());
    assert!(kit.find_by_name("Menu").is_some());
    assert!(kit.shell().state.status.show_menubar_hint);
    assert!(
        collect_menu_texts(&kit)
            .iter()
            .any(|s| s.contains("Ctrl+M") && s.contains("Show Menubar")),
        "status bar must explain how to show the menubar again"
    );

    // Restore via Ctrl+M -> menubar returns and status bar hint disappears.
    kit.feed_event(key_event(egui::Key::M, egui::Modifiers::CTRL));
    kit.settle();
    assert!(kit.shell().menubar_visible);
    assert!(kit.regions().menubar.is_some());
    assert!(!kit.shell().state.status.show_menubar_hint);
    assert!(
        !collect_menu_texts(&kit)
            .iter()
            .any(|s| s.contains("Menubar hidden")),
        "status bar hint must clear once menubar is restored"
    );

    // Hiding a second time does not show the hint again ("until the user does so once").
    kit.feed_event(key_event(egui::Key::M, egui::Modifiers::CTRL));
    kit.settle();
    assert!(!kit.shell().menubar_visible);
    assert!(!kit.shell().state.status.show_menubar_hint);
}

#[test]
fn late_registered_command_appears_in_menus() {
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // Swap in a registry with an extra command after the first frame (simulating plugin_reload).
    let mut engine2 = ticad_dsl::front_end_engine();
    let mut reg2 = ticad_edit::commands::registry();
    let mut late = CommandSpec::new("test.late_plugin_cmd", "Late Plugin Action");
    late.description = "Added after startup.".into();
    late.keywords = vec!["late".into()];
    late.menu = Some("Tools/Late Plugin Action".into());
    late.example = Some("test.late_plugin_cmd".into());
    late.read_only = true;
    reg2.register(late, Box::new(|_, _| Reply::text("ok")))
        .expect("register late command");
    engine2.set_dispatch(std::sync::Arc::new(reg2));

    kit.shell_mut().state.handle = ticad_engine::handle::EngineHandle::spawn(engine2);
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(10.0, 10.0)));
    kit.settle();

    let mut counts = HashMap::new();
    count_commands_in_tree(kit.shell().menus.menu_tree(), &mut counts);
    assert_eq!(
        counts.get("test.late_plugin_cmd").copied().unwrap_or(0),
        1,
        "command registered after first frame must appear in menu tree"
    );
}

#[test]
fn reloaded_registry_with_same_command_count_updates_menus() {
    let mut engine1 = ticad_dsl::front_end_engine();
    let mut reg1 = ticad_edit::commands::registry();
    let mut v1 = CommandSpec::new("test.plugin_v1", "Plugin Action V1");
    v1.description = "Initial plugin command.".into();
    v1.keywords = vec!["plugin".into()];
    v1.menu = Some("Tools/Plugin Action V1".into());
    v1.example = Some("test.plugin_v1".into());
    v1.read_only = true;
    reg1.register(v1, Box::new(|_, _| Reply::text("ok")))
        .expect("register v1");
    engine1.set_dispatch(std::sync::Arc::new(reg1));

    let mut kit = UiTestKit::with_engine(engine1, UiTestKit::DEFAULT_SIZE)
        .expect("start shell with custom engine");
    kit.render_initial();

    let mut counts1 = HashMap::new();
    count_commands_in_tree(kit.shell().menus.menu_tree(), &mut counts1);
    assert_eq!(counts1.get("test.plugin_v1").copied().unwrap_or(0), 1);

    // Swap in a fresh registry with the exact same command count, but v1 replaced by v2.
    let mut engine2 = ticad_dsl::front_end_engine();
    let mut reg2 = ticad_edit::commands::registry();
    let mut v2 = CommandSpec::new("test.plugin_v2", "Plugin Action V2");
    v2.description = "Reloaded plugin command.".into();
    v2.keywords = vec!["plugin".into()];
    v2.menu = Some("Tools/Plugin Action V2".into());
    v2.example = Some("test.plugin_v2".into());
    v2.read_only = true;
    reg2.register(v2, Box::new(|_, _| Reply::text("ok")))
        .expect("register v2");
    engine2.set_dispatch(std::sync::Arc::new(reg2));

    kit.shell_mut().state.handle = ticad_engine::handle::EngineHandle::spawn(engine2);
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(10.0, 10.0)));
    kit.settle();

    let mut counts2 = HashMap::new();
    count_commands_in_tree(kit.shell().menus.menu_tree(), &mut counts2);
    assert_eq!(
        counts2.get("test.plugin_v1").copied().unwrap_or(0),
        0,
        "old plugin command must be removed after reload"
    );
    assert_eq!(
        counts2.get("test.plugin_v2").copied().unwrap_or(0),
        1,
        "reloaded plugin command with same count must appear in menu tree"
    );
}

struct FocusTestPanel {
    cmd_text: String,
}

impl ticad_ui::app::Panel for FocusTestPanel {
    fn id(&self) -> &str {
        "focus_panel"
    }

    fn title(&self) -> String {
        "Focus Panel".to_owned()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _state: &mut ticad_ui::app::ShellState) {
        let btn = ui.button("Panel Button");
        ticad_ui::a11y::label_response(&btn, egui::accesskit::Role::Button, "Panel Button");
        let input = ui.text_edit_singleline(&mut self.cmd_text);
        ticad_ui::a11y::label_response(&input, egui::accesskit::Role::TextInput, "Panel Input");
    }
}

#[test]
fn panel_and_text_field_menu_key_handling() {
    let mut engine = ticad_dsl::front_end_engine();
    let mut reg = ticad_edit::commands::registry();
    register_test_context_commands(&mut reg);
    engine.set_dispatch(std::sync::Arc::new(reg));

    let mut kit =
        UiTestKit::with_engine(engine, UiTestKit::DEFAULT_SIZE).expect("UiTestKit starts");
    kit.shell_mut().add_panel(
        Box::new(FocusTestPanel {
            cmd_text: String::new(),
        }),
        ticad_ui::app::DockSide::Trailing,
    );
    kit.render_initial();

    // F6 twice: Canvas -> Panel ("Panel Button"), then Menu key opens panel context menu.
    kit.feed_event(key_event(egui::Key::F6, egui::Modifiers::NONE));
    kit.settle();
    kit.feed_event(key_event(egui::Key::F6, egui::Modifiers::NONE));
    kit.settle();
    kit.feed_event(key_event(egui::Key::Menu, egui::Modifiers::NONE));
    kit.settle();
    assert!(
        kit.shell().menus.is_context_menu_open(),
        "Menu key in panel must open panel context menu"
    );
    kit.feed_event(key_event(egui::Key::Escape, egui::Modifiers::NONE));
    kit.settle();

    // Tab to the text input, then press Shift+F10 -> must NOT open canvas/panel context menu.
    kit.feed_event(key_event(egui::Key::Tab, egui::Modifiers::NONE));
    kit.settle();
    kit.feed_event(key_event(egui::Key::F10, egui::Modifiers::SHIFT));
    kit.settle();
    assert!(
        !kit.shell().menus.is_context_menu_open(),
        "Shift+F10 in text input must not open context menu"
    );
}

// UIG-053: a still pointer raises the hover card, but not while a context menu is open.
#[test]
fn hover_card_stays_hidden_while_a_context_menu_is_open() {
    let engine = ticad_testkit::boards::BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .net("SIG_A", &[])
        .via("SIG_A", 22.0, 20.0, 0.6, 0.3)
        .build();
    let mut shell = HeadlessShell::new_with_engine(engine, UiTestKit::DEFAULT_SIZE)
        .expect("headless shell starts");
    shell.render_initial();
    assert!(shell.shell.state.activate_interactive_tool("select"));
    let mut time_ms = 0;
    let mut send = |shell: &mut HeadlessShell, event: egui::Event| {
        time_ms += 16;
        shell.step_input(event, Duration::from_millis(time_ms));
    };

    let canvas = shell.regions().canvas.expect("canvas region");
    let viewport =
        ticad_edit::view::ViewportSize::new(canvas.width() as f64, canvas.height() as f64);
    let view = shell.shell.state.editor.view.clone();
    let screen = |x_mm, y_mm| {
        let point = view.board_to_screen(Point::mm(x_mm, y_mm), viewport);
        canvas.min + egui::vec2(point.x as f32, point.y as f32)
    };
    // Rest the pointer on the via, let the card delay pass and look for the card's title.
    let card_on_via = |shell: &mut HeadlessShell,
                           send: &mut dyn FnMut(&mut HeadlessShell, egui::Event)| {
        send(shell, egui::Event::PointerMoved(screen(22.0, 20.0)));
        assert!(shell.shell.state.editor.cursor().is_some(), "pointer is on the canvas");
        std::thread::sleep(ticad_ui::overlays::hover::HOVER_CARD_DELAY * 2);
        // Input at the same position draws a frame and leaves the pointer still.
        for _ in 0..3 {
            send(shell, egui::Event::PointerMoved(screen(22.0, 20.0)));
        }
        shell
            .last_frame_rendered_texts()
            .iter()
            .any(|(text, ..)| text.contains("Via — SIG_A"))
    };

    // Opened to the right of the via, so the menu leaves the via uncovered.
    let at = screen(40.0, 5.0);
    send(&mut shell, egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        send(
            &mut shell,
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        );
    }
    assert!(!card_on_via(&mut shell, &mut send), "a hover card shows beside the context menu");
    assert!(shell.shell.menus.is_context_menu_open());

    send(&mut shell, key_event(egui::Key::Escape, egui::Modifiers::NONE));
    send(&mut shell, egui::Event::PointerMoved(screen(30.0, 30.0)));
    assert!(!shell.shell.menus.is_context_menu_open());
    assert!(card_on_via(&mut shell, &mut send), "hover card returns once the menu closes");
}
