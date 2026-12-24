//! Import Board dialog (T4.084, REQ_LIB_171, ARCH_IO_003), driven with the test importer.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use ticad_engine::command::{Params, Value};
use ticad_model::LayerId;
use ticad_ui::dialogs::import_board::{mapping_path, REPORT_PANEL_ID};
use ticad_ui::testkit::UiTestKit;

const BOARD: &str = "#!ticad-test-board
layer L_TOP TopCopper
layer TopOverlay
layer BottomOverlay
layer Scribbles
net N1
track L_TOP 0 0 10 0 0.25 N1
track L_TOP 0 1 10 1 0.25 N1
track TopOverlay 0 2 10 2 0.15
track BottomOverlay 0 3 10 3 0.15
track Scribbles 0 4 10 4 0.15
";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-import-dialog-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        std::fs::write(dir.join("foreign.tiny"), BOARD).expect("write test board");
        Self(dir)
    }

    fn board(&self) -> PathBuf {
        self.0.join("foreign.tiny")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for(kit: &mut UiTestKit, what: &str, done: impl Fn(&mut UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(kit) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        kit.step_frames(1);
        std::thread::sleep(Duration::from_millis(5));
    }
    kit.settle();
}

/// Invoke `import.board` the way the menu or palette does, and wait for the layer table.
fn open_dialog(kit: &mut UiTestKit, board: &std::path::Path) {
    let params = Params::new().with("file", Value::Text(board.display().to_string()));
    kit.shell_mut().state.send_command("import.board", params);
    // A menu or palette sends the command inside a frame; give the shell one here.
    kit.feed_events(Vec::new());
    wait_for(kit, "the layer table", |kit| !kit.shell().import_board.rows().is_empty());
}

/// Accessible name of a layer's drop-down showing `native`.
fn drop_down(layer: &str, native: &str) -> String {
    format!("Native layer for {layer}: {native}")
}

fn pick(kit: &mut UiTestKit, layer: &str, from: &str, to: &str) {
    kit.click_by_name(&drop_down(layer, from)).expect("open the drop-down");
    let item = kit
        .find_all_by_name(to)
        .into_iter()
        .rfind(|n| n.role == Role::Button)
        .unwrap_or_else(|| panic!("no drop-down entry {to}"));
    kit.click_pos(item.bounds.expect("entry bounds").center());
    assert!(
        kit.find_by_name(&drop_down(layer, to)).is_some(),
        "{layer} must show {to} after picking it"
    );
}

fn track_layers(kit: &UiTestKit) -> Vec<LayerId> {
    let snapshot = kit.shell().state.handle.latest().expect("imported board");
    snapshot.board.tracks.iter().map(|t| t.layer).collect()
}

// req: REQ_LIB_171
#[test]
fn req_lib_171_layer_mapping_dialog_auto_matches_and_lets_user_remap_or_drop() {
    let scratch = Scratch::new("remap");
    let mut kit = common::start_shell([1280, 800]);
    kit.shell_mut().register_default_panels();
    open_dialog(&mut kit, &scratch.board());

    // Nothing is imported before the user decides.
    assert!(kit.shell().state.handle.latest().is_none());

    // The automatic match and the object count of every layer are shown.
    let (top, silk_f, silk_b) = (LayerId::F_CU.name(), LayerId::F_SILKS.name(), LayerId::B_SILKS.name());
    for (layer, native, objects) in [
        ("L_TOP", top.as_str(), 2),
        ("TopOverlay", silk_f.as_str(), 1),
        ("BottomOverlay", silk_b.as_str(), 1),
        ("Scribbles", "Drop layer", 1),
    ] {
        assert!(kit.find_by_name(&drop_down(layer, native)).is_some(), "{layer} auto match {native}");
        let row = kit.shell().import_board.rows().iter().find(|r| r.name == layer).expect("row");
        assert_eq!(row.objects, objects, "{layer} object count");
    }

    let b_cu = LayerId::B_CU.name();
    pick(&mut kit, "TopOverlay", &silk_f, &b_cu);
    pick(&mut kit, "BottomOverlay", &silk_b, "Drop layer");

    kit.click_by_name("Import").expect("Import button");
    wait_for(&mut kit, "the import", |kit| kit.shell().state.handle.latest().is_some());
    wait_for(&mut kit, "the report panel", |kit| {
        kit.shell().is_panel_visible(REPORT_PANEL_ID) && kit.find_by_name("Import Report").is_some()
    });

    assert!(!kit.shell().import_board.is_open());
    assert_eq!(track_layers(&kit), vec![LayerId::F_CU, LayerId::F_CU, LayerId::B_CU]);
    let report = kit
        .shell()
        .state
        .handle
        .query(|e| e.last_import_report().cloned())
        .flatten()
        .expect("translation report");
    for dropped in ["layer:BottomOverlay", "layer:Scribbles"] {
        assert!(report.entries().iter().any(|e| e.item == dropped), "report lists {dropped}");
    }
    assert!(!report.entries().iter().any(|e| e.item == "layer:TopOverlay"));
}

// Infrastructure test, no requirement: a saved mapping is the `map=` text and is applied when the
// file is opened again; dropping a layer named like a native one drops it.
#[test]
fn saved_layer_mapping_is_applied_when_the_file_is_opened_again() {
    let scratch = Scratch::new("save");
    let board = scratch.board();
    std::fs::write(&board, "#!ticad-test-board\ntrack F.Cu 0 0 1 0 0.25\ntrack B.Cu 0 1 1 1 0.25\n")
        .expect("write test board");
    let mut kit = common::start_shell([1280, 800]);
    open_dialog(&mut kit, &board);
    let (f_cu, b_cu) = (LayerId::F_CU.name(), LayerId::B_CU.name());
    pick(&mut kit, "F.Cu", &f_cu, "Drop layer");
    kit.click_by_name("Save Mapping").expect("Save Mapping button");

    let saved = std::fs::read_to_string(mapping_path(&board)).expect("saved mapping");
    assert_eq!(saved.trim(), format!("B.Cu={b_cu},F.Cu=-"));

    kit.click_by_name("Cancel").expect("Cancel button");
    assert!(!kit.shell().import_board.is_open());
    assert!(kit.shell().state.handle.latest().is_none(), "Cancel imports nothing");

    open_dialog(&mut kit, &board);
    assert!(kit.find_by_name(&drop_down("F.Cu", "Drop layer")).is_some());
    kit.click_by_name("Import").expect("Import button");
    wait_for(&mut kit, "the import", |kit| kit.shell().state.handle.latest().is_some());
    assert_eq!(track_layers(&kit), vec![LayerId::B_CU]);
}

// Infrastructure test, no requirement: Escape closes an open drop-down first, then the dialog.
#[test]
fn escape_closes_an_open_drop_down_before_the_dialog() {
    let scratch = Scratch::new("escape");
    let mut kit = common::start_shell([1280, 800]);
    open_dialog(&mut kit, &scratch.board());
    kit.click_by_name(&drop_down("L_TOP", &LayerId::F_CU.name())).expect("open the drop-down");
    assert!(kit.find_by_name("Drop layer").is_some());

    press_escape(&mut kit);
    assert!(kit.shell().import_board.is_open(), "the first Escape closes only the drop-down");

    press_escape(&mut kit);
    assert!(!kit.shell().import_board.is_open(), "the second Escape closes the dialog");
}

// Infrastructure test, no requirement: the layer table is operated with keys only (UIG-102).
#[test]
fn layer_table_is_usable_from_the_keyboard() {
    let scratch = Scratch::new("keys");
    let mut kit = common::start_shell([1280, 800]);
    open_dialog(&mut kit, &scratch.board());
    let (f_cu, b_cu) = (LayerId::F_CU.name(), LayerId::B_CU.name());
    let (silk_f, silk_b) = (LayerId::F_SILKS.name(), LayerId::B_SILKS.name());

    let first = drop_down("L_TOP", &f_cu);
    tab_to(&mut kit, &first);
    press(&mut kit, egui::Key::ArrowDown);
    assert_eq!(focused_name(&kit), drop_down("TopOverlay", &silk_f));
    press(&mut kit, egui::Key::ArrowUp);
    assert_eq!(focused_name(&kit), first);
    press(&mut kit, egui::Key::ArrowDown);

    // F2 opens the drop-down; Escape closes only the drop-down and keeps the row.
    press(&mut kit, egui::Key::F2);
    assert!(kit.find_by_name("Drop layer").is_some(), "F2 opens the drop-down");
    press(&mut kit, egui::Key::ArrowUp);
    press(&mut kit, egui::Key::Escape);
    assert!(kit.shell().import_board.is_open());
    assert!(kit.find_by_name("Drop layer").is_none());
    assert_eq!(focused_name(&kit), drop_down("TopOverlay", &silk_f), "Escape changes nothing");

    // Space opens it too.
    press(&mut kit, egui::Key::Space);
    assert!(kit.find_by_name("Drop layer").is_some(), "Space opens the drop-down");
    press(&mut kit, egui::Key::Escape);

    // Enter opens it, the arrows pick and Enter confirms: F.Silkscreen is two below B.Cu.
    press(&mut kit, egui::Key::Enter);
    assert!(kit.find_by_name("Drop layer").is_some(), "Enter opens the drop-down");
    press(&mut kit, egui::Key::ArrowUp);
    press(&mut kit, egui::Key::ArrowUp);
    press(&mut kit, egui::Key::Enter);
    assert!(kit.find_by_name("Drop layer").is_none(), "Enter closes the drop-down");
    assert_eq!(focused_name(&kit), drop_down("TopOverlay", &b_cu));

    // Ctrl+C copies the visible rows as tab-separated text.
    copy(&mut kit);
    let all = format!(
        "L_TOP\t2\t{f_cu}\nTopOverlay\t1\t{b_cu}\nBottomOverlay\t1\t{silk_b}\nScribbles\t1\tDrop layer\n"
    );
    assert_eq!(kit.shell().import_board.tsv(), all);
    assert_eq!(kit.copied_text(), Some(all.as_str()));

    tab_to(&mut kit, "Import");
    press(&mut kit, egui::Key::Enter);
    wait_for(&mut kit, "the import", |kit| kit.shell().state.handle.latest().is_some());
    assert_eq!(track_layers(&kit), vec![LayerId::F_CU, LayerId::F_CU, LayerId::B_CU, LayerId::B_SILKS]);
}

// Infrastructure test, no requirement: Ctrl+C copies only the rows that pass the filter.
#[test]
fn copy_takes_only_the_filtered_layers() {
    let scratch = Scratch::new("copy");
    let mut kit = common::start_shell([1280, 800]);
    open_dialog(&mut kit, &scratch.board());

    tab_to(&mut kit, "Filter layers");
    kit.feed_events(vec![egui::Event::Text("overlay".to_owned())]);
    // Leave the text field, where Ctrl+C copies the field's own text.
    press(&mut kit, egui::Key::Tab);
    copy(&mut kit);
    let shown = format!(
        "TopOverlay\t1\t{}\nBottomOverlay\t1\t{}\n",
        LayerId::F_SILKS.name(),
        LayerId::B_SILKS.name()
    );
    assert_eq!(kit.shell().import_board.tsv(), shown);
    assert_eq!(kit.copied_text(), Some(shown.as_str()));
}

// Infrastructure test, no requirement: saved entries for layers the file lacks are reported.
#[test]
fn saved_entries_that_match_no_layer_are_reported() {
    let scratch = Scratch::new("partial");
    let board = scratch.board();
    std::fs::write(mapping_path(&board), format!("L_TOP={},Gone=-\n", LayerId::B_CU.name()))
        .expect("write saved mapping");
    let mut kit = common::start_shell([1280, 800]);
    open_dialog(&mut kit, &board);

    assert!(kit.find_by_name(&drop_down("L_TOP", &LayerId::B_CU.name())).is_some());
    let notice = "Applied the saved layer mapping. Ignored entries that match no layer: 1.";
    let plain: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .map(|n| n.replace(['\u{2068}', '\u{2069}'], ""))
        .collect();
    assert!(plain.iter().any(|n| n == notice), "notice shown: {plain:?}");
}

fn press(kit: &mut UiTestKit, key: egui::Key) {
    for pressed in [true, false] {
        kit.feed_events(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    kit.settle();
}

fn press_escape(kit: &mut UiTestKit) {
    press(kit, egui::Key::Escape);
}

fn copy(kit: &mut UiTestKit) {
    // The window system turns Ctrl+C into this event.
    kit.feed_events(vec![egui::Event::Copy]);
    kit.settle();
}

fn focused_name(kit: &UiTestKit) -> String {
    kit.focused_node().and_then(|n| n.name).unwrap_or_default()
}

/// Press Tab until the widget called `name` has the focus.
fn tab_to(kit: &mut UiTestKit, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..80 {
        seen.push(focused_name(kit));
        if focused_name(kit) == name {
            return;
        }
        press(kit, egui::Key::Tab);
    }
    panic!("Tab never reached {name}: {seen:?}");
}
