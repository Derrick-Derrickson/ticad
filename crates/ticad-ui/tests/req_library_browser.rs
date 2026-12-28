//! Libraries panel (T3.139, REQ_LIB_073 to REQ_LIB_076, ARCH_LIB_001, ARCH_UI_010): the tree of
//! favourites, recent footprints and libraries, search and filters served by the index, and the
//! 2D preview with metadata.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_lib::UserLibraries;
use ticad_ui::panels::library::{LibrariesPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::catalogue::{pump_idle, registry_shell, ScreenCatalogue};

/// The tests change the process environment, so they run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

const BOARD_FOOTPRINT_UUID: &str = "00000000-0000-0000-0000-000000013901";

/// A project with two libraries, and the user's configuration and cache directories, all in one
/// temporary directory that is removed on drop.
struct Project {
    dir: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn footprint_text(name: &str, description: &str, keywords: &str, pads: usize) -> String {
    let mut text = format!(
        "(footprint \"{name}\" (layer \"F.Cu\") (descr \"{description}\") (tags \"{keywords}\") (attr smd)\n  \
         (fp_line (start -3 -2) (end 3 -2) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\"))\n  \
         (fp_line (start -3 2) (end 3 2) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\"))\n"
    );
    for n in 0..pads {
        let x = -2.0 + 4.0 * (n as f64) / (pads.max(2) - 1) as f64;
        text.push_str(&format!(
            "  (pad \"{}\" smd rect (at {x:.3} 0) (size 0.8 1.2) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\"))\n",
            n + 1
        ));
    }
    text.push_str(")\n");
    text
}

fn write_footprint(lib: &Path, name: &str, description: &str, keywords: &str, pads: usize) {
    std::fs::write(lib.join(format!("{name}.kicad_mod")), footprint_text(name, description, keywords, pads))
        .expect("write footprint");
}

impl Project {
    /// An empty project with the libraries `libraries` in its table.
    fn with_libraries(tag: &str, libraries: &[&str]) -> Project {
        let lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("ticad-libpanel-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config");
        let cache = dir.join("cache");
        std::fs::create_dir_all(&config).expect("config dir");
        std::fs::create_dir_all(&cache).expect("cache dir");
        // The machine's global library table and index cache stay out of the tests.
        // SAFETY: the tests of this binary hold `LOCK`, so none reads the environment meanwhile.
        unsafe {
            for name in ["XDG_CONFIG_HOME", "HOME", "APPDATA"] {
                std::env::set_var(name, &config);
            }
            for name in ["XDG_CACHE_HOME", "LOCALAPPDATA"] {
                std::env::set_var(name, &cache);
            }
            // Mesa would go on writing its cache there after the directory is removed.
            std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
        }
        let mut table = String::from("(fp_lib_table\n");
        for name in libraries {
            std::fs::create_dir_all(dir.join(format!("{name}.pretty"))).expect("library dir");
            table.push_str(&format!(
                "  (lib (name \"{name}\") (type \"KiCad\") (uri \"${{KIPRJMOD}}/{name}.pretty\") (options \"\") (descr \"\"))\n"
            ));
        }
        table.push_str(")\n");
        std::fs::write(dir.join("fp-lib-table"), table).expect("table");
        std::fs::write(
            dir.join("board.kicad_pcb"),
            format!(
                "(kicad_pcb (version 20241229) (generator \"test\")\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n  \
                 (footprint \"T3139Res:R_0603\" (layer \"F.Cu\") (uuid \"{BOARD_FOOTPRINT_UUID}\") (at 50 50)\n    \
                 (property \"Reference\" \"R1\" (at 0 0 0) (layer \"F.SilkS\"))\n    \
                 (property \"ki_fp_filters\" \"R_*\" (at 0 0 0) (layer \"F.Fab\") (hide yes))\n    \
                 (pad \"1\" smd rect (at -0.8 0) (size 0.9 0.95) (layers \"F.Cu\"))))\n"
            ),
        )
        .expect("board");
        Project { dir, _lock: lock }
    }

    /// Resistors and integrated circuits, in two libraries.
    fn new(tag: &str) -> Project {
        let p = Project::with_libraries(tag, &["T3139Res", "T3139Ics"]);
        let res = p.library("T3139Res");
        write_footprint(&res, "R_0603", "Chip resistor 0603", "resistor chip", 2);
        write_footprint(&res, "R_0805", "Chip resistor 0805", "resistor chip", 2);
        write_footprint(&res, "RN_4x0603", "Resistor network", "array", 8);
        let ics = p.library("T3139Ics");
        write_footprint(&ics, "SOIC-8", "Small outline package", "soic", 8);
        write_footprint(&ics, "SOIC-16", "Small outline package, wide", "soic", 16);
        write_footprint(&ics, "TSSOP-14", "Thin shrink package", "tssop", 14);
        p
    }

    fn library(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.pretty"))
    }

    fn board(&self) -> PathBuf {
        self.dir.join("board.kicad_pcb")
    }

    /// The panel, shown in the centre of an application on this project's board, with the user's
    /// lists kept in the project directory.
    fn open(&self) -> (UiTestKit, UserLibraries) {
        let registry = ticad_edit::commands::registry();
        let user = registry.user_libraries();
        user.attach(self.dir.join("library_state.json"));
        let mut engine = Engine::new();
        engine.set_dispatch(Arc::new(registry));
        let reply = engine.invoke("board.open", Params::new().text("path", &self.board().display().to_string()));
        assert!(!reply.is_error, "board.open: {}", reply.text);
        let mut kit = UiTestKit::with_engine(engine, [1280, 800]).expect("headless kit");
        kit.render_initial();
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID), "the Libraries panel is registered");
        assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
        (kit, user)
    }
}

fn names(kit: &UiTestKit) -> Vec<String> {
    kit.widget_tree().into_iter().filter_map(|n| n.name).collect()
}

fn node(kit: &UiTestKit, name: &str) -> Option<AccessibleNode> {
    kit.find_all_by_name(name).into_iter().next()
}

/// Run frames until `done` holds; the panel's workers answer in their own time.
#[track_caller]
fn wait_until(kit: &mut UiTestKit, what: &str, done: impl Fn(&mut UiTestKit) -> bool) {
    let start = Instant::now();
    let mut frame = 0u32;
    while start.elapsed() < Duration::from_secs(60) {
        kit.settle();
        // A frame on request too, so that a change with no wake is still seen.
        frame += 1;
        if frame.is_multiple_of(20) {
            kit.feed_event(egui::Event::PointerMoved(egui::pos2(1.0 + (frame % 2) as f32, 1.0)));
        }
        if done(kit) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {what}; widgets: {:?}", names(kit));
}

#[track_caller]
fn wait_for(kit: &mut UiTestKit, name: &str) {
    wait_until(kit, name, |k| node(k, name).is_some());
}

#[track_caller]
fn wait_gone(kit: &mut UiTestKit, name: &str) {
    wait_until(kit, &format!("{name} to go"), |k| node(k, name).is_none());
}

#[track_caller]
fn wait_for_text(kit: &mut UiTestKit, needle: &str) {
    wait_until(kit, needle, |k| names(k).iter().any(|n| n.contains(needle)));
}

/// The footprint rows of the libraries, sorted (favourite and recent rows are named apart).
fn footprint_rows(kit: &UiTestKit) -> Vec<String> {
    let mut rows: Vec<String> = names(kit).into_iter().filter(|n| n.starts_with("T3139") && n.contains(':')).collect();
    rows.sort();
    rows.dedup();
    rows
}

#[track_caller]
fn wait_rows(kit: &mut UiTestKit, expected: &[&str]) {
    let mut expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    expected.sort();
    wait_until(kit, &format!("rows {expected:?}"), |k| footprint_rows(k) == expected);
}

#[track_caller]
fn click(kit: &mut UiTestKit, name: &str) {
    wait_for(kit, name);
    kit.click_by_name(name).unwrap_or_else(|e| panic!("click {name}: {e}"));
}

fn secondary_click(kit: &mut UiTestKit, name: &str) {
    wait_for(kit, name);
    let pos = node(kit, name).and_then(|n| n.bounds).expect("bounds").center();
    kit.feed_event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        kit.feed_event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    kit.settle();
}

fn key(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    kit.settle();
}

/// Replace the text of the field named `field`.
fn retype(kit: &mut UiTestKit, field: &str, text: &str) {
    click(kit, field);
    key(kit, egui::Key::A, egui::Modifiers::COMMAND);
    key(kit, egui::Key::Backspace, egui::Modifiers::NONE);
    if !text.is_empty() {
        kit.feed_event(egui::Event::Text(text.to_owned()));
        kit.settle();
    }
}

fn top(kit: &UiTestKit, name: &str) -> f32 {
    node(kit, name).and_then(|n| n.bounds).unwrap_or_else(|| panic!("no widget {name}")).min.y
}

// Infrastructure test, no requirement (T3.139: the acceptance test of REQ_LIB_072 is stage 4's).
#[test]
fn tree_lists_libraries_and_footprints_with_2d_preview_and_metadata() {
    let project = Project::new("tree");
    let (mut kit, _user) = project.open();
    wait_for(&mut kit, "Library T3139Res");
    wait_for(&mut kit, "Library T3139Ics");
    assert!(top(&kit, "Favourites") < top(&kit, "Recent"));
    assert!(top(&kit, "Recent") < top(&kit, "Library T3139Ics"));
    assert!(footprint_rows(&kit).is_empty(), "libraries start closed");
    wait_for_text(&mut kit, "Select a footprint to preview it");
    wait_for_text(&mut kit, "lib.pin");

    click(&mut kit, "Library T3139Res");
    wait_rows(&mut kit, &["T3139Res:RN_4x0603", "T3139Res:R_0603", "T3139Res:R_0805"]);

    click(&mut kit, "T3139Res:R_0603");
    let image = "Footprint preview of T3139Res:R_0603";
    wait_for(&mut kit, image);
    let bounds = node(&kit, image).and_then(|n| n.bounds).expect("preview bounds");
    assert!(bounds.width() > 100.0 && bounds.height() > 75.0, "preview is {bounds:?}");
    let shot = kit.screenshot_region(bounds);
    let mut copper = 0;
    for y in 0..shot.height {
        for x in 0..shot.width {
            let [r, g, b, _] = shot.pixel(x, y);
            if r > 150 && g < 100 && b < 100 {
                copper += 1;
            }
        }
    }
    assert!(copper > 100, "the board renderer draws the front copper pads ({copper} pixels)");

    for text in [
        "Description: Chip resistor 0603",
        "Keywords: resistor chip",
        "Pads: 2",
        "Attributes: smd",
        "Library: T3139Res",
        "R_0603.kicad_mod",
    ] {
        wait_for_text(&mut kit, text);
    }

    // The tree works from the keyboard: up to the node above, close, open and down again.
    click(&mut kit, "T3139Res:R_0603");
    key(&mut kit, egui::Key::ArrowDown, egui::Modifiers::NONE);
    wait_for(&mut kit, "Footprint preview of T3139Res:R_0805");
    key(&mut kit, egui::Key::ArrowLeft, egui::Modifiers::NONE);
    key(&mut kit, egui::Key::ArrowLeft, egui::Modifiers::NONE);
    wait_gone(&mut kit, "T3139Res:R_0805");
    key(&mut kit, egui::Key::ArrowRight, egui::Modifiers::NONE);
    wait_for(&mut kit, "T3139Res:R_0805");
    for _ in 0..2 {
        key(&mut kit, egui::Key::ArrowDown, egui::Modifiers::NONE);
    }
    wait_for(&mut kit, image);

    click(&mut kit, "3D");
    wait_for_text(&mut kit, "3D preview is not available yet");
    assert!(node(&kit, image).is_none());
    click(&mut kit, "2D");
    wait_for(&mut kit, image);

    // The panel follows changes of the library's files.
    write_footprint(&project.library("T3139Res"), "R_1206", "Chip resistor 1206", "resistor", 2);
    wait_for(&mut kit, "T3139Res:R_1206");
    write_footprint(&project.library("T3139Res"), "R_0603", "Changed resistor", "resistor", 3);
    wait_for_text(&mut kit, "Description: Changed resistor");
    wait_for_text(&mut kit, "Pads: 3");
    std::fs::remove_file(project.library("T3139Res").join("R_1206.kicad_mod")).expect("remove");
    wait_gone(&mut kit, "T3139Res:R_1206");
}

// Infrastructure test, no requirement (T3.139: UIG-103, and a changed library table is followed).
#[test]
fn empty_library_panel_names_the_command_and_follows_the_table() {
    let project = Project::with_libraries("empty", &[]);
    let (mut kit, _user) = project.open();
    wait_for_text(&mut kit, "Run lib.table_add to add one");

    let lib = project.library("T3139New");
    std::fs::create_dir_all(&lib).expect("library dir");
    write_footprint(&lib, "X1", "New part", "new", 2);
    std::fs::write(
        project.dir.join("fp-lib-table"),
        "(fp_lib_table\n  (lib (name \"T3139New\") (type \"KiCad\") (uri \"${KIPRJMOD}/T3139New.pretty\") (options \"\") (descr \"\"))\n)\n",
    )
    .expect("table");
    click(&mut kit, "Library T3139New");
    wait_rows(&mut kit, &["T3139New:X1"]);
}

// Infrastructure test, no requirement (T3.139: the screen under UIG review shows the tree and a
// preview whatever libraries the machine has).
#[test]
fn catalogue_libraries_screen_shows_the_tree_and_a_preview() {
    let _project = Project::with_libraries("catalogue", &[]);
    let mut shell = registry_shell().expect("headless shell starts");
    let catalogue = ScreenCatalogue::stage2a();
    let screen = catalogue.entries().iter().find(|e| e.id == PANEL_ID).expect("libraries screen");
    (screen.activate)(&mut shell);
    pump_idle(&mut shell, |s| {
        s.visible_strings().iter().any(|t| t.starts_with("Description: "))
    });
    pump_idle(&mut shell, |s| {
        !s.visible_strings().iter().any(|t| t == "Drawing the preview…")
    });
    let shown = shell.visible_strings().to_vec();
    for text in ["Connectors (1)", "Resistors (2)", "Resistors:R_0603", "R_0603", "Description: Chip resistor 0603"] {
        assert!(shown.iter().any(|s| s == text), "{text} is not on the screen: {shown:?}");
    }
    let undrawn = |s: &String| s.starts_with("No preview") || s.starts_with("Drawing");
    assert!(!shown.iter().any(undrawn), "{shown:?}");
}

// req: REQ_LIB_073
#[test]
fn req_lib_073_search_field_filters_tree_as_typed() {
    let project = Project::new("search");
    let (mut kit, _user) = project.open();
    wait_for(&mut kit, "Library T3139Ics");

    // Each keystroke narrows the tree, without Enter.
    click(&mut kit, "Search footprints");
    kit.feed_event(egui::Event::Text("chip".into()));
    wait_rows(&mut kit, &["T3139Res:R_0603", "T3139Res:R_0805"]);
    wait_gone(&mut kit, "Library T3139Ics");
    // A second term, here a wildcard.
    kit.feed_event(egui::Event::Text(" 0*5".into()));
    wait_rows(&mut kit, &["T3139Res:R_0805"]);

    // Keywords are searched: only the network's say "array".
    retype(&mut kit, "Search footprints", "array");
    wait_rows(&mut kit, &["T3139Res:RN_4x0603"]);
    // Descriptions are searched: only the SOIC packages' say "outline".
    retype(&mut kit, "Search footprints", "outline");
    wait_rows(&mut kit, &["T3139Ics:SOIC-16", "T3139Ics:SOIC-8"]);
    // Footprint names are searched: only a name says "rn_4".
    retype(&mut kit, "Search footprints", "rn_4");
    wait_rows(&mut kit, &["T3139Res:RN_4x0603"]);

    // `?` stands for one character.
    retype(&mut kit, "Search footprints", "tss?p");
    wait_rows(&mut kit, &["T3139Ics:TSSOP-14"]);
    wait_gone(&mut kit, "Library T3139Res");

    click(&mut kit, "Regular expression");
    retype(&mut kit, "Search footprints", "^SOIC-[0-9]+$");
    wait_rows(&mut kit, &["T3139Ics:SOIC-16", "T3139Ics:SOIC-8"]);

    // An invalid expression says why and leaves the last result.
    retype(&mut kit, "Search footprints", "^SOIC-(");
    wait_for_text(&mut kit, "Not a valid regular expression");
    assert!(!footprint_rows(&kit).contains(&"T3139Res:R_0603".to_owned()));

    retype(&mut kit, "Search footprints", "no such footprint");
    wait_for_text(&mut kit, "No footprints match");
    assert!(footprint_rows(&kit).is_empty());

    retype(&mut kit, "Search footprints", "");
    wait_for(&mut kit, "Library T3139Res");
    wait_for(&mut kit, "Library T3139Ics");
}

// req: REQ_LIB_074
#[test]
fn req_lib_074_filters_by_library_pad_count_and_symbol_filters() {
    let project = Project::new("filters");
    let (mut kit, _user) = project.open();
    wait_for(&mut kit, "Library T3139Ics");

    // Pad count: one number, then a range.
    retype(&mut kit, "Pad count", "8");
    wait_rows(&mut kit, &["T3139Ics:SOIC-8", "T3139Res:RN_4x0603"]);
    retype(&mut kit, "Pad count", "10-16");
    wait_rows(&mut kit, &["T3139Ics:SOIC-16", "T3139Ics:TSSOP-14"]);
    retype(&mut kit, "Pad count", "many");
    wait_for_text(&mut kit, "Enter a pad count");
    retype(&mut kit, "Pad count", "8");
    wait_rows(&mut kit, &["T3139Ics:SOIC-8", "T3139Res:RN_4x0603"]);

    // Library.
    click(&mut kit, "Library filter");
    click(&mut kit, "T3139Ics");
    wait_rows(&mut kit, &["T3139Ics:SOIC-8"]);
    wait_gone(&mut kit, "Library T3139Res");
    retype(&mut kit, "Pad count", "");
    wait_rows(&mut kit, &["T3139Ics:SOIC-16", "T3139Ics:SOIC-8", "T3139Ics:TSSOP-14"]);
    click(&mut kit, "Library filter");
    click(&mut kit, "All libraries");
    wait_for(&mut kit, "Library T3139Res");

    // The symbol's footprint filters, typed: a footprint must match one of them.
    retype(&mut kit, "Footprint filters", "TSSOP* RN_*");
    wait_rows(&mut kit, &["T3139Ics:TSSOP-14", "T3139Res:RN_4x0603"]);

    // Or taken from the selected component.
    retype(&mut kit, "Footprint filters", "");
    wait_gone(&mut kit, "T3139Res:RN_4x0603");
    click(&mut kit, "From Selection");
    wait_for_text(&mut kit, "Select a component with footprint filters");
    let editor = &mut kit.shell_mut().state.editor;
    editor.selection.replace(vec![BOARD_FOOTPRINT_UUID.to_owned()]);
    if let Some(shared) = editor.shared_selection() {
        shared.replace(editor.selection.items().to_vec());
    }
    click(&mut kit, "From Selection");
    wait_rows(&mut kit, &["T3139Res:R_0603", "T3139Res:R_0805"]);
    wait_gone(&mut kit, "Library T3139Ics");
}

// req: REQ_LIB_075
#[test]
fn req_lib_075_favourites_node_shows_pinned() {
    let project = Project::new("favourites");
    let (mut kit, user) = project.open();
    wait_for(&mut kit, "Library T3139Res");
    assert!(node(&kit, "Favourite library T3139Res").is_none());

    secondary_click(&mut kit, "Library T3139Res");
    click(&mut kit, "Pin to Favourites");
    wait_for(&mut kit, "Favourite library T3139Res");
    assert_eq!(user.pinned(), vec!["T3139Res".to_owned()]);
    let fav = top(&kit, "Favourite library T3139Res");
    assert!(top(&kit, "Favourites") < fav && fav < top(&kit, "Recent"));

    // A favourite opens like any library.
    click(&mut kit, "Favourite library T3139Res");
    wait_rows(&mut kit, &["T3139Res:RN_4x0603", "T3139Res:R_0603", "T3139Res:R_0805"]);

    // `lib.pin` from elsewhere (tl, MCP, the palette) appears too.
    let reply = kit.shell().state.handle.invoke_wait("lib.pin", Params::new().text("library", "T3139Ics"));
    assert!(!reply.is_error, "{}", reply.text);
    wait_for(&mut kit, "Favourite library T3139Ics");

    // The list is kept for the next session.
    drop(kit);
    let (mut kit, user) = project.open();
    wait_for(&mut kit, "Favourite library T3139Res");
    wait_for(&mut kit, "Favourite library T3139Ics");

    secondary_click(&mut kit, "Favourite library T3139Res");
    click(&mut kit, "Unpin from Favourites");
    wait_gone(&mut kit, "Favourite library T3139Res");
    assert_eq!(user.pinned(), vec!["T3139Ics".to_owned()]);
}

// req: REQ_LIB_076
#[test]
fn req_lib_076_recent_node_shows_recent() {
    let project = Project::new("recent");
    let (mut kit, user) = project.open();
    wait_for(&mut kit, "Library T3139Res");
    wait_for_text(&mut kit, "Footprints you place appear here");

    // A placement from the libraries is noted and shown.
    let netlist = project.dir.join("one.net");
    std::fs::write(
        &netlist,
        "(export (version \"E\") (components (comp (ref \"U7\") (value \"x\") (footprint \"T3139Ics:SOIC-8\"))) (nets))\n",
    )
    .expect("netlist");
    let reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("netlist.import", Params::new().text("path", &netlist.display().to_string()));
    assert!(!reply.is_error, "{}", reply.text);
    wait_for(&mut kit, "Recent footprint T3139Ics:SOIC-8");

    // The newest comes first.
    let id = ticad_lib::LibId::new("T3139Res", "R_0805");
    user.note_used(&id, ticad_lib::DEFAULT_RECENT_LIMIT).expect("note used");
    wait_for(&mut kit, "Recent footprint T3139Res:R_0805");
    let newer = top(&kit, "Recent footprint T3139Res:R_0805");
    let older = top(&kit, "Recent footprint T3139Ics:SOIC-8");
    assert!(top(&kit, "Recent") < newer && newer < older);
    assert!(older < top(&kit, "Library T3139Ics"));

    // A recent footprint is previewed like any other.
    click(&mut kit, "Recent footprint T3139Res:R_0805");
    wait_for(&mut kit, "Footprint preview of T3139Res:R_0805");

    // The search narrows the recent footprints too.
    retype(&mut kit, "Search footprints", "soic");
    wait_gone(&mut kit, "Recent footprint T3139Res:R_0805");
    wait_for(&mut kit, "Recent footprint T3139Ics:SOIC-8");
}

// Infrastructure test, no requirement (T3.139: the tree is virtualised, UIG-107).
#[test]
fn library_browser_scroll_cost_with_10k_footprints() {
    const COUNT: usize = 10_000;
    let project = Project::with_libraries("scroll", &["T3139Bulk"]);
    let lib = project.library("T3139Bulk");
    for i in 0..COUNT {
        write_footprint(&lib, &format!("F{i:05}"), "Bulk part", "bulk", 2);
    }
    let (mut kit, _user) = project.open();
    wait_for(&mut kit, "Library T3139Bulk");
    let baseline_frame_ms = kit.shell().state.frame_ms;
    click(&mut kit, "Library T3139Bulk");
    wait_for(&mut kit, "T3139Bulk:F00000");

    let rows = footprint_rows(&kit);
    assert!(rows.len() > 3 && rows.len() < 60, "only the visible rows are laid out, got {}", rows.len());
    let panel = kit.shell_mut().workspace.panel::<LibrariesPanel>(PANEL_ID).expect("panel");
    assert!(panel.row_count() > COUNT, "the tree holds every footprint");

    let at = node(&kit, "T3139Bulk:F00000").and_then(|n| n.bounds).expect("row bounds").center();
    kit.feed_event(egui::Event::PointerMoved(at));
    let mut worst_ms = 0.0f32;
    for _ in 0..30 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -600.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        kit.step_frame();
        worst_ms = worst_ms.max(kit.shell().state.frame_ms);
    }
    kit.settle();
    let after = footprint_rows(&kit);
    assert!(!after.contains(&"T3139Bulk:F00000".to_owned()), "the tree scrolled");
    assert!(after.len() < 60, "still virtualised, got {}", after.len());
    let budget_ms = (baseline_frame_ms * 2.5).max(150.0);
    assert!(
        worst_ms < budget_ms,
        "UI frame while scrolling {COUNT} footprints took {worst_ms:.2} ms (baseline {baseline_frame_ms:.2} ms)"
    );
}
