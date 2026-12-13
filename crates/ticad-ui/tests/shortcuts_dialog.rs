mod common;

use egui::accesskit::Role;
use ticad_edit::keymap::{Context, Key, KeySequence, KeyStroke, Modifiers};

fn click_pos(kit: &mut ticad_ui::testkit::UiTestKit, pos: egui::Pos2) {
    kit.feed_events(vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    kit.settle();
}

fn find_node(
    kit: &ticad_ui::testkit::UiTestKit,
    role: Role,
    name: &str,
) -> ticad_ui::testkit::AccessibleNode {
    let nodes = kit.widget_tree();
    nodes
        .into_iter()
        .find(|n| n.role == role && n.name.as_deref() == Some(name) && n.bounds.is_some())
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter_map(|n| n.name.map(|s| format!("{:?}:{s}", n.role)))
                .collect();
            panic!("node ({role:?}, '{name}') not found; visible={names:?}");
        })
}

fn find_row_node_containing(
    kit: &ticad_ui::testkit::UiTestKit,
    needle: &str,
) -> Option<ticad_ui::testkit::AccessibleNode> {
    kit.widget_tree().into_iter().find(|n| {
        n.role != Role::TextInput
            && n.bounds.is_some()
            && n.name.as_deref().is_some_and(|s| s.contains(needle))
    })
}

fn open_shortcuts_dialog(kit: &mut ticad_ui::testkit::UiTestKit) {
    kit.shell_mut().shortcuts.open();
    kit.settle();
}

fn keymap_handle(kit: &ticad_ui::testkit::UiTestKit) -> ticad_edit::keymap::KeymapHandle {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any()
                .downcast_ref::<ticad_edit::Registry>()
                .map(|r| r.keymap())
        })
        .expect("Registry dispatcher")
}

fn setup_test_bindings(kit: &mut ticad_ui::testkit::UiTestKit) {
    let km = keymap_handle(kit);
    let mut map = km.lock();
    let _ = map.rebind(
        Context::Canvas,
        KeySequence::from_strokes(&[KeyStroke::bare(Key::Char('z'))]).unwrap(),
        "view.zoom_fit_board",
    );
    let _ = map.rebind(
        Context::Canvas,
        KeySequence::from_strokes(&[KeyStroke::new(Key::Char('k'), Modifiers::CTRL)]).unwrap(),
        "view.toggle_units",
    );
    let _ = map.rebind(
        Context::Canvas,
        KeySequence::from_strokes(&[
            // J, not G: G is route.drag in the ticad default keymap.
            KeyStroke::bare(Key::Char('j')),
            KeyStroke::bare(Key::Char('f')),
        ])
        .unwrap(),
        "view.zoom_fit_selection",
    );
}

fn type_into_filter(kit: &mut ticad_ui::testkit::UiTestKit, text: &str) {
    // Focus the ItemTable filter input and replace its text.
    let filter_node = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.role == Role::TextInput && n.bounds.is_some() && n.name.as_deref() != Some("Command line"))
        .expect("table filter TextInput should exist");
    let bounds = filter_node.bounds.expect("filter bounds");
    click_pos(kit, bounds.center());
    let ctrl_cmd = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: ctrl_cmd,
        },
        egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Text(text.to_owned()),
    ]);
    kit.settle();
}

// req: REQ_UI_202
#[test]
fn req_ui_202_search_by_command_name_or_key() {
    let mut kit = common::start_shell([1100, 760]);
    setup_test_bindings(&mut kit);
    open_shortcuts_dialog(&mut kit);

    // Search by command name: should show the matching command and hide unrelated ones.
    type_into_filter(&mut kit, "view.zoom_fit_board");
    assert!(
        find_row_node_containing(&kit, "view.zoom_fit_board").is_some(),
        "searching by command name should show view.zoom_fit_board"
    );
    assert!(
        find_row_node_containing(&kit, "view.toggle_units").is_none(),
        "searching by command name should filter out view.toggle_units"
    );

    // Search by key binding: "Ctrl+K" should match view.toggle_units.
    type_into_filter(&mut kit, "Ctrl+K");
    assert!(
        find_row_node_containing(&kit, "view.toggle_units").is_some(),
        "searching by key 'Ctrl+K' should show view.toggle_units"
    );
    assert!(
        find_row_node_containing(&kit, "view.zoom_fit_board").is_none(),
        "searching by key 'Ctrl+K' should filter out view.zoom_fit_board"
    );
}

// req: REQ_UI_203
#[test]
fn req_ui_203_conflict_warning_names_existing_assignment() {
    let mut kit = common::start_shell([1100, 760]);
    setup_test_bindings(&mut kit);
    open_shortcuts_dialog(&mut kit);

    // Filter to view.toggle_units and select its row in the table.
    type_into_filter(&mut kit, "view.toggle_units");
    let row_node = find_row_node_containing(&kit, "view.toggle_units")
        .expect("view.toggle_units row should be visible");
    let row_bounds = row_node.bounds.expect("row bounds");
    click_pos(&mut kit, row_bounds.center());

    // Click the capture field and press 'Z' (which is already bound to view.zoom_fit_board).
    let capture_btn = find_node(&kit, Role::Button, "Capture shortcut");
    click_pos(&mut kit, capture_btn.bounds.unwrap().center());
    kit.feed_events(vec![egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    kit.settle();

    // Conflict warning must name the existing command, and offer Reassign and Cancel.
    assert!(
        find_row_node_containing(&kit, "view.zoom_fit_board").is_some(),
        "conflict warning must name the existing command view.zoom_fit_board"
    );
    let reassign_btn = find_node(&kit, Role::Button, "Reassign");
    let _cancel_btn = find_node(&kit, Role::Button, "Cancel");

    // Clicking Reassign moves 'Z' to view.toggle_units.
    click_pos(&mut kit, reassign_btn.bounds.unwrap().center());
    let km = keymap_handle(&kit);
    let map = km.lock();
    assert_eq!(
        map.get_effective(
            Context::Canvas,
            KeySequence::from_strokes(&[KeyStroke::bare(Key::Char('z'))]).unwrap(),
        ),
        Some("view.toggle_units"),
        "Reassign should bind Z to view.toggle_units"
    );
}

#[test]
fn prefix_conflict_and_cancel_and_meta_warning() {
    let mut kit = common::start_shell([1100, 760]);
    setup_test_bindings(&mut kit);
    open_shortcuts_dialog(&mut kit);

    // Select view.toggle_units.
    type_into_filter(&mut kit, "view.toggle_units");
    let row_node = find_row_node_containing(&kit, "view.toggle_units").unwrap();
    click_pos(&mut kit, row_node.bounds.unwrap().center());

    // Capture 'J' which is a strict prefix of 'J, F' (bound to view.zoom_fit_selection).
    let capture_btn = find_node(&kit, Role::Button, "Capture shortcut");
    click_pos(&mut kit, capture_btn.bounds.unwrap().center());
    kit.feed_events(vec![egui::Event::Key {
        key: egui::Key::J,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    kit.settle();

    assert!(
        find_row_node_containing(&kit, "view.zoom_fit_selection").is_some(),
        "prefix conflict warning must name existing command view.zoom_fit_selection"
    );

    // Cancel clears the capture without modifying the keymap.
    let cancel_btn = find_node(&kit, Role::Button, "Cancel");
    click_pos(&mut kit, cancel_btn.bounds.unwrap().center());

    // Now test Meta key acceptance with warning (UIG-068).
    let meta_cb = find_node(&kit, Role::CheckBox, "Meta");
    click_pos(&mut kit, meta_cb.bounds.unwrap().center());
    let capture_btn = find_node(&kit, Role::Button, "Capture shortcut");
    click_pos(&mut kit, capture_btn.bounds.unwrap().center());
    kit.feed_events(vec![egui::Event::Key {
        key: egui::Key::M,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    kit.settle();

    assert!(
        find_row_node_containing(&kit, "Meta").is_some(),
        "Meta warning should be shown when Meta modifier is captured"
    );
    let assign_btn = find_node(&kit, Role::Button, "Assign");
    click_pos(&mut kit, assign_btn.bounds.unwrap().center());

    let km = keymap_handle(&kit);
    let map = km.lock();
    assert_eq!(
        map.get_effective(
            Context::Canvas,
            KeySequence::from_strokes(&[KeyStroke::new(Key::Char('m'), Modifiers::META)]).unwrap(),
        ),
        Some("view.toggle_units"),
        "Meta binding should be accepted and assigned"
    );
}
