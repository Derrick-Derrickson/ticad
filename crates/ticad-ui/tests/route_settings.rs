//! Routing Settings panel acceptance tests (T2.134, REQ_RTE_044, ARCH_UI_006, UIG-089, UIG-093, UIG-104, UIG-105).

mod common;

use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType};
use ticad_edit::prefs::{PrefValue, SettingDef};
use ticad_edit::tool::{Input, Overlay, Schema, Tool, ToolStep};
use ticad_engine::command::{Params, Value};
use ticad_engine::{ConflictMode, OptimiserEffort, ViaChoice};
use ticad_ui::panels::route_settings::PANEL_ID;
use ticad_ui::testkit::{AccessibleNode, UiTestKit};

struct StubRouteTool {
    schema: Schema,
    received: Arc<Mutex<Vec<(String, Value)>>>,
}

impl StubRouteTool {
    fn new(schema: Schema) -> Self {
        Self {
            schema,
            received: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl Tool for StubRouteTool {
    fn id(&self) -> &str {
        "route"
    }

    fn title(&self) -> &str {
        "Route"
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
}

fn empty_snap() -> Snapshot {
    Snapshot::new(0, Arc::new(ticad_model::Board::new()))
}

fn redraw(kit: &mut UiTestKit) {
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(0.0, 0.0)));
    kit.settle();
}

fn settle_async(kit: &mut UiTestKit) {
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        redraw(kit);
    }
}

fn find_checkbox_by_name(
    kit: &ticad_ui::testkit::UiTestKit,
    name: &str,
) -> Option<ticad_ui::testkit::AccessibleNode> {
    kit.widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref() == Some(name) && n.toggled.is_some())
}

fn find_combo_by_prefix(kit: &UiTestKit, prefix: &str) -> Option<AccessibleNode> {
    kit.widget_tree().into_iter().find(|n| {
        n.role == egui::accesskit::Role::ComboBox
            && n.name.as_deref().is_some_and(|s| s.starts_with(prefix))
    })
}

fn select_combo_option(kit: &mut UiTestKit, combo_prefix: &str, option_label: &str) {
    scroll_widget_into_view(kit, |n| {
        n.role == egui::accesskit::Role::ComboBox
            && n.name.as_deref().is_some_and(|s| s.starts_with(combo_prefix))
    });
    let combo = find_combo_by_prefix(kit, combo_prefix)
        .unwrap_or_else(|| panic!("combo '{combo_prefix}' not found"));
    assert!(!combo.disabled, "combo '{combo_prefix}' should be enabled");
    let bounds = combo.bounds.expect("combo bounds");
    kit.click_pos(egui::pos2(bounds.min.x + 12.0, bounds.center().y));
    kit.settle();

    let opt = kit
        .find_by_name(option_label)
        .unwrap_or_else(|| panic!("combo option '{option_label}' not found"));
    let opt_bounds = opt.bounds.expect("option bounds");
    kit.click_pos(opt_bounds.center());
    kit.settle();
}

fn in_tool_options_bar(kit: &UiTestKit, node: &AccessibleNode) -> bool {
    kit.regions()
        .tool_options
        .is_some_and(|bar| node.bounds.is_some_and(|b| bar.intersects(b)))
}

fn find_panel_widget(kit: &UiTestKit, name: &str) -> Option<AccessibleNode> {
    let matches: Vec<_> = kit
        .find_all_by_name(name)
        .into_iter()
        .filter(|n| !in_tool_options_bar(kit, n))
        .collect();
    matches
        .iter()
        .rfind(|n| n.role != egui::accesskit::Role::Label)
        .or_else(|| matches.last())
        .cloned()
}

fn scroll_widget_into_view(kit: &mut UiTestKit, predicate: impl Fn(&AccessibleNode) -> bool) {
    let Some(panel_rect) = kit.shell().regions.panel_rects.get(PANEL_ID).copied() else {
        return;
    };
    for _ in 0..20 {
        let Some(node) = kit
            .widget_tree()
            .into_iter()
            .filter(|n| !in_tool_options_bar(kit, n))
            .find(&predicate)
        else {
            break;
        };
        let Some(bounds) = node.bounds else {
            break;
        };
        let delta_y = if bounds.center().y > panel_rect.max.y - 12.0 {
            -120.0
        } else if bounds.center().y < panel_rect.min.y + 36.0 {
            120.0
        } else {
            break;
        };
        kit.feed_event(egui::Event::PointerMoved(panel_rect.center()));
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, delta_y),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.settle();
    }
}

fn click_named(kit: &mut UiTestKit, name: &str) {
    scroll_widget_into_view(kit, |n| {
        n.name.as_deref() == Some(name) && n.role != egui::accesskit::Role::Label
    });
    let node = find_panel_widget(kit, name)
        .unwrap_or_else(|| panic!("widget '{name}' not found"));
    kit.click_pos(node.bounds.expect("widget bounds").center());
    kit.settle();
}

fn edit_text_field(kit: &mut UiTestKit, field_name: &str, text: &str) {
    scroll_widget_into_view(kit, |n| {
        n.role == egui::accesskit::Role::TextInput && n.name.as_deref() == Some(field_name)
    });

    let node = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::TextInput
                && n.name.as_deref() == Some(field_name)
        })
        .unwrap_or_else(|| panic!("text input '{field_name}' not found"));
    assert!(!node.disabled, "text input '{field_name}' should be enabled");
    let bounds = node.bounds.expect("text input bounds");
    kit.click_pos(bounds.center());
    kit.feed_event(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    kit.feed_event(egui::Event::Text(text.to_owned()));
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

// req: REQ_RTE_044
#[test]
fn req_rte_044_routing_settings_panel_exposes_options() {
    let mut kit = common::start_shell([1280, 800]);
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Routing Settings panel should be registered and showable"
    );
    kit.settle();

    // 1. Without an active route tool, all six REQ_RTE_044 options are visible.
    //    Registered `route.options` controls are enabled; unregistered ones are disabled with a reason.
    assert!(
        find_combo_by_prefix(&kit, "Router mode:").is_some(),
        "Router mode control missing"
    );
    assert!(
        find_checkbox_by_name(&kit, "Via shoving").is_some_and(|n| !n.disabled),
        "Via shoving should be present and enabled via route.options"
    );
    assert!(
        find_checkbox_by_name(&kit, "Loop removal").is_some_and(|n| !n.disabled),
        "Loop removal should be present and enabled via route.options"
    );
    assert!(
        find_combo_by_prefix(&kit, "Optimisation effort:").is_some_and(|n| !n.disabled),
        "Optimisation effort should be present and enabled via route.options"
    );
    assert!(
        find_checkbox_by_name(&kit, "Pad optimisation")
            .is_some_and(|n| n.disabled),
        "Pad optimisation should be shown disabled when not yet registered"
    );
    assert!(
        find_checkbox_by_name(&kit, "Snapping").is_some_and(|n| n.disabled),
        "Snapping should be shown disabled when not yet registered"
    );

    // UIG-104: no section, tab, or button named "Advanced".
    assert!(
        kit.widget_tree()
            .into_iter()
            .all(|n| !n.name.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("advanced"))),
        "UIG-104: no control or section may be named Advanced"
    );

    // UIG-093: Reset to Defaults button is present.
    assert!(
        kit.find_by_name("Reset to Defaults").is_some(),
        "UIG-093: Reset to Defaults button must be present"
    );

    // 1b. With NO stub tool, edits go through `route.options` to the real engine.
    select_combo_option(&mut kit, "Router mode:", "Shove");
    let shove_node_real = find_checkbox_by_name(&kit, "Via shoving").expect("Via shoving");
    kit.click_pos(shove_node_real.bounds.expect("bounds").center());
    kit.settle();
    select_combo_option(&mut kit, "Optimisation effort:", "High");
    settle_async(&mut kit);

    let eng_settings = kit.shell().state.handle.route_settings();
    assert_eq!(
        eng_settings.conflict_mode,
        ConflictMode::Shove,
        "mode=shove must update Engine.route_settings without a stub tool"
    );
    assert!(
        !eng_settings.shove_vias,
        "shove_vias=false must update Engine.route_settings without a stub tool"
    );
    assert_eq!(
        eng_settings.optimiser_effort,
        OptimiserEffort::High,
        "optimiser=high must update Engine.route_settings without a stub tool"
    );
    let reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.options", Params::new());
    assert!(!reply.is_error, "route.options query failed: {}", reply.text);
    assert!(
        reply.text.contains("mode=shove")
            && reply.text.contains("shove_vias=false")
            && reply.text.contains("optimiser=high"),
        "route.options reply should reflect edited settings: {}",
        reply.text
    );

    // 1c. External engine commands (console / hotkey / MCP) update what the panel displays.
    let mode_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.mode", Params::new().text("mode", "walkaround"));
    assert!(!mode_reply.is_error, "route.mode failed: {}", mode_reply.text);
    redraw(&mut kit);
    let mode_combo = find_combo_by_prefix(&kit, "Router mode:").expect("Router mode combo");
    assert!(
        mode_combo
            .name
            .as_deref()
            .is_some_and(|n| n.contains("Walkaround")),
        "panel should reflect external route.mode=walkaround, got {:?}",
        mode_combo.name
    );

    let next_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("route.next_mode", Params::new());
    assert!(!next_reply.is_error, "route.next_mode failed: {}", next_reply.text);
    redraw(&mut kit);
    let mode_combo = find_combo_by_prefix(&kit, "Router mode:").expect("Router mode combo");
    assert!(
        mode_combo.name.as_deref().is_some_and(|n| n.contains("Shove")),
        "panel should reflect route.next_mode -> shove, got {:?}",
        mode_combo.name
    );

    // 1d. Invalid `route.options` edit leaves Engine.route_settings unchanged and surfaces feedback.
    let geom_hdr = kit
        .find_by_name("Corner & Sizing")
        .expect("Corner & Sizing section header");
    kit.click_pos(geom_hdr.bounds.expect("Corner & Sizing bounds").center());
    kit.settle();
    edit_text_field(&mut kit, "Via size", "0.3/0.6");
    settle_async(&mut kit);
    assert_eq!(
        kit.shell().state.handle.route_settings().via_choice,
        ViaChoice::Rule,
        "invalid via edit must not alter Engine.route_settings"
    );
    let tree_names: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    assert!(
        tree_names
            .iter()
            .any(|s| s.contains("via drill must be smaller than size")),
        "panel should surface route.options error feedback for invalid via text"
    );

    // Reset back to defaults before testing the active-tool path.
    click_named(&mut kit, "Reset to Defaults");
    assert_eq!(
        kit.shell().state.handle.route_settings().conflict_mode,
        ConflictMode::Reject
    );

    // 2. Push an active route tool declaring all six REQ_RTE_044 options plus an extra schema option.
    let route_schema = Schema::new()
        .with(
            ParamSpec::optional("mode", ParamType::Text, Value::Text("reject".into()))
                .doc("Conflict mode: \"reject\", \"stop\", \"ignore\", \"walkaround\", or \"shove\"."),
        )
        .with(
            ParamSpec::optional("shove_vias", ParamType::Bool, Value::Bool(true))
                .doc("Allow shoving vias in shove mode."),
        )
        .with(
            ParamSpec::optional("loop_removal", ParamType::Bool, Value::Bool(true))
                .doc("Remove redundant same-net loops automatically."),
        )
        .with(
            ParamSpec::optional("pad_optimisation", ParamType::Bool, Value::Bool(true))
                .doc("Optimise trace entry into SMD pads."),
        )
        .with(
            ParamSpec::optional("snapping", ParamType::Bool, Value::Bool(true))
                .doc("Snap route segments to grid and object hotspots."),
        )
        .with(
            ParamSpec::optional("optimiser", ParamType::Text, Value::Text("medium".into()))
                .doc("Live route optimiser effort: \"off\", \"low\", \"medium\", or \"high\"."),
        )
        .with(
            ParamSpec::optional("custom_part_b_opt", ParamType::Text, Value::Text("auto".into()))
                .doc("Extra schema option added by part B."),
        );

    let route_tool = StubRouteTool::new(route_schema);
    let received = Arc::clone(&route_tool.received);
    let snap = empty_snap();
    kit.shell_mut()
        .state
        .editor
        .push_tool(Box::new(route_tool), &snap);
    redraw(&mut kit);

    // Every listed option is now enabled and editable during the active route.
    let shove_node = find_panel_widget(&kit, "Via shoving").expect("Via shoving");
    assert!(!shove_node.disabled, "Via shoving must be enabled");
    let loop_node = find_panel_widget(&kit, "Loop removal").expect("Loop removal");
    assert!(!loop_node.disabled, "Loop removal must be enabled");
    let pad_node = find_panel_widget(&kit, "Pad optimisation").expect("Pad optimisation");
    assert!(!pad_node.disabled, "Pad optimisation must be enabled");
    let snap_node = find_panel_widget(&kit, "Snapping").expect("Snapping");
    assert!(!snap_node.disabled, "Snapping must be enabled");

    // Edit each option and verify it reaches the active route tool.
    click_named(&mut kit, "Via shoving");
    click_named(&mut kit, "Loop removal");
    click_named(&mut kit, "Pad optimisation");
    click_named(&mut kit, "Snapping");

    select_combo_option(&mut kit, "Router mode:", "Shove");
    select_combo_option(&mut kit, "Optimisation effort:", "High");
    settle_async(&mut kit);

    // Expand the collapsed "Additional Options" section (UIG-104) to edit the part-B schema option.
    click_named(&mut kit, "Additional Options");
    edit_text_field(&mut kit, "custom_part_b_opt", "tight");

    {
        let events = received.lock().expect("lock received");
        assert!(
            events.contains(&("shove_vias".to_owned(), Value::Bool(false))),
            "shove_vias edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("loop_removal".to_owned(), Value::Bool(false))),
            "loop_removal edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("pad_optimisation".to_owned(), Value::Bool(false))),
            "pad_optimisation edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("snapping".to_owned(), Value::Bool(false))),
            "snapping edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("mode".to_owned(), Value::Text("shove".into()))),
            "mode edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("optimiser".to_owned(), Value::Text("high".into()))),
            "optimiser edit did not reach route tool: {events:?}"
        );
        assert!(
            events.contains(&("custom_part_b_opt".to_owned(), Value::Text("tight".into()))),
            "schema-driven extra option edit did not reach route tool: {events:?}"
        );
    }

    // UIG-093: Reset to Defaults restores defaults and notifies the active tool.
    received.lock().expect("lock received").clear();
    click_named(&mut kit, "Reset to Defaults");

    let events = received.lock().expect("lock received");
    assert!(
        events.contains(&("mode".to_owned(), Value::Text("reject".into()))),
        "Reset to Defaults should restore mode=reject: {events:?}"
    );
    assert!(
        events.contains(&("shove_vias".to_owned(), Value::Bool(true))),
        "Reset to Defaults should restore shove_vias=true: {events:?}"
    );
}

#[test]
fn route_settings_panel_displays_stored_router_pref() {
    let mut kit = common::start_shell([1280, 800]);
    if let Some(prefs) = kit.shell().state.prefs_handle().cloned() {
        prefs
            .register_schema(|schema| {
                let _ = schema.register(SettingDef::new(
                    "router.custom_pref_toggle",
                    "Routing",
                    "Custom pref toggle",
                    "Test router preference",
                    PrefValue::Bool(false),
                ));
            })
            .expect("register router pref schema");
        prefs
            .set("router.custom_pref_toggle", PrefValue::Bool(true))
            .expect("set router pref");
    }

    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    kit.settle();

    let other_hdr = kit
        .find_by_name("Additional Options")
        .expect("Additional Options section header");
    kit.click_pos(other_hdr.bounds.expect("Additional Options bounds").center());
    kit.settle();

    let pref_node = find_checkbox_by_name(&kit, "custom_pref_toggle")
        .expect("custom_pref_toggle pref should be visible");
    assert_eq!(
        pref_node.toggled,
        Some(true),
        "panel must display the stored router.* pref value (true), not its default (false)"
    );
}

// Infrastructure test, no requirement (T2.597: Route Settings checkbox labels have no trailing colon).
#[test]
fn route_settings_checkbox_labels_have_no_colon() {
    let mut kit = common::start_shell([1280, 800]);
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    kit.settle();

    let tree = kit.widget_tree();
    let check_names: Vec<String> = tree
        .iter()
        .filter(|n| n.toggled.is_some())
        .filter_map(|n| n.name.clone())
        .collect();
    assert!(
        !check_names.is_empty(),
        "Route Settings should expose checkbox controls"
    );

    let labels: Vec<&str> = tree.iter().filter_map(|n| n.name.as_deref()).collect();
    for label in ["Via shoving", "Loop removal", "Pad optimisation", "Snapping"] {
        assert!(
            labels.contains(&label),
            "checkbox label {label:?} should be present without colon; labels={labels:?}"
        );
        let with_colon = format!("{label}:");
        assert!(
            !labels.contains(&with_colon.as_str()),
            "checkbox label {with_colon:?} must not have a trailing colon; labels={labels:?}"
        );
    }
}
