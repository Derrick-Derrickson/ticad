//! Tool options bar tests (T2.102, ARCH_UI_006, ARCH_UI_002, UIG-012, UIG-055, UIG-058).

mod common;

use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType};
use ticad_edit::tool::{Input, Overlay, Schema, Tool, ToolStep};
use ticad_engine::command::Value;
use ticad_ui::menus::{ToolEntry, ToolStage};
use ticad_ui::testkit::UiTestKit;

struct StubTool {
    id: &'static str,
    title: &'static str,
    hint: Option<&'static str>,
    schema: Schema,
    received: Arc<Mutex<Vec<(String, Value)>>>,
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
        find_in_region(&kit, route_bar, "width").is_some(),
        "width option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, route_bar, "vias").is_some(),
        "vias option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, route_bar, "net").is_some(),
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
        find_in_region(&kit, draw_bar, "thickness").is_some(),
        "thickness option missing from tool_options bar"
    );
    assert!(
        find_in_region(&kit, draw_bar, "width").is_none(),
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
