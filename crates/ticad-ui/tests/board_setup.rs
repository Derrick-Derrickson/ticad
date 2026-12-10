mod common;

use egui::accesskit::Role;
use std::collections::BTreeMap;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_model::numeric::LengthUnit;
use ticad_model::Board;
use ticad_ui::dialogs::board_setup::{BoardSetupDialog, BoardSetupPage};
use ticad_ui::widgets::{FieldKind, FieldValue, FormField, FormSection};

const EXPECTED_PAGES: [&str; 8] = [
    "Layer Stack",
    "Layers",
    "Text & Graphics",
    "Design Rules",
    "Net Classes",
    "Mask & Paste",
    "Predefined Sizes",
    "Formatting",
];

fn find_node(
    kit: &ticad_ui::testkit::UiTestKit,
    role: Role,
    name: &str,
) -> ticad_ui::testkit::AccessibleNode {
    kit.widget_tree()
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

struct UnregisteredCommandPage;

impl BoardSetupPage for UnregisteredCommandPage {
    fn id(&self) -> &'static str {
        "unregistered_test_page"
    }

    fn title(&self) -> String {
        "Unregistered Test".to_owned()
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.not_registered_yet"]
    }

    fn sections(
        &self,
        _board: &Board,
        _pending: &BTreeMap<String, String>,
        _unit: LengthUnit,
    ) -> Vec<FormSection> {
        vec![FormSection::new(
            "Test Section",
            vec![FormField::new(
                "test.readonly_field",
                "Test field",
                FieldKind::Text,
                FieldValue::Text("locked-value".to_owned()),
            )],
        )]
    }
}

// req: REQ_BRD_060
#[test]
fn req_brd_060_single_board_setup_dialog_lists_all_pages() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.render_initial();

    // UIG-091: opening Board Setup while Preferences is open closes Preferences.
    kit.shell_mut().preferences.open();
    kit.settle();
    assert!(kit.shell().preferences.is_open());

    // Invoke `board.setup` via the command registry.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new())
        .recv()
        .expect("board.setup reply");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();

    assert!(
        kit.shell().board_setup.is_open(),
        "Board Setup dialog should open via board.setup"
    );
    assert!(
        !kit.shell().preferences.is_open(),
        "Opening Board Setup must close Preferences (UIG-091)"
    );

    // Every canonical page from REQ_BRD_060 must be listed in the single dialog's sidebar.
    let page_titles: Vec<String> = kit
        .shell()
        .board_setup
        .pages()
        .iter()
        .map(|p| p.title())
        .collect();
    for expected in EXPECTED_PAGES {
        assert!(
            page_titles.iter().any(|t| t == expected),
            "missing Board Setup page '{expected}' in {page_titles:?}"
        );
        assert!(
            kit.widget_tree()
                .iter()
                .any(|n| n.name.as_deref() == Some(expected)),
            "sidebar should display page '{expected}'"
        );
    }

    // `board.setup <PAGE>` opens directly at the requested page.
    let reply = kit
        .shell()
        .state
        .handle
        .invoke("board.setup", Params::new().text("page", "formatting"))
        .recv()
        .expect("board.setup formatting reply");
    assert!(!reply.is_error, "{}", reply.text);
    kit.feed_events(vec![]);
    kit.settle();
    assert_eq!(kit.shell().board_setup.selected_page_id(), "formatting");

    // Sidebar search filters pages (UIG-094).
    let search_node = find_node(&kit, Role::Search, "Search board setup");
    let center = search_node.bounds.expect("search bounds").center();
    click_pos(&mut kit, center);
    kit.feed_events(vec![egui::Event::Text("mask".to_owned())]);
    kit.settle();
    assert!(
        kit.widget_tree()
            .iter()
            .any(|n| n.name.as_deref() == Some("Mask & Paste")),
        "searching 'mask' should keep 'Mask & Paste' visible"
    );
    assert!(
        !kit.widget_tree()
            .iter()
            .any(|n| n.name.as_deref() == Some("Formatting")),
        "searching 'mask' should filter out 'Formatting'"
    );

    // Clear search and verify a page whose ARCH_EDIT_001 commands are not registered
    // shows its values read-only with the reason.
    kit.shell_mut().board_setup.clear_search();
    kit.shell_mut()
        .board_setup
        .register_page(Box::new(UnregisteredCommandPage));
    kit.shell_mut()
        .board_setup
        .open_page("unregistered_test_page");
    kit.feed_events(vec![]);
    kit.settle();

    assert!(
        kit.shell()
            .board_setup
            .is_selected_page_read_only(&kit.shell().state),
        "page with unregistered commands must be read-only"
    );

    let tree = kit.widget_tree();
    assert!(
        tree.iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.contains("setup.not_registered_yet"))
        }),
        "read-only reason naming missing command should be shown; tree={:?}",
        tree.iter().filter_map(|n| n.name.as_deref()).collect::<Vec<_>>()
    );
    let field_node = tree
        .iter()
        .find(|n| n.name.as_deref() == Some("Test field:"))
        .expect("read-only test field visible");
    let _ = field_node;
}

#[test]
fn board_setup_applies_as_one_commit() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.render_initial();

    // Verify full registry has setup.set registered.
    assert!(registry().get("setup.set").is_some());

    let orig_clearance = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance")
        .text;
    let orig_mask = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
        .recv()
        .expect("get pad_to_mask")
        .text;
    let orig_sheet = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "sheet.size"))
        .recv()
        .expect("get sheet.size")
        .text;

    // Open Board Setup and stage edits across three different pages.
    kit.shell_mut().board_setup.open();
    kit.shell_mut()
        .board_setup
        .stage_edit("rules.clearance", "0.33");
    kit.shell_mut()
        .board_setup
        .stage_edit("rules.pad_to_mask", "0.08");
    kit.shell_mut()
        .board_setup
        .stage_edit("sheet.size", "A3");
    kit.feed_events(vec![]);
    kit.settle();

    // Before Save/Apply, the board must remain unchanged.
    let before_clearance = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance before save")
        .text;
    assert_eq!(before_clearance, orig_clearance);

    // Click Save (confirming button) to apply all staged edits as a single commit and close.
    kit.click_by_name("Save").expect("click Save button");
    kit.feed_events(vec![]);
    kit.settle();

    assert!(
        !kit.shell().board_setup.is_open(),
        "Save should close Board Setup after committing"
    );

    let after_clearance = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance after save")
        .text;
    let after_mask = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
        .recv()
        .expect("get pad_to_mask after save")
        .text;
    let after_sheet = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "sheet.size"))
        .recv()
        .expect("get sheet.size after save")
        .text;
    assert_eq!(after_clearance.trim(), "0.33");
    assert_eq!(after_mask.trim(), "0.08");
    assert_eq!(after_sheet.trim(), "A3");

    // One single undo step must revert all three edits across the three pages.
    let undo_reply = kit
        .shell()
        .state
        .handle
        .invoke("edit.undo", Params::new())
        .recv()
        .expect("undo reply");
    assert!(!undo_reply.is_error, "{}", undo_reply.text);
    kit.settle();

    let undone_clearance = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance after undo")
        .text;
    let undone_mask = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.pad_to_mask"))
        .recv()
        .expect("get pad_to_mask after undo")
        .text;
    let undone_sheet = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "sheet.size"))
        .recv()
        .expect("get sheet.size after undo")
        .text;
    assert_eq!(undone_clearance, orig_clearance);
    assert_eq!(undone_mask, orig_mask);
    assert_eq!(undone_sheet, orig_sheet);

    // Cancel discards staged edits without touching the board.
    kit.shell_mut().board_setup.open();
    kit.shell_mut()
        .board_setup
        .stage_edit("rules.clearance", "0.77");
    kit.feed_events(vec![]);
    kit.settle();
    kit.click_by_name("Cancel").expect("click Cancel button");
    kit.feed_events(vec![]);
    kit.settle();
    assert!(!kit.shell().board_setup.is_open());
    let after_cancel = kit
        .shell()
        .state
        .handle
        .invoke("setup.get", Params::new().text("name", "rules.clearance"))
        .recv()
        .expect("get clearance after cancel")
        .text;
    assert_eq!(after_cancel, orig_clearance);

    let _ = BoardSetupDialog::new();
}
