mod common;

use egui::accesskit::Role;
use ticad_edit::prefs::{PrefValue, SettingDef};

const CANONICAL_PAGES: [&str; 7] = [
    "Display",
    "Editing",
    "Mouse",
    "Grids",
    "Colours",
    "Shortcuts",
    "Plugins",
];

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

fn has_label_containing(kit: &ticad_ui::testkit::UiTestKit, needle: &str) -> bool {
    kit.widget_tree()
        .iter()
        .any(|n| n.name.as_deref().is_some_and(|s| s.contains(needle)))
}

fn register_test_pages(kit: &ticad_ui::testkit::UiTestKit) {
    let prefs = kit
        .shell()
        .state
        .prefs_handle()
        .expect("ShellState has PrefsHandle");
    prefs
        .register_schema(|schema| {
            let _ = schema.register(SettingDef::new(
                "test.display.wireframe",
                "Display",
                "Wireframe mode",
                "Draw pads in wireframe outline",
                PrefValue::Bool(false),
            ));
            let _ = schema.register(SettingDef::new(
                "test.editing.auto_neck",
                "Editing",
                "Auto necking",
                "Automatically neck tracks into narrow pads",
                PrefValue::Bool(true),
            ));
            let _ = schema.register(SettingDef::new(
                "test.mouse.warp_cursor",
                "Mouse",
                "Warp cursor on zoom",
                "Center pointer when zooming with keyboard",
                PrefValue::Bool(false),
            ));
            let _ = schema.register(SettingDef::new(
                "test.grids.snap_highlight",
                "Grids",
                "Highlight snap grid",
                "Emphasize the active snap grid dots",
                PrefValue::Bool(true),
            ));
            let _ = schema.register(SettingDef::new(
                "test.colours.dim_inactive",
                "Colours",
                "Dim inactive layers",
                "Reduce brightness of non-active copper layers",
                PrefValue::Bool(false),
            ));
            let _ = schema.register(SettingDef::new(
                "test.shortcuts.vim_nav",
                "Shortcuts",
                "Single-key navigation",
                "Allow unmodified navigation keys on canvas",
                PrefValue::Bool(false),
            ));
            let _ = schema.register(SettingDef::new(
                "test.plugins.auto_reload",
                "Plugins",
                "Reload plugins on change",
                "Watch plugin scripts for modifications",
                PrefValue::Bool(true),
            ));
        })
        .expect("register test preference schema");
}

// req: REQ_UI_214
#[test]
fn req_ui_214_one_dialog_covers_all_pages() {
    let mut kit = common::start_shell([1024, 720]);
    register_test_pages(&kit);
    kit.render_initial();

    // Open Configure ticad from the Settings menu.
    kit.click_by_name("Settings")
        .expect("open Settings menu");
    kit.click_by_name("Configure ticad…")
        .expect("click Configure ticad…");

    assert!(
        kit.shell().preferences.is_open(),
        "Preferences dialog should open from Settings -> Configure ticad…"
    );

    let expected_settings = [
        ("Display", "Wireframe mode:"),
        ("Editing", "Auto necking:"),
        ("Mouse", "Warp cursor on zoom:"),
        ("Grids", "Highlight snap grid:"),
        ("Colours", "Dim inactive layers:"),
        ("Shortcuts", "Single-key navigation:"),
        ("Plugins", "Reload plugins on change:"),
    ];

    for page in CANONICAL_PAGES {
        assert!(
            has_label_containing(&kit, page),
            "Sidebar should contain canonical page '{page}'"
        );
    }

    for (page, setting_label) in expected_settings {
        let page_btn = kit
            .widget_tree()
            .into_iter()
            .find(|n| n.name.as_deref() == Some(page) && n.bounds.is_some())
            .unwrap_or_else(|| panic!("sidebar page '{page}' not found"));
        click_pos(&mut kit, page_btn.bounds.unwrap().center());
        assert!(
            has_label_containing(&kit, setting_label),
            "Page '{page}' should display its registered setting '{setting_label}'"
        );
    }

    // Settings apply immediately on change (UIG-093): toggle a checkbox on Editing.
    let editing_btn = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref() == Some("Editing") && n.bounds.is_some())
        .unwrap();
    click_pos(&mut kit, editing_btn.bounds.unwrap().center());
    let checkbox = find_node(&kit, Role::CheckBox, "Auto necking");
    click_pos(&mut kit, checkbox.bounds.unwrap().center());

    let prefs = kit.shell().state.prefs_handle().unwrap().clone();
    assert_eq!(
        prefs.get("test.editing.auto_neck"),
        Some(PrefValue::Bool(false)),
        "Changing a preference control should apply immediately"
    );
}

// req: REQ_UI_215
#[test]
fn req_ui_215_search_finds_setting_by_name() {
    let mut kit = common::start_shell([1024, 720]);
    register_test_pages(&kit);

    kit.shell_mut().preferences.open();
    kit.settle();

    // Focus the search field in the preferences sidebar and search by setting name.
    let search_box = kit
        .widget_tree()
        .into_iter()
        .find(|n| {
            matches!(n.role, Role::TextInput | Role::Search)
                && n.name.as_deref() == Some("Search preferences")
                && n.bounds.is_some()
        })
        .expect("Search preferences input not found");
    click_pos(&mut kit, search_box.bounds.unwrap().center());
    kit.feed_event(egui::Event::Text("Warp cursor".to_owned()));
    kit.settle();

    assert!(
        has_label_containing(&kit, "Warp cursor on zoom:"),
        "Searching by name should show matching setting on its page"
    );
    assert_eq!(
        kit.shell().preferences.selected_page(),
        "Mouse",
        "Searching should switch to the page containing the matching setting"
    );
    assert!(
        !has_label_containing(&kit, "Auto necking:"),
        "Unrelated settings should be filtered out while searching"
    );

    // Clear search and search by description text.
    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text("plugin scripts".to_owned()),
    ]);
    kit.settle();

    assert!(
        has_label_containing(&kit, "Reload plugins on change:"),
        "Searching by description should find matching setting"
    );
    assert_eq!(kit.shell().preferences.selected_page(), "Plugins");
}

// req: REQ_UI_216
#[test]
fn req_ui_216_reset_one_page() {
    let mut kit = common::start_shell([1024, 720]);
    register_test_pages(&kit);

    let prefs = kit.shell().state.prefs_handle().unwrap().clone();
    prefs
        .set("test.editing.auto_neck", PrefValue::Bool(false))
        .unwrap();
    prefs
        .set("test.mouse.warp_cursor", PrefValue::Bool(true))
        .unwrap();

    kit.shell_mut().preferences.open_page("Editing");
    kit.settle();

    let reset_btn = find_node(&kit, Role::Button, "Reset Page to Defaults");
    click_pos(&mut kit, reset_btn.bounds.unwrap().center());

    assert_eq!(
        prefs.get("test.editing.auto_neck"),
        Some(PrefValue::Bool(true)),
        "Reset Page to Defaults should restore Editing settings to defaults"
    );
    assert_eq!(
        prefs.get("test.mouse.warp_cursor"),
        Some(PrefValue::Bool(true)),
        "Resetting Editing must leave other pages untouched"
    );
}
