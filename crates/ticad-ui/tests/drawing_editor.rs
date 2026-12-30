//! The drawing editor (T4.049, REQ_OUT_092, ARCH_OUT_007): a drawing opens as a document tab on
//! the canvas and is edited with the same commands, selection and undo as a board.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ticad_doc::commands::{sheets, SheetInfo};
use ticad_doc::{file, Annotation, Drawing, DrawingSheet};
use ticad_engine::command::{Params, Value};
use ticad_model::Point;
use ticad_project::{History, HistoryKind};
use ticad_testkit::{parity_run, standard_registry};
use ticad_ui::app::HeadlessShell;
use ticad_ui::panels::history_versions::VersionsPanel;
use ticad_ui::testkit::UiTestKit;

const MM: i64 = 1_000_000;
/// The width of the window, in pixels and points.
const WIDTH: u32 = 1280;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 100 100) (end 140 120) (stroke (width 0) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
)"#;

/// A temporary project directory with a 40 by 20 mm board, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("ticad-drawing-editor-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("amp.kicad_pcb"), BOARD).unwrap();
        Dir(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("amp.kicad_pcb")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pump_until(shell: &mut HeadlessShell, what: &str, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut i = 0u64;
    while std::time::Instant::now() < deadline {
        i += 1;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(i * 16));
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}: {:?}", shell.visible_strings());
}

/// Runs a command on the active document and lets the shell catch up.
fn run(shell: &mut HeadlessShell, id: &str, params: Params) -> String {
    let r = shell.shell.state.handle.invoke_wait(id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    let _ = shell.step_inputs(Vec::new(), Duration::from_millis(16));
    let rev = shell.shell.state.handle.latest().map(|s| s.rev);
    pump_until(shell, id, |s| s.shell.state.snapshot.as_ref().map(|s| s.rev) == rev);
    r.text
}

/// Saves as the user does, from the window, so that the tab's unsaved mark follows.
fn save(shell: &mut HeadlessShell) {
    shell.shell.state.send_command("board.save", Params::new());
    pump_until(shell, "the drawing to be saved", |s| !s.shell.documents.active_is_unsaved() && !s.shell.state.handle.is_unsaved());
}

/// Whether the canvas draws the left edge of `sheet`'s frame, as the view stands.
fn frame_is_drawn(shell: &HeadlessShell, sheet: &SheetInfo) -> bool {
    let rect = shell.regions().canvas.expect("a canvas");
    let view = shell.shell.state.view_handle().expect("a view").state();
    let x = (f64::from(rect.center().x) + (sheet.frame().min.x - view.center.x) as f64 / view.nm_per_px) as usize;
    let y = rect.center().y as usize;
    let pixels = shell.screenshot_rgba();
    let at = |x: usize| &pixels[(y * WIDTH as usize + x) * 4..][..3];
    (x - 2..=x + 2).any(|edge| at(edge) != at(x + 8))
}

fn current_sheets(shell: &HeadlessShell) -> Vec<SheetInfo> {
    sheets(&shell.shell.state.snapshot.as_ref().expect("a document is open").board)
}

fn text(s: &str) -> Params {
    Params::new().text("sheet", s)
}

fn length(nm: i64) -> Value {
    Value::Length(nm)
}

fn add_text(shell: &mut HeadlessShell, text: &str, at: Point) {
    let p = Params::new().text("text", text).text("layer", "Cmts.User").with("x", length(at.x)).with("y", length(at.y));
    run(shell, "text.add", p);
}

fn text_values(path: &Path, sheet: usize) -> Vec<(String, Point)> {
    let drawing = file::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    drawing.sheets[sheet]
        .annotations
        .iter()
        .filter_map(|a| match a {
            Annotation::Text(t) => Some((t.text.clone(), t.at)),
            _ => None,
        })
        .collect()
}

// req: REQ_OUT_092
#[test]
fn req_out_092_multi_sheet_drawing_editor() {
    let dir = Dir::new("ui");
    let drawing = dir.0.join("fab.ticad_dwg");
    let mut shell = HeadlessShell::new_with_private_jobs(Some(dir.board()), [WIDTH, 800]).expect("start shell");
    shell.render_initial();
    pump_until(&mut shell, "the board", |s| s.shell.state.snapshot.is_some());

    // A new drawing opens in a tab of its own, beside the board.
    run(&mut shell, "drawing.new", Params::new().text("path", "fab.ticad_dwg"));
    pump_until(&mut shell, "the drawing tab", |s| {
        s.shell.documents.len() == 2 && s.shell.state.board_path.as_deref() == Some(drawing.as_path()) && s.shell.state.snapshot.is_some()
    });
    assert_eq!(shell.shell.documents.tab_titles(), ["amp.kicad_pcb", "fab.ticad_dwg"]);
    assert!(current_sheets(&shell).is_empty());
    // UIG-103: an empty drawing says what to do.
    pump_until(&mut shell, "the empty-drawing placeholder", |s| s.visible_strings().iter().any(|t| t.contains("This drawing has no sheets")));

    for name in ["Fabrication", "Assembly", "Details"] {
        run(&mut shell, "drawing.add_sheet", Params::new().text("name", name).text("paper", "A4"));
    }
    let all = current_sheets(&shell);
    assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Fabrication", "Assembly", "Details"]);
    assert!(!shell.visible_strings().iter().any(|t| t.contains("This drawing has no sheets")));

    // The Sheets panel lists the sheets.
    run(&mut shell, "panel.show", Params::new().text("id", "sheets"));
    pump_until(&mut shell, "the Sheets panel", |s| {
        ["Sheets", "Fabrication", "Assembly", "Details"].iter().all(|n| s.visible_strings().iter().any(|t| t == n))
    });

    // A view and a text on sheet 2, with the drawing command and the board's own text command.
    let second = all[1].origin;
    let place = text("2").with("x", length(20 * MM)).with("y", length(30 * MM)).text("scale", "2:1");
    run(&mut shell, "drawing.place_view", place);
    add_text(&mut shell, "deburr all edges", second + Point::new(10 * MM, 150 * MM));
    add_text(&mut shell, "not wanted", second + Point::new(10 * MM, 170 * MM));
    assert_eq!(current_sheets(&shell)[1].views, 1);

    // Switch sheets: the view moves to the sheet, and the document does not change.
    let rev = shell.shell.state.snapshot.as_ref().unwrap().rev;
    let mut seen = Vec::new();
    for sheet in ["3", "Fabrication"] {
        run(&mut shell, "drawing.goto_sheet", text(sheet));
        let view = shell.shell.state.view_handle().expect("a view").state();
        seen.push(view);
    }
    assert_ne!(seen[0], seen[1], "going to another sheet moves the canvas view");
    assert_eq!(shell.shell.state.snapshot.as_ref().unwrap().rev, rev);
    // The sheet is drawn, although a board hides the layer its frame stands on.
    let first = current_sheets(&shell)[0].clone();
    pump_until(&mut shell, "the sheet's frame on the canvas", |s| frame_is_drawn(s, &first));

    // Undo, on whatever sheet is shown, takes back the newest edit.
    run(&mut shell, "edit.undo", Params::new());
    assert!(shell.shell.state.handle.is_unsaved());

    save(&mut shell);
    assert!(!shell.shell.state.handle.is_unsaved());
    assert_eq!(std::fs::read_to_string(dir.board()).unwrap(), BOARD, "the board is not touched");
    assert_eq!(text_values(&drawing, 1), [("deburr all edges".to_owned(), Point::new(10 * MM, 150 * MM))]);
    assert!(text_values(&drawing, 0).is_empty() && text_values(&drawing, 2).is_empty());
    let saved = std::fs::read_to_string(&drawing).unwrap();

    // Close the drawing and reopen it: the same sheets, view and text.
    run(&mut shell, "board.close", Params::new());
    pump_until(&mut shell, "the drawing to close", |s| s.shell.documents.len() == 1);
    run(&mut shell, "board.open", Params::new().text("path", &drawing.to_string_lossy()));
    pump_until(&mut shell, "the drawing to reopen", |s| {
        s.shell.documents.len() == 2 && s.shell.state.board_path.as_deref() == Some(drawing.as_path()) && s.shell.state.snapshot.is_some()
    });
    let again = current_sheets(&shell);
    assert_eq!(again.iter().map(|s| (s.name.as_str(), s.views)).collect::<Vec<_>>(), [("Fabrication", 0), ("Assembly", 1), ("Details", 0)]);
    assert!(!shell.shell.state.handle.is_unsaved());
    let loaded = file::parse(&saved).unwrap();
    let view = &loaded.sheets[1].views[0];
    assert_eq!((view.at, view.scale.paper, view.scale.board), (Point::new(20 * MM, 30 * MM), 2, 1));
    // Saving what was just opened writes the same bytes.
    save(&mut shell);
    assert_eq!(std::fs::read_to_string(&drawing).unwrap(), saved);
}

/// Writes a drawing with these sheets as `name` in the project.
fn write_drawing(dir: &Dir, name: &str, sheet_names: &[&str]) -> PathBuf {
    let sheets = sheet_names
        .iter()
        .enumerate()
        .map(|(i, n)| std::sync::Arc::new(DrawingSheet { uuid: format!("s{i}"), name: (*n).to_owned(), ..Default::default() }))
        .collect();
    let path = dir.0.join(name);
    std::fs::write(&path, file::to_text(&Drawing { sheets, ..Default::default() })).unwrap();
    path
}

fn kit_pump(kit: &mut UiTestKit, what: &str, mut pred: impl FnMut(&UiTestKit) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::time::Instant::now() < deadline {
        kit.step_frame();
        if pred(kit) {
            kit.settle();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let names: Vec<String> = kit.widget_tree().into_iter().filter_map(|n| n.name).collect();
    panic!("timed out waiting for {what}: {names:?}");
}

fn kit_sheets(kit: &UiTestKit) -> Vec<SheetInfo> {
    kit.shell().state.snapshot.as_ref().map(|s| sheets(&s.board)).unwrap_or_default()
}

fn kit_names(kit: &UiTestKit) -> Vec<String> {
    kit_sheets(kit).into_iter().map(|s| s.name).collect()
}

/// A point of the name cell of the table row of the sheet `name`.
fn name_cell(kit: &UiTestKit, name: &str) -> egui::Pos2 {
    let row = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.name.as_deref().is_some_and(|label| label.contains(name) && label.contains(" | ")))
        .and_then(|n| n.bounds)
        .unwrap_or_else(|| panic!("no table row for sheet {name}"));
    // The name column follows the narrow number column.
    egui::pos2(row.left() + 50.0, row.center().y)
}

fn press(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
}

fn button_disabled(kit: &UiTestKit, name: &str) -> bool {
    kit.find_by_name(name).unwrap_or_else(|| panic!("no button {name}")).disabled
}

/// The empty drawing's button and the Sheets panel's buttons, rows and name cells each send their
/// command.
// req: REQ_OUT_092
#[test]
fn sheets_panel_and_placeholder_drive_the_drawing_commands() {
    let dir = Dir::new("panel");
    let drawing = write_drawing(&dir, "fab.ticad_dwg", &[]);
    let mut kit = UiTestKit::new(Some(&drawing), [WIDTH, 800]).expect("start shell");
    kit.render_initial();
    kit_pump(&mut kit, "the placeholder", |k| k.find_by_name("Add Sheet").is_some());

    // The placeholder of a drawing without sheets adds the first one.
    kit.click_by_name("Add Sheet").expect("the placeholder's button");
    kit_pump(&mut kit, "the first sheet", |k| kit_names(k) == ["Sheet 1"]);

    kit.shell_mut().state.send_command("panel.show", Params::new().text("id", "sheets"));
    kit_pump(&mut kit, "the Sheets panel", |k| k.find_by_name("Remove Sheet").is_some());
    assert!(button_disabled(&kit, "Remove Sheet"), "no sheet is selected");

    kit.click_by_name("Add Sheet").expect("the panel's button");
    kit_pump(&mut kit, "the second sheet", |k| kit_names(k) == ["Sheet 1", "Sheet 2"]);

    // Selecting a row goes to that sheet.
    let view = |k: &UiTestKit| k.shell().state.view_handle().expect("a view").state();
    let before = view(&kit);
    kit.click_pos(name_cell(&kit, "Sheet 2"));
    kit_pump(&mut kit, "the view to move to the sheet", |k| view(k) != before);
    let second = kit_sheets(&kit)[1].frame();
    assert!((view(&kit).center.x - (second.min.x + second.max.x) / 2).abs() < MM, "{:?}", view(&kit));
    assert!(!button_disabled(&kit, "Remove Sheet"));

    // The name is edited in place.
    press(&mut kit, egui::Key::F2, egui::Modifiers::NONE);
    press(&mut kit, egui::Key::A, egui::Modifiers::COMMAND);
    kit.feed_event(egui::Event::Text("Assembly".to_owned()));
    press(&mut kit, egui::Key::Enter, egui::Modifiers::NONE);
    kit_pump(&mut kit, "the new name", |k| kit_names(k) == ["Sheet 1", "Assembly"]);

    kit.click_by_name("Remove Sheet").expect("remove the selected sheet");
    kit_pump(&mut kit, "the sheet to go", |k| kit_names(k) == ["Sheet 1"]);
    assert!(button_disabled(&kit, "Remove Sheet"), "the selected sheet is gone");
}

/// A history is named by file stem, so the drawing beside `amp.kicad_pcb` must not be given the
/// board's versions, and showing the panel on a drawing creates no history directory.
// req: REQ_OUT_092
#[test]
fn versions_panel_has_no_history_for_a_drawing() {
    const PLACEHOLDER: &str = "A drawing has no local history.";
    let dir = Dir::new("versions");
    History::open(dir.board()).unwrap().record(BOARD, HistoryKind::Save).unwrap();
    for name in ["amp.ticad_dwg", "fab.ticad_dwg"] {
        let drawing = write_drawing(&dir, name, &["One"]);
        let mut kit = UiTestKit::new(Some(&drawing), [WIDTH, 800]).expect("start shell");
        kit.render_initial();
        kit_pump(&mut kit, "the drawing", |k| k.shell().state.snapshot.is_some());
        kit.shell_mut().state.send_command("panel.show", Params::new().text("id", "versions"));
        // Said only once the panel has looked at the open document.
        kit_pump(&mut kit, "the placeholder", |k| k.widget_tree().iter().any(|n| n.name.as_deref().is_some_and(|l| l.contains(PLACEHOLDER))));
        let panel = kit.shell().workspace.panel::<VersionsPanel>("versions").expect("the Versions panel");
        assert!(panel.rows_handle().lock().unwrap().is_empty(), "{name} lists versions");
        assert!(button_disabled(&kit, "Restore Version"));
    }
    assert!(!History::dir_for_board(&dir.0.join("fab.ticad_dwg")).exists());
}

/// Each drawing command does the same through the registry, tl and MCP.
// req: REQ_OUT_092
#[test]
fn drawing_commands_identical_through_registry_tl_and_mcp() {
    let dir = Dir::new("parity");
    let one = "drawing.add_sheet name=First";
    let two = "drawing.add_sheet name=Second paper=A3";
    let new = "drawing.new fab.ticad_dwg";
    let cases: &[(&[&str], &str)] = &[
        (&[], "drawing.new fab.ticad_dwg"),
        (&[new], "drawing.add_sheet name=Notes paper=A3 portrait=true"),
        (&[new, one, two], "drawing.remove_sheet First"),
        (&[new, one, two], "drawing.rename_sheet 2 Assembly"),
        (&[new, one, two], "drawing.place_view 2 30 40 scale=1:2 layers=F.Cu,Edge.Cuts region=100,100,120,110"),
        (&[new, one, two], "drawing.goto_sheet Second"),
    ];
    let reg = standard_registry();
    let mut covered: Vec<String> = Vec::new();
    for (pre, line) in cases {
        let (id, params) = ticad_dsl::generated::parse_line(&reg, line).expect("line parses").expect("line names a command");
        let read_only = reg.get(&id).expect("registered").read_only;
        if read_only {
            ticad_testkit::parity_reply_run(&standard_registry, &dir.board(), pre, &id, params);
        } else {
            let line = (*line).to_owned();
            let out = parity_run(&standard_registry, &dir.board(), pre, &id, params, move |_, _| line);
            // Creating a drawing opens a new document; every edit of one is one undo step.
            assert_eq!(out.steps, i64::from(id != "drawing.new"), "{id}");
        }
        covered.push(id);
    }
    covered.sort();
    let mut registered: Vec<String> = reg.iter().filter(|s| s.id.starts_with("drawing.")).map(|s| s.id.clone()).collect();
    registered.sort();
    assert_eq!(covered, registered, "every drawing command is compared");
}
