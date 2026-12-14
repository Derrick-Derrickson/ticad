use std::path::PathBuf;
use std::time::Duration;
use ticad_ui::a11y;
use ticad_ui::app::{DockSide, HeadlessShell, Panel, ShellState};

struct TempBoard {
    dir: PathBuf,
}

impl TempBoard {
    fn open_in(shell: &mut HeadlessShell, tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-ui-a11y-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pcb = dir.join("board.kicad_pcb");
        let cmd = format!("board.new path=\"{}\"", pcb.display());
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &cmd).expect("exec board.new");
        assert!(!r.reply.is_error, "board.new failed: {}", r.reply.text);
        shell.shell.state.poll_changes();
        Self { dir }
    }
}

impl Drop for TempBoard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct TestPanel {
    id: &'static str,
    title: &'static str,
    button_label: &'static str,
}

impl Panel for TestPanel {
    fn id(&self) -> &str {
        self.id
    }

    fn title(&self) -> String {
        self.title.to_owned()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _state: &mut ShellState) {
        let resp = ui.button(self.button_label);
        a11y::label_response(&resp, egui::accesskit::Role::Button, self.button_label);
    }
}

fn key_event(key: egui::Key, shift: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            shift,
            ..Default::default()
        },
    }
}

fn find_node_by_name<'a>(
    update: &'a egui::accesskit::TreeUpdate,
    name: &str,
) -> Option<(egui::accesskit::NodeId, &'a egui::accesskit::Node)> {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name))
        .map(|(id, node)| (*id, node))
}

// Infrastructure test, no requirement (T2.036 / UIG-130: Tab and Shift+Tab reach every shell control in reading order).
#[test]
fn tab_order_reaches_every_shell_control() {
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    let _board = TempBoard::open_in(&mut shell, "tab-order");
    let mut cmd_text = String::new();

    shell.shell.set_menubar(Box::new(|ui, _state| {
        let r = ui.button("File");
        a11y::label_response(&r, egui::accesskit::Role::Button, "File");
    }));
    shell.shell.set_toolbar(Box::new(|ui, _state| {
        let r = ui.button("Save");
        a11y::label_response(&r, egui::accesskit::Role::Button, "Save");
    }));
    shell.shell.set_tool_options(Box::new(|ui, _state| {
        let r = ui.button("Grid");
        a11y::label_response(&r, egui::accesskit::Role::Button, "Grid");
    }));
    shell.shell.set_toolbox(Box::new(|ui, _state| {
        let r = ui.button("Route");
        a11y::label_response(&r, egui::accesskit::Role::Button, "Route");
    }));
    shell.shell.add_panel(
        Box::new(TestPanel {
            id: "properties",
            title: "Properties",
            button_label: "Apply Property",
        }),
        DockSide::Trailing,
    );
    shell.shell.add_panel(
        Box::new(TestPanel {
            id: "console",
            title: "Console",
            button_label: "Clear Console",
        }),
        DockSide::Bottom,
    );
    shell.shell.set_command_line(Box::new(move |ui, _state| {
        let r = ui.text_edit_singleline(&mut cmd_text);
        a11y::label_response(&r, egui::accesskit::Role::TextInput, "Command input");
    }));
    shell.shell.set_status_bar(Box::new(|ui, _state| {
        let r = ui.button("Units: mm");
        a11y::label_response(&r, egui::accesskit::Role::Button, "Units: mm");
    }));

    shell.shell.hide_panel("history");
    shell.render_initial();

    let expected_order = [
        "File",
        "Save",
        "Grid",
        "Route",
        "Board canvas",
        "Properties actions",
        "Apply Property",
        "Console actions",
        "Clear Console",
        "Command input",
        "Units: mm",
    ];

    let mut t = 100u64;
    let mut visited = Vec::new();
    for _ in 0..expected_order.len() {
        t += 16;
        assert!(shell.step_input(key_event(egui::Key::Tab, false), Duration::from_millis(t)));
        let node = shell
            .focused_accesskit_node()
            .expect("focused node must exist in AccessKit tree");
        visited.push(node.label().expect("focused node must have label").to_owned());
    }
    assert_eq!(
        visited.iter().map(String::as_str).collect::<Vec<_>>(),
        expected_order
    );

    // Tab wraps back to the first control.
    t += 16;
    shell.step_input(key_event(egui::Key::Tab, false), Duration::from_millis(t));
    assert_eq!(
        shell.focused_accesskit_node().and_then(|n| n.label()),
        Some("File")
    );

    // Shift+Tab wraps backwards to the last control, then walks in reverse reading order.
    t += 16;
    shell.step_input(key_event(egui::Key::Tab, true), Duration::from_millis(t));
    assert_eq!(
        shell.focused_accesskit_node().and_then(|n| n.label()),
        Some("Units: mm")
    );
    t += 16;
    shell.step_input(key_event(egui::Key::Tab, true), Duration::from_millis(t));
    assert_eq!(
        shell.focused_accesskit_node().and_then(|n| n.label()),
        Some("Command input")
    );
}

// Infrastructure test, no requirement (T2.036 / UIG-130: F6 and Shift+F6 cycle between canvas, panels, command line and toolbars).
#[test]
fn f6_cycles_regions() {
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    let _board = TempBoard::open_in(&mut shell, "f6-cycles");
    let mut cmd_text = String::new();

    shell.shell.add_panel(
        Box::new(TestPanel {
            id: "inspector",
            title: "Inspector",
            button_label: "Inspect Net",
        }),
        DockSide::Trailing,
    );
    shell.shell.set_command_line(Box::new(move |ui, _state| {
        let r = ui.text_edit_singleline(&mut cmd_text);
        a11y::label_response(&r, egui::accesskit::Role::TextInput, "Command input");
    }));

    shell.shell.hide_panel("history");
    shell.render_initial();

    let mut t = 100u64;
    let mut next_f6 = |shift: bool| -> String {
        t += 16;
        assert!(shell.step_input(key_event(egui::Key::F6, shift), Duration::from_millis(t)));
        shell
            .focused_accesskit_node()
            .and_then(|n| n.label())
            .expect("focused region control must have a label")
            .to_owned()
    };

    // Forward cycle: Canvas -> Panel -> CommandLine -> Toolbars -> Canvas.
    assert_eq!(next_f6(false), "Board canvas");
    assert_eq!(next_f6(false), "Inspector actions");
    assert_eq!(next_f6(false), "Command input");
    assert_eq!(next_f6(false), "Zoom In");
    assert_eq!(next_f6(false), "Board canvas");

    // Reverse cycle with Shift+F6: Canvas -> Toolbars -> CommandLine -> Panel -> Canvas.
    assert_eq!(next_f6(true), "Zoom In");
    assert_eq!(next_f6(true), "Command input");
    assert_eq!(next_f6(true), "Inspector actions");
    assert_eq!(next_f6(true), "Board canvas");
}

// Infrastructure test, no requirement (T2.036 / UIG-131: AccessKit tree has named regions and canvas with tool & selection state).
#[test]
fn accesskit_tree_has_named_canvas() {
    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("headless shell starts");
    let _board = TempBoard::open_in(&mut shell, "accesskit-canvas");
    shell.render_initial();

    {
        let update = shell
            .accesskit_update()
            .expect("AccessKit tree update must be generated");

        // Shell regions have roles and unique names.
        for (name, expected_role) in [
            ("Menu bar", egui::accesskit::Role::MenuBar),
            ("Main toolbar", egui::accesskit::Role::Toolbar),
            ("Tool options", egui::accesskit::Role::Toolbar),
            ("Toolbox", egui::accesskit::Role::Toolbar),
            ("Command line", egui::accesskit::Role::Region),
            ("Status bar", egui::accesskit::Role::Status),
            ("Board canvas", egui::accesskit::Role::Canvas),
        ] {
            let (_, node) = find_node_by_name(update, name)
                .unwrap_or_else(|| panic!("missing AccessKit node for {name}"));
            assert_eq!(node.role(), expected_role, "unexpected role for {name}");
        }

        let (_, canvas) = find_node_by_name(update, "Board canvas").unwrap();
        let val = canvas.value().expect("canvas must expose state summary");
        assert!(val.contains("Select"), "expected default tool in canvas state: {val}");
        assert!(val.contains('0'), "expected selection count 0 in canvas state: {val}");
    }

    // Update active tool and selection count and verify AccessKit node reflects the change.
    shell.shell.state.active_tool = "Route".to_owned();
    shell.shell.state.selection_count = 3;
    shell.render_initial();

    let update = shell.accesskit_update().unwrap();
    let (_, canvas) = find_node_by_name(update, "Board canvas").unwrap();
    let val = canvas.value().expect("canvas must expose updated state summary");
    assert!(val.contains("Route"), "expected updated tool in canvas state: {val}");
    assert!(val.contains('3'), "expected updated selection count in canvas state: {val}");
}

fn sample_rgba(rgba: &[u8], width: u32, height: u32, pos: egui::Pos2) -> [u8; 4] {
    let x = (pos.x.round() as u32).min(width.saturating_sub(1));
    let y = (pos.y.round() as u32).min(height.saturating_sub(1));
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

// Infrastructure test, no requirement (T2.036 / UIG-039, UIG-041: 2 px focus ring outside controls on keyboard focus and inside canvas edge).
#[test]
fn focus_ring_draws_outside_control_and_inside_canvas() {
    let size = [1280u32, 800u32];
    let mut shell = HeadlessShell::new(None, size).expect("headless shell starts");
    let _board = TempBoard::open_in(&mut shell, "focus-ring");
    let btn_rect = std::sync::Arc::new(std::sync::Mutex::new(None));
    let btn_rect_slot = btn_rect.clone();

    shell.shell.set_toolbar(Box::new(move |ui, _state| {
        let r = ui.button("Zoom Fit");
        a11y::label_response(&r, egui::accesskit::Role::Button, "Zoom Fit");
        *btn_rect_slot.lock().unwrap() = Some(r.rect);
    }));

    shell.render_initial();
    let focus = shell.shell.state.ui_tokens.focus;
    let focus_rgba = [focus.r(), focus.g(), focus.b(), focus.a()];

    // Tab through the menubar to the toolbar button -> keyboard_focus_visible is true and 2 px focus ring is drawn outside its border.
    let mut t = 100u64;
    let mut reached_zoom_fit = false;
    for _ in 0..32 {
        assert!(shell.step_input(key_event(egui::Key::Tab, false), Duration::from_millis(t)));
        t += 16;
        if shell.focused_accesskit_node().and_then(|n| n.label()) == Some("Zoom Fit") {
            reached_zoom_fit = true;
            break;
        }
    }
    assert!(
        reached_zoom_fit,
        "Tab order must reach the Zoom Fit toolbar button"
    );
    assert!(shell.keyboard_focus_visible());
    let rect = btn_rect.lock().unwrap().expect("button rect recorded");
    let rgba = shell.screenshot_rgba();
    let outside_px = sample_rgba(
        &rgba,
        size[0],
        size[1],
        egui::pos2(rect.left() - 1.0, rect.center().y),
    );
    assert_eq!(
        outside_px, focus_rgba,
        "expected 2 px focus ring outside focused control"
    );

    // Tab past the toolbox to the canvas -> 2 px focus frame is drawn inside the canvas edge.
    let mut reached_canvas = false;
    for _ in 0..16 {
        assert!(shell.step_input(key_event(egui::Key::Tab, false), Duration::from_millis(t)));
        t += 16;
        if shell.focused_accesskit_node().and_then(|n| n.label()) == Some("Board canvas") {
            reached_canvas = true;
            break;
        }
    }
    assert!(reached_canvas, "Tab order must reach Board canvas");
    let canvas_rect = shell.regions().canvas.expect("canvas rect");
    let rgba = shell.screenshot_rgba();
    let inside_px = sample_rgba(
        &rgba,
        size[0],
        size[1],
        egui::pos2(canvas_rect.left() + 1.0, canvas_rect.center().y),
    );
    assert_eq!(
        inside_px, focus_rgba,
        "expected 2 px focus frame inside focused canvas"
    );

    // Pointer click hides keyboard_focus_visible for non-canvas controls.
    shell.step_input(
        egui::Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(140),
    );
    assert!(!shell.keyboard_focus_visible());
}
