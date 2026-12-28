//! Tool options bar tests (T2.102, ARCH_UI_006, ARCH_UI_002, UIG-012, UIG-055, UIG-058).

mod common;

use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType};
use ticad_edit::tool::{Input, OptionRange, Overlay, Schema, Tool, ToolStep};
use ticad_engine::command::Value;
use ticad_ui::menus::{ToolEntry, ToolStage};
use ticad_ui::testkit::UiTestKit;

static LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

struct StubTool {
    id: &'static str,
    title: &'static str,
    hint: Option<&'static str>,
    schema: Schema,
    received: Arc<Mutex<Vec<(String, Value)>>>,
    ranges: Vec<OptionRange>,
}

impl StubTool {
    fn new(
        id: &'static str,
        title: &'static str,
        hint: Option<&'static str>,
        schema: Schema,
    ) -> Self {
        Self {
            id,
            title,
            hint,
            schema,
            received: Arc::new(Mutex::new(Vec::new())),
            ranges: Vec::new(),
        }
    }
}

impl Tool for StubTool {
    fn id(&self) -> &str {
        self.id
    }

    fn title(&self) -> &str {
        self.title
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        if let Input::Value { name, value } = input {
            self.received
                .lock()
                .expect("lock received")
                .push((name.clone(), value.clone()));
        }
        ToolStep::cont()
    }

    fn preview(&self) -> Overlay {
        Overlay::default()
    }

    fn options(&self) -> Schema {
        self.schema.clone()
    }

    fn status_hint(&self) -> Option<String> {
        self.hint.map(str::to_owned)
    }

    fn option_ranges(&self) -> Vec<OptionRange> {
        self.ranges.clone()
    }
}

fn snap() -> Snapshot {
    Snapshot::new(0, Arc::new(ticad_model::Board::new()))
}

fn redraw(kit: &mut UiTestKit) {
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    kit.settle();
}

fn find_in_region(
    kit: &UiTestKit,
    region: egui::Rect,
    name: &str,
) -> Option<ticad_ui::testkit::AccessibleNode> {
    kit.find_all_by_name(name)
        .into_iter()
        .find(|n| n.bounds.is_some_and(|b| region.intersects(b)))
}

// Infrastructure test, no requirement (T2.102: tool options bar follows active tool, keeps height, shows hint in status bar and checked tool in toolbox).
#[test]
fn tool_options_bar_follows_active_tool() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.shell_mut().menus.register_tool(ToolEntry {
        id: "route".into(),
        title: "Route".into(),
        stage: ToolStage::Route,
        binding: Some("X".into()),
        icon: Some("route".into()),
        command_id: None,
    });
    kit.shell_mut().menus.register_tool(ToolEntry {
        id: "draw.line".into(),
        title: "Draw Line".into(),
        stage: ToolStage::Draw,
        binding: None,
        icon: None,
        command_id: None,
    });
    kit.render_initial();

    let empty_bar = kit
        .regions()
        .tool_options
        .expect("tool_options region present when empty");
    let empty_height = empty_bar.height();
    assert!(
        empty_height >= 24.0,
        "tool_options bar should have non-zero height when empty"
    );

    // Push Route tool with options and a status hint.
    let route_schema = Schema::new()
        .with(ParamSpec::optional(
            "width",
            ParamType::Length,
            Value::Length(250_000),
        ))
        .with(ParamSpec::optional(
            "vias",
            ParamType::Bool,
            Value::Bool(true),
        ))
        .with(ParamSpec::optional(
            "net",
            ParamType::Text,
            Value::Text("GND".into()),
        ));
    let route_tool = StubTool::new(
        "route",
        "Route",
        Some("Click to add a corner · V via · Esc cancel"),
        route_schema,
    );
    let snap = snap();
    kit.shell_mut()
        .state
        .editor
        .push_tool(Box::new(route_tool), &snap);
    redraw(&mut kit);

    let route_bar = kit
        .regions()
        .tool_options
        .expect("tool_options region present for Route");
    assert!(
        (route_bar.height() - empty_height).abs() < 0.5,
        "tool_options height changed from {empty_height} to {}",
        route_bar.height()
    );

    // Options from Route's schema appear in the tool options bar.
    assert!(
        find_in_region(&kit, route_bar, "Track Width").is_some(),
        "width option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, route_bar, "Vias").is_some(),
        "vias option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, route_bar, "Net").is_some(),
        "net option missing from tool_options bar"
    );

    // Status bar shows the active tool's hint line (UIG-058) and name (UIG-055).
    let status_bar = kit.regions().status_bar.expect("status_bar region present");
    assert!(
        find_in_region(
            &kit,
            status_bar,
            "Click to add a corner · V via · Esc cancel"
        )
        .is_some(),
        "tool status_hint missing from status bar"
    );
    assert!(
        find_in_region(&kit, status_bar, "Route").is_some(),
        "active tool title missing from status bar"
    );

    // Toolbox shows Route checked and Select unchecked (UIG-055).
    let toolbox = kit.regions().toolbox.expect("toolbox region present");
    let route_btn = find_in_region(&kit, toolbox, "Route").expect("Route button in toolbox");
    let select_btn = find_in_region(&kit, toolbox, "Select").expect("Select button in toolbox");
    assert_eq!(
        route_btn.toggled,
        Some(true),
        "Route button should be checked"
    );
    assert_eq!(
        select_btn.toggled,
        Some(false),
        "Select button should be unchecked"
    );

    // Switch to Draw Line tool with different options.
    let draw_schema = Schema::new().with(ParamSpec::optional(
        "thickness",
        ParamType::Length,
        Value::Length(150_000),
    ));
    let draw_tool = StubTool::new(
        "draw.line",
        "Draw Line",
        Some("Click start point"),
        draw_schema,
    );
    kit.shell_mut()
        .state
        .editor
        .activate_tool(Box::new(draw_tool), &snap);
    redraw(&mut kit);

    let draw_bar = kit
        .regions()
        .tool_options
        .expect("tool_options region present for Draw Line");
    assert!(
        (draw_bar.height() - empty_height).abs() < 0.5,
        "tool_options height changed on tool switch: {empty_height} vs {}",
        draw_bar.height()
    );
    assert!(
        find_in_region(&kit, draw_bar, "Thickness").is_some(),
        "thickness option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, draw_bar, "Track Width").is_none(),
        "stale Route option 'width' still present"
    );
    assert!(
        find_in_region(&kit, status_bar, "Click start point").is_some(),
        "Draw Line status_hint missing from status bar"
    );

    // Pop back to no active tool: bar is empty again and keeps its height.
    kit.shell_mut().state.editor.pop_tool(&snap);
    redraw(&mut kit);

    let popped_bar = kit
        .regions()
        .tool_options
        .expect("tool_options region present after pop");
    assert!(
        (popped_bar.height() - empty_height).abs() < 0.5,
        "tool_options height changed after pop: {empty_height} vs {}",
        popped_bar.height()
    );
    assert!(
        find_in_region(&kit, popped_bar, "thickness").is_none(),
        "Draw Line option still present after pop"
    );
}

// Infrastructure test, no requirement (T2.102: editing a tool option in the bar sends Input::Value to the active tool).
#[test]
fn tool_option_edit_reaches_tool() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    let schema = Schema::new()
        .with(ParamSpec::optional(
            "width",
            ParamType::Length,
            Value::Length(250_000),
        ))
        .with(ParamSpec::optional(
            "enabled",
            ParamType::Bool,
            Value::Bool(false),
        ));
    let tool = StubTool::new("route", "Route", None, schema);
    let received = Arc::clone(&tool.received);
    let snap = snap();
    kit.shell_mut()
        .state
        .editor
        .push_tool(Box::new(tool), &snap);
    redraw(&mut kit);

    let width_rect = kit
        .shell()
        .state
        .tool_options
        .field_rect("width")
        .expect("width field rect recorded");

    // Click the width field, select all, type "0.5mm", and press Enter.
    kit.click_pos(width_rect.center());
    kit.feed_event(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    kit.feed_event(egui::Event::Text("0.5mm".to_owned()));
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();

    {
        let events = received.lock().expect("lock received");
        assert!(
            events.contains(&("width".to_owned(), Value::Length(500_000))),
            "expected width=500000nm in {events:?}"
        );
    }

    // Click the enabled checkbox.
    let enabled_rect = kit
        .shell()
        .state
        .tool_options
        .field_rect("enabled")
        .expect("enabled field rect recorded");
    kit.click_pos(enabled_rect.center());
    kit.settle();

    let events = received.lock().expect("lock received");
    assert!(
        events.contains(&("enabled".to_owned(), Value::Bool(true))),
        "expected enabled=true in {events:?}"
    );
}

/// Replace the text of the option field `name` with `text` and press Enter.
fn enter(kit: &mut UiTestKit, name: &str, text: &str) {
    let rect = kit.shell().state.tool_options.field_rect(name).expect("field rect recorded");
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    kit.click_pos(rect.center());
    kit.feed_event(key(egui::Key::A, egui::Modifiers::COMMAND));
    kit.feed_event(egui::Event::Text(text.to_owned()));
    kit.feed_event(key(egui::Key::Enter, egui::Modifiers::NONE));
    kit.settle();
}

// req: REQ_RTE_048
#[test]
fn req_rte_048_options_bar_states_range_and_keeps_value_outside_it_unsent() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    let schema = Schema::new().with(ParamSpec::optional("pair_gap", ParamType::Length, Value::Length(250_000)).unit("mm"));
    let mut tool = StubTool::new("route", "Route", None, schema);
    tool.ranges = vec![OptionRange { name: "pair_gap".into(), min: 200_000, max: Some(500_000) }];
    let received = Arc::clone(&tool.received);
    kit.shell_mut().state.editor.push_tool(Box::new(tool), &snap());
    redraw(&mut kit);

    let bar = kit.regions().tool_options.expect("tool_options region");
    assert!(find_in_region(&kit, bar, "Pair Gap (0.2 mm to 0.5 mm)").is_some(), "the label states the rule range");

    enter(&mut kit, "pair_gap", "0.9mm");
    assert!(received.lock().expect("lock received").is_empty(), "a value outside the range is not sent");
    let why = "Outside the rule range: 0.2 mm to 0.5 mm";
    assert_eq!(kit.shell().state.tool_options.field_error("pair_gap"), Some(why));
    redraw(&mut kit);
    assert_eq!(kit.shell().state.tool_options.field_error("pair_gap"), Some(why), "the reason stays until corrected");

    enter(&mut kit, "pair_gap", "0.4mm");
    assert_eq!(*received.lock().expect("lock received"), [("pair_gap".to_owned(), Value::Length(400_000))]);
    assert_eq!(kit.shell().state.tool_options.field_error("pair_gap"), None);
}

// Infrastructure test, no requirement (T2.594: no option key appears as visible text in en or qps).
#[test]
fn tool_options_labels_are_translated() {
    use ticad_edit::tools::{DragTool, DrawTool, MeasureTool, MoveTool, RouteTool, VertexTool};

    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();
    let snap = snap();

    let make_tools = || -> Vec<Box<dyn Tool>> {
        vec![
            Box::new(RouteTool::default()),
            Box::new(MoveTool::default()),
            Box::new(DragTool::default()),
            Box::new(DrawTool::default()),
            Box::new(MeasureTool::default()),
            Box::new(VertexTool::new(Arc::new(Mutex::new(
                ticad_edit::Selection::default(),
            )))),
        ]
    };

    for lang in ["en", "qps"] {
        let mut params = ticad_engine::command::Params::default();
        params.0.insert("language".into(), Value::Text(lang.into()));
        let reply = kit
            .shell_mut()
            .state
            .handle
            .invoke_tl("ui.language", params)
            .recv()
            .unwrap();
        assert!(!reply.is_error, "ui.language {lang} failed: {}", reply.text);

        for tool in make_tools() {
            let schema = tool.options();
            let tool_id = tool.id().to_owned();
            kit.shell_mut().state.editor.activate_tool(tool, &snap);
            redraw(&mut kit);

            let bar = kit
                .regions()
                .tool_options
                .expect("tool_options region present");
            for spec in &schema.options {
                assert!(
                    find_in_region(&kit, bar, &spec.name).is_none(),
                    "[{lang}] tool '{tool_id}' option key '{}' appeared untranslated in tool_options bar",
                    spec.name
                );
            }
            if lang == "qps" {
                let bar_strings: Vec<String> = kit
                    .widget_tree()
                    .into_iter()
                    .filter(|n| {
                        n.bounds.is_some_and(|b| bar.contains(b.center()))
                            && matches!(
                                n.role,
                                egui::accesskit::Role::Label
                                    | egui::accesskit::Role::ComboBox
                                    | egui::accesskit::Role::CheckBox
                            )
                    })
                    .filter_map(|n| n.name)
                    .filter(|s| !s.is_empty())
                    .collect();
                assert!(
                    !bar_strings.is_empty(),
                    "[qps] expected visible strings in tool_options bar for '{tool_id}'"
                );
                for s in &bar_strings {
                    assert!(
                        s.contains('['),
                        "[qps] expected pseudo-localised string in tool_options bar for '{tool_id}', got {s:?}"
                    );
                }
            }
        }
    }

    // Restore English locale so shared global locale state is clean.
    let mut params = ticad_engine::command::Params::default();
    params.0.insert("language".into(), Value::Text("en".into()));
    let _ = kit
        .shell_mut()
        .state
        .handle
        .invoke_tl("ui.language", params)
        .recv();
}

// Infrastructure test, no requirement (T2.594: enumerated options render as combo boxes and booleans as checkboxes).
#[test]
fn tool_options_enums_are_combos() {
    use ticad_edit::tools::{DragTool, DrawTool, MeasureTool, MoveTool, RouteTool};

    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();
    let snap = snap();

    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(RouteTool::default()),
        Box::new(MoveTool::default()),
        Box::new(DragTool::default()),
        Box::new(DrawTool::default()),
        Box::new(MeasureTool::default()),
    ];

    for tool in tools {
        let schema = tool.options();
        let tool_id = tool.id().to_owned();
        let enum_count = schema.options.iter().filter(|s| !s.choices.is_empty()).count();
        let bool_count = schema
            .options
            .iter()
            .filter(|s| s.ty == ParamType::Bool)
            .count();
        assert!(
            enum_count > 0,
            "expected enumerated options with choices on tool '{tool_id}'"
        );

        kit.shell_mut().state.editor.activate_tool(tool, &snap);
        redraw(&mut kit);

        let bar = kit
            .regions()
            .tool_options
            .expect("tool_options region present");
        let combos = kit
            .widget_tree()
            .into_iter()
            .filter(|n| {
                n.role == egui::accesskit::Role::ComboBox
                    && n.bounds.is_some_and(|b| bar.intersects(b))
            })
            .count();
        let checks = kit
            .widget_tree()
            .into_iter()
            .filter(|n| {
                n.role == egui::accesskit::Role::CheckBox
                    && n.bounds.is_some_and(|b| bar.intersects(b))
            })
            .count();

        assert!(
            combos >= enum_count,
            "tool '{tool_id}': expected at least {enum_count} combo boxes, found {combos}"
        );
        assert_eq!(
            checks, bool_count,
            "tool '{tool_id}': expected {bool_count} checkboxes, found {checks}"
        );
    }
}

// Infrastructure test, no requirement (T2.594: route tool options bar shows width, via size and layer pair bound to route commands).
#[test]
fn route_tool_options_show_width_via_and_layer_pair() {
    use ticad_edit::tools::RouteTool;

    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_shell(UiTestKit::DEFAULT_SIZE);
    kit.render_initial();

    // Create a board in a temp file (deleted at the end) so route.layer_pair and route.use_pair can operate on it.
    let board_path = std::env::temp_dir().join(format!(
        "ticad_t2594_tool_options_{}.kicad_pcb",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&board_path);
    let new_reply = kit
        .shell_mut()
        .state
        .handle
        .invoke_tl(
            "board.new",
            ticad_engine::command::Params::new().text("path", board_path.to_str().unwrap()),
        )
        .recv()
        .unwrap();
    assert!(!new_reply.is_error, "board.new failed: {}", new_reply.text);

    // Define a layer pair on the board so layer_pair combo has a real target.
    let define_reply = kit
        .shell_mut()
        .state
        .handle
        .invoke_tl(
            "route.layer_pair",
            ticad_engine::command::Params::new()
                .text("name", "sig")
                .text("a", "F.Cu")
                .text("b", "B.Cu"),
        )
        .recv()
        .unwrap();
    assert!(!define_reply.is_error, "route.layer_pair failed: {}", define_reply.text);
    redraw(&mut kit);

    let snap = kit
        .shell()
        .state
        .snapshot
        .clone()
        .unwrap_or_else(|| Arc::new(snap()));
    kit.shell_mut().state.editor.activate_tool(
        Box::new(RouteTool::default()),
        &snap,
    );
    redraw(&mut kit);

    let bar = kit
        .regions()
        .tool_options
        .expect("tool_options region present for RouteTool");
    assert!(
        find_in_region(&kit, bar, "Track Width").is_some(),
        "Track Width missing from RouteTool options bar"
    );
    assert!(
        find_in_region(&kit, bar, "Via Size").is_some(),
        "Via Size missing from RouteTool options bar"
    );
    assert!(
        find_in_region(&kit, bar, "Layer Pair").is_some(),
        "Layer Pair missing from RouteTool options bar"
    );

    // Edit Track Width in the tool options bar and verify it binds to route.options.
    let width_rect = kit
        .shell()
        .state
        .tool_options
        .field_rect("width")
        .expect("width field rect recorded");
    kit.click_pos(width_rect.center());
    kit.feed_event(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    kit.feed_event(egui::Event::Text("0.35mm".to_owned()));
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();

    let width_reply = kit
        .shell_mut()
        .state
        .handle
        .invoke_tl("route.options", ticad_engine::command::Params::new())
        .recv()
        .unwrap();
    assert!(
        width_reply.text.contains("width=0.35mm"),
        "expected width=0.35mm in route.options reply, got {:?}",
        width_reply.text
    );

    // Edit Via Size in the tool options bar and verify it binds to route.options.
    let via_rect = kit
        .shell()
        .state
        .tool_options
        .field_rect("via_size")
        .expect("via_size field rect recorded");
    kit.click_pos(via_rect.center());
    kit.feed_event(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    kit.feed_event(egui::Event::Text("0.8/0.4".to_owned()));
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();

    let via_reply = kit
        .shell_mut()
        .state
        .handle
        .invoke_tl("route.options", ticad_engine::command::Params::new())
        .recv()
        .unwrap();
    assert!(
        via_reply.text.contains("via=0.8/0.4mm"),
        "expected via=0.8/0.4mm in route.options reply, got {:?}",
        via_reply.text
    );

    // Selecting a Layer Pair binds to route.use_pair and updates board.route_layer_pairs.active.
    let step = kit.shell_mut().state.editor.on_input(
        &Input::Value {
            name: "layer_pair".into(),
            value: Value::Text("sig".into()),
        },
        &snap,
    );
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "route.use_pair");
    for cmd in step.commands {
        let r = kit
            .shell_mut()
            .state
            .handle
            .invoke_tl(&cmd.id, cmd.params)
            .recv()
            .unwrap();
        assert!(!r.is_error, "route.use_pair failed: {}", r.text);
    }
    redraw(&mut kit);
    let active_pair = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .and_then(|s| s.board.route_layer_pairs.active.clone());
    assert_eq!(active_pair.as_deref(), Some("sig"));

    // Re-activating the route tool from the shell preserves the active layer pair and route settings.
    assert!(kit.shell_mut().state.activate_interactive_tool("route"));
    redraw(&mut kit);
    let reactivated_opts = kit
        .shell()
        .state
        .editor
        .active_tool()
        .expect("route tool active")
        .options();
    let width_default = reactivated_opts
        .options
        .iter()
        .find(|s| s.name == "width")
        .and_then(|s| s.default.as_ref());
    assert_eq!(width_default, Some(&Value::Text("0.35mm".into())));
    let via_default = reactivated_opts
        .options
        .iter()
        .find(|s| s.name == "via_size")
        .and_then(|s| s.default.as_ref());
    assert_eq!(via_default, Some(&Value::Text("0.8/0.4mm".into())));
    let _ = std::fs::remove_file(&board_path);
}

// Infrastructure test, no requirement (T2.604: overflowing tool options bar moves trailing options into an overflow menu).
#[test]
fn tool_options_overflow_menu_holds_trailing_options() {
    let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    let mut lang_params = ticad_engine::command::Params::default();
    lang_params.0.insert("language".into(), Value::Text("qps".into()));
    let reply = kit
        .shell()
        .state
        .handle
        .invoke_tl("ui.language", lang_params)
        .recv()
        .expect("ui.language reply");
    assert!(!reply.is_error, "ui.language qps failed: {}", reply.text);
    redraw(&mut kit);
    assert!(kit.shell_mut().state.activate_interactive_tool("route"));
    redraw(&mut kit);

    let bar_rect = kit
        .regions()
        .tool_options
        .expect("tool_options region rect");
    let shove_label = ticad_ui::tr!("tool-opt-shove-vias");
    let more_label = ticad_ui::tr!("tool-options-more");

    // In qps at 1280px, Shove Vias would overflow the bar, so it must NOT be outside bar_rect.
    if let Some(shove_node) = find_in_region(&kit, bar_rect, &shove_label)
        && let Some(b) = shove_node.bounds
    {
        assert!(
            bar_rect.expand(1.5).contains_rect(b),
            "Shove Vias widget {b:?} must not extend outside tool_options bar {bar_rect:?}"
        );
    }

    // Overflow menu button must be present inside tool_options bar.
    let more_btn = find_in_region(&kit, bar_rect, &more_label)
        .unwrap_or_else(|| panic!("expected overflow menu button {more_label:?} in tool_options bar"));
    let more_rect = more_btn.bounds.expect("overflow button bounds");
    assert!(
        bar_rect.expand(2.5).contains_rect(more_rect),
        "overflow button {more_rect:?} must lie inside {bar_rect:?}"
    );

    // Clicking the overflow menu button opens the menu containing Shove Vias.
    kit.click_pos(more_rect.center());
    kit.settle();
    let shove_in_menu = kit.find_by_name(&shove_label);
    assert!(
        shove_in_menu.is_some(),
        "expected {shove_label:?} inside overflow menu after clicking {more_label:?}"
    );

    ticad_ui::i18n::set_locale("en");
}
