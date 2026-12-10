//! Routing Settings panel acceptance tests (T2.134, REQ_RTE_044, ARCH_UI_006, UIG-089, UIG-093, UIG-104, UIG-105).

mod common;

use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType};
use ticad_edit::tool::{Input, Overlay, Schema, Tool, ToolStep};
use ticad_engine::command::Value;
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

fn find_combo_by_prefix(kit: &UiTestKit, prefix: &str) -> Option<AccessibleNode> {
    kit.widget_tree().into_iter().find(|n| {
        n.role == egui::accesskit::Role::ComboBox
            && n.name.as_deref().is_some_and(|s| s.starts_with(prefix))
    })
}

fn select_combo_option(kit: &mut UiTestKit, combo_prefix: &str, option_label: &str) {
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

fn edit_text_field(kit: &mut UiTestKit, field_name: &str, text: &str) {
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
        kit.find_by_name("Via shoving").is_some_and(|n| !n.disabled),
        "Via shoving should be present and enabled via route.options"
    );
    assert!(
        kit.find_by_name("Loop removal").is_some_and(|n| !n.disabled),
        "Loop removal should be present and enabled via route.options"
    );
    assert!(
        find_combo_by_prefix(&kit, "Optimisation effort:").is_some_and(|n| !n.disabled),
        "Optimisation effort should be present and enabled via route.options"
    );
    assert!(
        kit.find_by_name("Pad optimisation")
            .is_some_and(|n| n.disabled),
        "Pad optimisation should be shown disabled when not yet registered"
    );
    assert!(
        kit.find_by_name("Snapping").is_some_and(|n| n.disabled),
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
    let shove_node = kit.find_by_name("Via shoving").expect("Via shoving");
    assert!(!shove_node.disabled, "Via shoving must be enabled");
    let loop_node = kit.find_by_name("Loop removal").expect("Loop removal");
    assert!(!loop_node.disabled, "Loop removal must be enabled");
    let pad_node = kit.find_by_name("Pad optimisation").expect("Pad optimisation");
    assert!(!pad_node.disabled, "Pad optimisation must be enabled");
    let snap_node = kit.find_by_name("Snapping").expect("Snapping");
    assert!(!snap_node.disabled, "Snapping must be enabled");

    // Edit each option and verify it reaches the active route tool.
    kit.click_pos(shove_node.bounds.expect("bounds").center());
    kit.settle();
    kit.click_pos(loop_node.bounds.expect("bounds").center());
    kit.settle();
    kit.click_pos(pad_node.bounds.expect("bounds").center());
    kit.settle();
    kit.click_pos(snap_node.bounds.expect("bounds").center());
    kit.settle();

    select_combo_option(&mut kit, "Router mode:", "shove");
    select_combo_option(&mut kit, "Optimisation effort:", "high");

    // Expand the collapsed "Additional Options" section (UIG-104) to edit the part-B schema option.
    let other_hdr = kit
        .find_by_name("Additional Options")
        .expect("Additional Options section header");
    kit.click_pos(other_hdr.bounds.expect("Additional Options bounds").center());
    kit.settle();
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
    let reset_btn = kit
        .find_by_name("Reset to Defaults")
        .expect("Reset to Defaults button");
    kit.click_pos(reset_btn.bounds.expect("reset bounds").center());
    kit.settle();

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
