//! The Project panel (T5.023, REQ_UI_238, REQ_UI_241): the tree of the open board's project,
//! what activating each kind of file does, and the version-control status of every row.

mod common;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use ticad_engine::command::{Params, Value};
use ticad_ui::panels::library::{LibrariesPanel, PANEL_ID as LIBRARIES};
use ticad_ui::panels::project::{ProjectPanel, PANEL_ID};

const BOARD: &str = "(kicad_pcb (version 20240108) (generator \"pcbnew\") (generator_version \"8.0\")\n\
  (general (thickness 1.6)) (paper \"A4\")\n\
  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n  (net 0 \"\"))\n";

const FOOTPRINT: &str = "(footprint \"R\" (layer \"F.Cu\"))\n";
const LOCAL: &str = "Local (local.pretty)";

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write file");
}

/// A project with a file of every group.
fn fixture(dir: &Path) {
    write(dir, "demo.kicad_pcb", BOARD);
    write(dir, "second.kicad_pcb", BOARD);
    write(dir, "demo.kicad_pro", "{}\n");
    write(dir, "demo.kicad_dru", "(version 1)\n");
    let lib = |name: &str| format!("(lib (name \"{name}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/{}.pretty\"))", name.to_lowercase());
    write(dir, "fp-lib-table", &format!("(fp_lib_table {} {})\n", lib("Local"), lib("Gone")));
    write(dir, "local.pretty/R.kicad_mod", FOOTPRINT);
    write(dir, "gerbers/demo-F_Cu.gbr", "G04*\n");
    write(dir, "notes.txt", "notes\n");
}

fn wait(kit: &mut UiTestKit, what: &str, mut done: impl FnMut(&mut UiTestKit) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(kit) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        kit.step_frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    kit.settle();
}

/// The widgets called `name` in the leading dock, where the Project panel is.
fn in_panel(kit: &UiTestKit, name: &str) -> Vec<AccessibleNode> {
    let canvas = kit.regions().canvas.expect("canvas").min.x;
    let mut found = kit.find_all_by_name(name);
    found.retain(|n| n.bounds.is_some_and(|b| b.center().x < canvas));
    found
}

fn node(kit: &UiTestKit, name: &str) -> AccessibleNode {
    in_panel(kit, name).pop().unwrap_or_else(|| panic!("no widget named {name:?} in the panel"))
}

fn centre(kit: &UiTestKit, name: &str) -> egui::Pos2 {
    node(kit, name).bounds.expect("bounds").center()
}

fn wait_for(kit: &mut UiTestKit, name: &str) {
    wait(kit, name, |kit| kit.regions().canvas.is_some() && !in_panel(kit, name).is_empty());
}

fn show_panel(kit: &mut UiTestKit) {
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    // The panel was shown from outside a frame, so input has to bring the next one.
    kit.feed_event(egui::Event::PointerMoved(egui::pos2(1.0, 1.0)));
    kit.settle();
}

fn open(board: &Path) -> UiTestKit {
    let mut kit = UiTestKit::new(Some(board), [1600, 900]).expect("kit");
    kit.render_initial();
    show_panel(&mut kit);
    wait_for(&mut kit, "demo.kicad_pcb");
    kit
}

/// Whether the row of `name` shows `text` as a mark or a status.
fn row_says(kit: &UiTestKit, name: &str, text: &str, role: egui::accesskit::Role) -> bool {
    let Some(row) = in_panel(kit, name).pop().and_then(|n| n.bounds) else { return false };
    kit.find_all_by_name(text)
        .into_iter()
        .any(|n| n.role == role && n.bounds.is_some_and(|b| (b.center().y - row.center().y).abs() < 6.0))
}

/// Wait until the row of `name` shows `status` as icon and as text (UIG-133).
fn wait_status(kit: &mut UiTestKit, name: &str, status: &str) {
    wait(kit, &format!("{name} to be {status}"), |kit| {
        row_says(kit, name, status, egui::accesskit::Role::Image)
            && row_says(kit, name, status, egui::accesskit::Role::Label)
    });
}

fn double_click(kit: &mut UiTestKit, name: &str) {
    let pos = centre(kit, name);
    // Time enough since an earlier click that this one starts anew.
    for _ in 0..40 {
        kit.feed_event(egui::Event::PointerMoved(pos));
    }
    for pressed in [true, false, true, false] {
        kit.feed_event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    kit.settle();
}

fn press(kit: &mut UiTestKit, key: egui::Key) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    kit.settle();
}

fn top(kit: &UiTestKit, name: &str) -> f32 {
    node(kit, name).bounds.expect("bounds").min.y
}

// req: REQ_UI_238
#[test]
fn req_ui_238_project_panel_shows_board_rules_libraries_outputs() {
    let tmp = TempDir::new("project-panel-shows");
    fixture(&tmp.0);
    let mut kit = UiTestKit::new(Some(&tmp.0.join("demo.kicad_pcb")), [1600, 900]).expect("kit");
    kit.render_initial();
    assert!(!kit.shell().workspace.is_panel_visible(PANEL_ID), "hidden by default");
    show_panel(&mut kit);
    wait_for(&mut kit, "demo.kicad_pcb");

    // Each group heads its own files.
    let order = [
        "Boards", "demo.kicad_pcb", "second.kicad_pcb", "Rules", "demo.kicad_dru", "Libraries",
        "Gone (gone.pretty)", LOCAL, "Outputs", "gerbers/demo-F_Cu.gbr", "Other", "demo.kicad_pro",
        "fp-lib-table", "notes.txt",
    ];
    for pair in order.windows(2) {
        assert!(top(&kit, pair[0]) < top(&kit, pair[1]), "{} is above {}", pair[0], pair[1]);
    }
    let screen = kit.screenshot();
    for name in order {
        let pixels = screen.crop(node(&kit, name).bounds.expect("bounds"));
        assert!(pixels.rgba.chunks(4).any(|p| p != &pixels.rgba[..4]), "{name} is not drawn");
    }
    assert!(row_says(&kit, "Gone (gone.pretty)", "Missing", egui::accesskit::Role::Image));
    assert!(row_says(&kit, "Gone (gone.pretty)", "Missing", egui::accesskit::Role::Label));
    assert!(!row_says(&kit, "demo.kicad_pcb", "Unsaved", egui::accesskit::Role::Label));

    // A change to the board that is not saved is marked on its row.
    let handle = &kit.shell().state.handle;
    let reply = ticad_dsl::exec_line(&mut &*handle, "outline 0,0 10,10").expect("outline");
    assert!(!reply.reply.is_error, "{}", reply.reply.text);
    wait(&mut kit, "the unsaved mark", |kit| {
        row_says(kit, "demo.kicad_pcb", "Unsaved", egui::accesskit::Role::Image)
            && row_says(kit, "demo.kicad_pcb", "Unsaved", egui::accesskit::Role::Label)
    });
    assert!(!row_says(&kit, "second.kicad_pcb", "Unsaved", egui::accesskit::Role::Label));

    // A file that appears is listed.
    write(&tmp.0, "extra.kicad_pcb", BOARD);
    wait_for(&mut kit, "extra.kicad_pcb");
}

// req: REQ_UI_238
#[test]
fn req_ui_238_opening_board_sets_project_context() {
    let tmp = TempDir::new("project-panel-context");
    let (first, second) = (tmp.0.join("first"), tmp.0.join("second"));
    write(&first, "alpha.kicad_pcb", BOARD);
    write(&first, "alpha.kicad_dru", "(version 1)\n");
    write(&second, "beta.kicad_pcb", BOARD);
    write(&second, "beta.kicad_dru", "(version 1)\n");

    let mut kit = UiTestKit::new(None, [1600, 900]).expect("kit");
    kit.render_initial();
    show_panel(&mut kit);
    assert!(kit.find_by_name("Open a board to see its project.").is_some());

    kit.shell_mut().open_board(first.join("alpha.kicad_pcb"));
    wait_for(&mut kit, "alpha.kicad_dru");
    assert!(in_panel(&kit, "beta.kicad_dru").is_empty());

    kit.shell_mut().open_board(second.join("beta.kicad_pcb"));
    wait_for(&mut kit, "beta.kicad_dru");
    assert!(in_panel(&kit, "alpha.kicad_dru").is_empty());
    assert!(in_panel(&kit, "alpha.kicad_pcb").is_empty());
}

// Infrastructure test, no requirement (T5.023: what activating each kind of file does).
#[test]
fn project_panel_activates_each_kind() {
    let tmp = TempDir::new("project-panel-activate");
    fixture(&tmp.0);
    let mut kit = open(&tmp.0.join("demo.kicad_pcb"));
    let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let record = opened.clone();
    kit.shell_mut()
        .workspace
        .panel_mut::<ProjectPanel>(PANEL_ID)
        .expect("project panel")
        .set_opener(Box::new(move |path| {
            record.borrow_mut().push(path.to_path_buf());
            Ok(())
        }));

    // An output, from the Open button: the desktop's application.
    let pos = centre(&kit, "gerbers/demo-F_Cu.gbr");
    kit.click_pos(pos);
    assert!(opened.borrow().is_empty(), "selecting does not open");
    let pos = centre(&kit, "Open");
    kit.click_pos(pos);
    assert_eq!(*opened.borrow(), [tmp.0.join("gerbers/demo-F_Cu.gbr")]);

    // Another file, by double click.
    double_click(&mut kit, "notes.txt");
    assert_eq!(opened.borrow().last(), Some(&tmp.0.join("notes.txt")));

    // A library: the browser, at that library.
    double_click(&mut kit, LOCAL);
    assert!(kit.shell().workspace.is_panel_visible(LIBRARIES));
    let libraries = kit.shell().workspace.panel::<LibrariesPanel>(LIBRARIES);
    assert_eq!(libraries.and_then(LibrariesPanel::narrowed_to), Some("Local"));

    // A library closed in the browser is open again when it is activated again.
    let library = "Library Local";
    let rows = |kit: &UiTestKit| {
        let panel = kit.shell().workspace.panel::<LibrariesPanel>(LIBRARIES);
        panel.map_or(0, LibrariesPanel::row_count)
    };
    wait(&mut kit, "the library's row", |kit| {
        !kit.find_all_by_name(library).is_empty() && !kit.shell().workspace.panel::<LibrariesPanel>(LIBRARIES).is_some_and(LibrariesPanel::is_pending_fetch)
    });
    let open_rows = rows(&kit);
    let pos = kit.find_by_name(library).and_then(|n| n.bounds).expect("library row").center();
    kit.click_pos(pos);
    wait(&mut kit, "the library to close", |kit| rows(kit) < open_rows);
    double_click(&mut kit, LOCAL);
    wait(&mut kit, "the library to open", |kit| rows(kit) == open_rows);
    assert!(kit.shell_mut().workspace.hide_panel(LIBRARIES));
    kit.settle();
    assert_eq!(opened.borrow().len(), 2);

    // A missing file is not opened.
    double_click(&mut kit, "Gone (gone.pretty)");
    assert!(!kit.shell().workspace.is_panel_visible(LIBRARIES));
    assert!(kit.shell().state.status.transient.is_some());

    // Rules, from the keyboard: the arrows move and Enter activates.
    let pos = centre(&kit, "Rules");
    kit.click_pos(pos);
    press(&mut kit, egui::Key::ArrowDown);
    assert!(in_panel(&kit, "demo.kicad_dru").is_empty(), "a click on a group closes it");
    press(&mut kit, egui::Key::ArrowUp);
    press(&mut kit, egui::Key::ArrowRight);
    press(&mut kit, egui::Key::ArrowDown);
    assert_eq!(kit.focused_node().and_then(|n| n.name), Some("demo.kicad_dru".to_owned()));
    assert!(!kit.shell().board_setup.is_open());
    press(&mut kit, egui::Key::Enter);
    assert!(kit.shell().board_setup.is_open());
    assert_eq!(kit.shell().board_setup.selected_page_id(), "design_rules");
    kit.shell_mut().board_setup.close();
    kit.settle();

    // A board: its own tab; an open one is switched to, not opened again.
    let active = |kit: &UiTestKit| {
        let path = kit.shell().state.board_path.clone();
        path.and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    };
    double_click(&mut kit, "second.kicad_pcb");
    wait(&mut kit, "second board", |kit| active(kit).as_deref() == Some("second.kicad_pcb"));
    assert_eq!(kit.shell().documents.len(), 2);
    wait_for(&mut kit, "demo.kicad_pcb");
    double_click(&mut kit, "demo.kicad_pcb");
    wait(&mut kit, "first board", |kit| active(kit).as_deref() == Some("demo.kicad_pcb"));
    assert_eq!(kit.shell().documents.len(), 2);
    assert_eq!(opened.borrow().len(), 2);
}

// Infrastructure test, no requirement (T5.023: activating what is not the file it looks like).
#[test]
fn project_panel_activation_follows_variables_and_full_paths() {
    let tmp = TempDir::new("project-panel-paths");
    let (project, stock) = (tmp.0.join("hw"), tmp.0.join("stock"));
    write(&project, "demo.kicad_pcb", BOARD);
    write(&project, "old/demo.kicad_dru", "(version 1)\n");
    write(&stock, "amp.kicad_sym", "(kicad_symbol_lib (version 20231120))\n");
    let stock_path = stock.display().to_string().replace('\\', "/");
    write(&project, "ticad.toml", &format!("[paths]\nTICAD_TEST_LIBS = \"{stock_path}\"\n"));
    let uri = "${TICAD_TEST_LIBS}/amp.kicad_sym";
    let table = format!("(sym_lib_table (lib (name \"Amp\") (type \"KiCad\") (uri \"{uri}\")))\n");
    write(&project, "sym-lib-table", &table);

    let mut kit = open(&project.join("demo.kicad_pcb"));
    let opened: Rc<RefCell<Vec<PathBuf>>> = Rc::default();
    let record = opened.clone();
    kit.shell_mut()
        .workspace
        .panel_mut::<ProjectPanel>(PANEL_ID)
        .expect("project panel")
        .set_opener(Box::new(move |path| {
            record.borrow_mut().push(path.to_path_buf());
            Ok(())
        }));

    // A library written with a variable: the file the variable points to.
    double_click(&mut kit, &format!("Amp ({uri})"));
    assert_eq!(*opened.borrow(), [stock.join("amp.kicad_sym")]);

    // Rules that only share the board's name belong to another board.
    double_click(&mut kit, "old/demo.kicad_dru");
    assert!(!kit.shell().board_setup.is_open());
    assert!(kit.shell().state.status.transient.is_some());
}

// Infrastructure test, no requirement (T5.023: the keyboard focus stays on its file).
#[test]
fn project_panel_focus_follows_its_file_when_rows_move() {
    let tmp = TempDir::new("project-panel-focus");
    fixture(&tmp.0);
    // A table that names a library twice still has one row for it.
    let local = "(lib (name \"Local\") (type \"KiCad\") (uri \"${KIPRJMOD}/local.pretty\"))";
    write(&tmp.0, "fp-lib-table", &format!("(fp_lib_table {local} {local})\n"));
    let mut kit = open(&tmp.0.join("demo.kicad_pcb"));
    assert_eq!(in_panel(&kit, LOCAL).len(), 1);

    let focused = |kit: &UiTestKit| kit.focused_node().and_then(|n| n.name);
    let pos = centre(&kit, "demo.kicad_dru");
    kit.click_pos(pos);
    assert_eq!(focused(&kit).as_deref(), Some("demo.kicad_dru"));

    // A row that appears above, and then goes again.
    write(&tmp.0, "aaa.kicad_pcb", BOARD);
    wait_for(&mut kit, "aaa.kicad_pcb");
    assert_eq!(focused(&kit).as_deref(), Some("demo.kicad_dru"));
    std::fs::remove_file(tmp.0.join("aaa.kicad_pcb")).expect("remove");
    wait(&mut kit, "the row to go", |kit| in_panel(kit, "aaa.kicad_pcb").is_empty());
    assert_eq!(focused(&kit).as_deref(), Some("demo.kicad_dru"));
    write(&tmp.0, "bbb.kicad_pcb", BOARD);
    wait_for(&mut kit, "bbb.kicad_pcb");

    press(&mut kit, egui::Key::Enter);
    assert!(kit.shell().board_setup.is_open());
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git").current_dir(dir).args(args).output().expect("run git");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

// req: REQ_UI_241
#[test]
fn req_ui_241_version_control_status_of_each_file_shown_in_project_tree() {
    let tmp = TempDir::new("project-panel-status");
    // The project is a folder of the repository, so paths differ between the two.
    let (repo, project) = (tmp.0.clone(), tmp.0.join("hw"));
    fixture(&project);
    write(&project, "old.txt", "old\n");
    write(&repo, ".gitignore", "*.log\n");
    git(&repo, &["init", "-q"]);
    for (key, value) in [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "no-hooks")] {
        git(&repo, &["config", key, value]);
    }
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "base"]);

    let mut kit = open(&project.join("demo.kicad_pcb"));
    let files = [
        "demo.kicad_pcb", "second.kicad_pcb", "demo.kicad_dru", LOCAL, "gerbers/demo-F_Cu.gbr",
        "demo.kicad_pro", "fp-lib-table", "notes.txt", "old.txt",
    ];
    for name in files {
        wait_status(&mut kit, name, "Unmodified");
    }
    // A library opens to the files in it.
    let pos = centre(&kit, LOCAL);
    kit.click_pos(pos);
    press(&mut kit, egui::Key::ArrowRight);
    wait_status(&mut kit, "R.kicad_mod", "Unmodified");

    // Modify, stage, add and ignore files; delete one.
    write(&project, "notes.txt", "changed\n");
    write(&project, "local.pretty/R.kicad_mod", "(footprint \"R\" (layer \"B.Cu\"))\n");
    write(&project, "demo.kicad_dru", "(version 1)\n# changed\n");
    git(&repo, &["add", "hw/demo.kicad_dru"]);
    write(&project, "new.txt", "new\n");
    write(&project, "debug.log", "log\n");
    std::fs::remove_file(project.join("old.txt")).expect("remove");
    wait_status(&mut kit, "notes.txt", "Modified");
    wait_status(&mut kit, "R.kicad_mod", "Modified");
    wait_status(&mut kit, LOCAL, "Modified");
    wait_status(&mut kit, "demo.kicad_dru", "Staged");
    wait_status(&mut kit, "new.txt", "Untracked");
    wait_status(&mut kit, "debug.log", "Ignored");
    wait_status(&mut kit, "demo.kicad_pcb", "Unmodified");
    wait(&mut kit, "the deleted file to be marked", |kit| {
        row_says(kit, "old.txt", "Missing", egui::accesskit::Role::Image)
            && row_says(kit, "old.txt", "Missing", egui::accesskit::Role::Label)
    });

    // Each state has an icon of its own shape.
    let screen = kit.screenshot();
    let mut shapes = Vec::new();
    for (name, status) in [
        ("demo.kicad_pcb", "Unmodified"),
        ("notes.txt", "Modified"),
        ("demo.kicad_dru", "Staged"),
        ("new.txt", "Untracked"),
        ("debug.log", "Ignored"),
    ] {
        let y = centre(&kit, name).y;
        let icon = kit
            .find_all_by_name(status)
            .into_iter()
            .filter(|n| n.role == egui::accesskit::Role::Image)
            .find_map(|n| n.bounds.filter(|b| (b.center().y - y).abs() < 6.0))
            .expect("icon");
        let pixels = screen.crop(icon);
        let shape: Vec<bool> = pixels.rgba.chunks(4).map(|p| p != &pixels.rgba[..4]).collect();
        assert!(shape.contains(&true), "{status}: the icon is not drawn");
        assert!(!shapes.contains(&shape), "{status}: the icon has the shape of another state's");
        shapes.push(shape);
    }

    // The tree follows a commit.
    git(&repo, &["add", "hw/new.txt"]);
    wait_status(&mut kit, "new.txt", "Staged");
    let message = Params::new().with("message", Value::Text("second".into()));
    kit.shell_mut().state.send_command("git.commit", message);
    wait_status(&mut kit, "new.txt", "Unmodified");
    wait_status(&mut kit, "demo.kicad_dru", "Unmodified");
    wait_status(&mut kit, "notes.txt", "Modified");
}
