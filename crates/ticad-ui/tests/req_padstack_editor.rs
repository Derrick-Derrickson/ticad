//! Padstack Editor panel (T3.149, REQ_LIB_031, ARCH_LIB_003, ARCH_UI_010): creating, editing and
//! saving named pad and via padstacks, their fields, and the live preview.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use ticad_edit::registry::Registry;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};
use ticad_lib::{PadstackDef, PadstackKind, PadstackLib};
use ticad_model::board::{PadKind, PadShape};
use ticad_model::layer::LayerId;
use ticad_model::padstack::{Dependent, Face, PadstackMode, PostMachiningMode};
use ticad_model::stack::ViaKind;
use ticad_ui::panels::padstack_editor::{section_of, PadstackEditorPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;

/// The tests change the process environment, so they run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

const BOARD: &str = "(kicad_pcb (version 20241229) (generator \"test\")\n  \
     (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal)))\n";

/// A four-layer board and the user's configuration directory in one temporary directory that is
/// removed on drop.
struct Project {
    dir: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Project {
    fn new(tag: &str) -> Project {
        let lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("ticad-padstack-editor-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config");
        std::fs::create_dir_all(&config).expect("config dir");
        // The user's global padstack library stays out of the tests.
        // SAFETY: the tests of this binary hold `LOCK`, so none reads the environment meanwhile.
        unsafe {
            for name in ["XDG_CONFIG_HOME", "HOME", "APPDATA"] {
                std::env::set_var(name, &config);
            }
            std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
        }
        std::fs::write(dir.join("board.kicad_pcb"), BOARD).expect("board");
        Project { dir, _lock: lock }
    }

    fn project_lib(&self) -> PadstackLib {
        PadstackLib::open(self.dir.join("padstacks"))
    }

    fn global_lib(&self) -> PadstackLib {
        PadstackLib::open(self.dir.join("config/ticad/padstacks"))
    }

    fn engine(&self, board: &Path) -> Engine {
        self.engine_with(board, Arc::new(ticad_edit::commands::registry()))
    }

    fn engine_with(&self, board: &Path, dispatch: Arc<dyn Dispatch>) -> Engine {
        let mut engine = Engine::new();
        engine.set_dispatch(dispatch);
        let reply = engine.invoke("board.open", Params::new().text("path", &board.display().to_string()));
        assert!(!reply.is_error, "board.open: {}", reply.text);
        engine
    }

    /// The panel, shown in the centre of an application on the board.
    fn open(&self) -> UiTestKit {
        Self::show(self.engine(&self.dir.join("board.kicad_pcb")))
    }

    /// `open` on an engine that holds every padstack save until the returned sender says so.
    fn open_held(&self) -> (UiTestKit, mpsc::Sender<()>) {
        let (release, gate) = mpsc::channel();
        let held = Held { inner: ticad_edit::commands::registry(), gate: Mutex::new(gate) };
        (Self::show(self.engine_with(&self.dir.join("board.kicad_pcb"), Arc::new(held))), release)
    }

    fn show(engine: Engine) -> UiTestKit {
        let mut kit = UiTestKit::with_engine(engine, [1600, 1800]).expect("headless kit");
        kit.render_initial();
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID), "the Padstack Editor is registered");
        assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
        assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
        redraw(&mut kit);
        kit
    }
}

/// The command registry, busy with each padstack save until the test releases it.
struct Held {
    inner: Registry,
    gate: Mutex<mpsc::Receiver<()>>,
}

impl Dispatch for Held {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        if matches!(id, "padstack.new" | "padstack.save") {
            let gate = self.gate.lock().unwrap_or_else(PoisonError::into_inner);
            // Disconnected when the test has ended; the limit keeps a failed one from hanging.
            let _ = gate.recv_timeout(Duration::from_secs(60));
        }
        self.inner.dispatch(engine, id, params)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self.inner.as_any()
    }
}

fn panel(kit: &UiTestKit) -> &PadstackEditorPanel {
    kit.shell().workspace.panel::<PadstackEditorPanel>(PANEL_ID).expect("panel")
}

fn draft(kit: &UiTestKit) -> PadstackDef {
    panel(kit).draft().expect("a padstack is being edited").clone()
}

fn redraw(kit: &mut UiTestKit) {
    for x in [1.0, 2.0] {
        kit.feed_event(egui::Event::PointerMoved(egui::pos2(x, 1.0)));
    }
    kit.settle();
}

/// Run frames until `done` holds; the panel's workers and the engine answer in their own time.
#[track_caller]
fn wait_until(kit: &mut UiTestKit, what: &str, done: impl Fn(&mut UiTestKit) -> bool) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        redraw(kit);
        if done(kit) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let names: Vec<String> = kit.widget_tree().into_iter().filter_map(|n| n.name).collect();
    panic!("timed out waiting for {what}; message: {:?}; widgets: {names:?}", panel(kit).message());
}

#[track_caller]
fn wait_message(kit: &mut UiTestKit, part: &str) {
    wait_until(kit, part, |k| panel(k).message().is_some_and(|m| m.contains(part)));
}

/// The widget of the panel whose accessible name passes `is`; a control before a label.
fn find(kit: &UiTestKit, is: impl Fn(&str) -> bool) -> Option<AccessibleNode> {
    let area = panel(kit).panel_rect()?;
    let nodes: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| n.name.as_deref().is_some_and(&is) && n.bounds.is_some_and(|b| area.contains(b.center())))
        .collect();
    nodes.iter().rfind(|n| n.role != egui::accesskit::Role::Label).or_else(|| nodes.last()).cloned()
}

#[track_caller]
fn click(kit: &mut UiTestKit, name: &str) {
    let node = find(kit, |n| n == name).unwrap_or_else(|| panic!("no widget {name}"));
    assert!(!node.disabled, "{name} is disabled");
    kit.click_pos(node.bounds.expect("bounds").center());
    redraw(kit);
}

/// Choose `option` in the combo box whose name starts with `combo`.
#[track_caller]
fn choose(kit: &mut UiTestKit, combo: &str, option: &str) {
    let prefix = format!("{combo}:");
    let node = find(kit, |n| n.starts_with(&prefix)).unwrap_or_else(|| panic!("no combo {combo}"));
    kit.click_pos(node.bounds.expect("bounds").center());
    redraw(kit);
    let item = kit
        .find_all_by_name(option)
        .into_iter()
        .rfind(|n| n.role != egui::accesskit::Role::Label)
        .unwrap_or_else(|| panic!("no option {option} in {combo}"));
    kit.click_pos(item.bounds.expect("bounds").center());
    redraw(kit);
}

fn key(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
}

/// Replace the text of the focused field and commit it.
fn replace_text(kit: &mut UiTestKit, text: &str) {
    key(kit, egui::Key::A, egui::Modifiers::COMMAND);
    if text.is_empty() {
        key(kit, egui::Key::Backspace, egui::Modifiers::NONE);
    } else {
        kit.feed_event(egui::Event::Text(text.to_owned()));
    }
    key(kit, egui::Key::Enter, egui::Modifiers::NONE);
    redraw(kit);
}

/// Type into the form field titled `title` and press Enter.
#[track_caller]
fn enter(kit: &mut UiTestKit, title: &str, text: &str) {
    let node = find(kit, |n| n == title).unwrap_or_else(|| panic!("no field {title}"));
    assert_ne!(node.role, egui::accesskit::Role::Label, "{title} is not a field");
    kit.click_pos(node.bounds.expect("bounds").center());
    redraw(kit);
    replace_text(kit, text);
}

/// Edit one cell of the per-layer table with the keyboard.
#[track_caller]
fn edit_cell(kit: &mut UiTestKit, layer: &str, column: usize, text: &str) {
    let prefix = format!("{layer} | ");
    let row = find(kit, |n| n.starts_with(&prefix)).unwrap_or_else(|| panic!("no row {layer}"));
    let bounds = row.bounds.expect("bounds");
    kit.click_pos(egui::pos2(bounds.left() + 20.0, bounds.center().y));
    redraw(kit);
    for _ in 0..column {
        key(kit, egui::Key::ArrowRight, egui::Modifiers::NONE);
    }
    key(kit, egui::Key::F2, egui::Modifiers::NONE);
    redraw(kit);
    replace_text(kit, text);
}

const SHAPE: usize = 1;
const WIDTH: usize = 2;
const HEIGHT: usize = 3;
const ANTI_PAD: usize = 5;
const THERMAL: usize = 6;

#[track_caller]
fn save(kit: &mut UiTestKit, button: &str, part: &str) {
    click(kit, button);
    wait_message(kit, part);
}

// req: REQ_LIB_031
#[test]
fn req_lib_031_create_edit_and_save_named_padstack() {
    let p = Project::new("named");
    let mut kit = p.open();
    assert!(find(&kit, |n| n.starts_with("No padstack open")).is_some(), "the empty panel says what to do");

    click(&mut kit, "New Pad");
    assert!(!p.project_lib().contains("P1"), "nothing is written before Save");
    save(&mut kit, "Save", "Enter a name");
    // Text still in a field when `Save` is pressed is part of what is saved.
    let field = find(&kit, |n| n == "Name").expect("name field");
    kit.click_pos(field.bounds.expect("bounds").center());
    kit.feed_event(egui::Event::Text("P1".to_owned()));
    save(&mut kit, "Save", "saved padstack `P1`");
    assert_eq!(p.project_lib().load("P1").expect("P1").size, (1_500_000, 1_000_000));

    // Edit and save the same definition; a plain field evaluates its arithmetic.
    enter(&mut kit, "Pad width", "1+0.8");
    assert_eq!(draft(&kit).size, (1_800_000, 1_000_000));
    save(&mut kit, "Save", "saved padstack `P1`");
    assert_eq!(p.project_lib().load("P1").expect("P1").size.0, 1_800_000);

    // Save As makes another definition and leaves the first alone.
    enter(&mut kit, "Name", "P2");
    enter(&mut kit, "Pad height", "0.5");
    save(&mut kit, "Save As", "saved padstack `P2`");
    assert_eq!(p.project_lib().load("P1").expect("P1").size, (1_800_000, 1_000_000));
    assert_eq!(p.project_lib().load("P2").expect("P2").size, (1_800_000, 500_000));

    // Save As does not overwrite.
    enter(&mut kit, "Name", "P1");
    save(&mut kit, "Save As", "exists already");
    assert_eq!(p.project_lib().load("P1").expect("P1").size.1, 1_000_000);

    // Open reads a definition back from the library.
    click(&mut kit, "New Pad");
    choose(&mut kit, "Open padstack", "P1");
    wait_until(&mut kit, "P1 to open", |k| panel(k).draft().is_some_and(|d| d.size == (1_800_000, 1_000_000)));
    assert!(find(&kit, |n| n == "Open padstack: P1").is_some());

    // The global library.
    click(&mut kit, "New Via");
    choose(&mut kit, "Library", "Global");
    enter(&mut kit, "Name", "G");
    save(&mut kit, "Save", "in the global library");
    assert!(matches!(p.global_lib().load("G").expect("G").kind, PadstackKind::Via(_)));
    assert!(!p.project_lib().contains("G"));
}

// req: REQ_LIB_031
#[test]
fn req_lib_031_layer_drill_mask_paste_and_post_machining_fields() {
    let p = Project::new("fields");
    let mut kit = p.open();
    click(&mut kit, "New Pad");
    enter(&mut kit, "Name", "TH");
    choose(&mut kit, "Pad type", "Through hole");
    enter(&mut kit, "Pad width", "2");
    enter(&mut kit, "Pad height", "2");

    click(&mut kit, "Drill");
    enter(&mut kit, "Hole diameter", "0.8");
    enter(&mut kit, "Hole offset X", "0.1");
    enter(&mut kit, "Plus tolerance", "0.1");
    enter(&mut kit, "Minus tolerance", "0.05");
    choose(&mut kit, "Hole shape", "Slot");
    enter(&mut kit, "Slot height", "1.2");
    let hole = draft(&kit).drill.expect("drill");
    assert_eq!((hole.size, hole.offset.x, hole.tolerance), ((800_000, 1_200_000), 100_000, Some((100_000, 50_000))));
    click(&mut kit, "Plated");
    assert_eq!(draft(&kit).kind, PadstackKind::Pad(PadKind::NpThruHole));
    click(&mut kit, "Plated");

    // Dependent dimensions take expressions over the base size.
    click(&mut kit, "Mask and Paste");
    enter(&mut kit, "Mask expansion", "size*0.05");
    enter(&mut kit, "Paste expansion", "-0.05");
    enter(&mut kit, "Paste ratio", "-0.1");
    enter(&mut kit, "Thermal gap", "0.3");
    enter(&mut kit, "Spoke width", "0.4");
    let d = draft(&kit);
    assert_eq!(d.mask_margin, Some(100_000));
    assert_eq!(d.padstack.sizing.get(&Dependent::Mask).map(String::as_str), Some("size*0.05"));
    // An invalid value is refused with a reason and changes nothing (UIG-098).
    enter(&mut kit, "Thermal gap", "size*bogus");
    assert!(panel(&kit).message().is_some_and(|m| m.contains("Thermal_Gap")), "{:?}", panel(&kit).message());
    assert_eq!(draft(&kit), d);

    // The per-layer table.
    edit_cell(&mut kit, "In1.Cu", SHAPE, "oval");
    edit_cell(&mut kit, "In1.Cu", WIDTH, "size*0.75");
    edit_cell(&mut kit, "In1.Cu", HEIGHT, "size*0.75");
    edit_cell(&mut kit, "In2.Cu", WIDTH, "1.6");
    edit_cell(&mut kit, "In2.Cu", HEIGHT, "1.7");
    edit_cell(&mut kit, "In1.Cu", ANTI_PAD, "rect size+1");
    edit_cell(&mut kit, "B.Cu", THERMAL, "rect 2.5x2.4");
    let d = draft(&kit);
    assert_eq!(d.padstack.mode, PadstackMode::Custom);
    let layer = |l| d.padstack.layer_shape(l).expect("a shape for the layer").clone();
    assert_eq!((layer(LayerId::inner(1)).shape, layer(LayerId::inner(1)).size), (PadShape::Oval, (1_500_000, 1_500_000)));
    assert_eq!(layer(LayerId::inner(2)).size, (1_600_000, 1_700_000));
    assert_eq!(layer(LayerId::F_CU).size, (2_000_000, 2_000_000));
    assert_eq!(d.padstack.anti_pad_on(LayerId::inner(1)).map(|s| s.size), Some((3_000_000, 3_000_000)));
    assert_eq!(d.padstack.sizing.get(&Dependent::LayerSize(LayerId::inner(1))).map(String::as_str), Some("size*0.75"));
    assert_eq!(d.padstack.thermal_on(LayerId::B_CU).map(|s| (s.shape.clone(), s.size)), Some((PadShape::Rect, (2_500_000, 2_400_000))));
    edit_cell(&mut kit, "B.Cu", WIDTH, "0");
    assert!(panel(&kit).message().is_some_and(|m| m.contains("greater than zero")), "{:?}", panel(&kit).message());
    assert_eq!(draft(&kit), d);

    // The inner pad follows the base size.
    enter(&mut kit, "Pad width", "2.4");
    enter(&mut kit, "Pad height", "2.4");
    let d = draft(&kit);
    assert_eq!(d.padstack.layer_shape(LayerId::inner(1)).map(|s| s.size), Some((1_800_000, 1_800_000)));
    assert_eq!(d.mask_margin, Some(120_000));

    click(&mut kit, "Post-machining");
    choose(&mut kit, "Top machining", "Countersink");
    enter(&mut kit, "Top machining diameter", "1.8");
    enter(&mut kit, "Top countersink angle", "82");
    choose(&mut kit, "Bottom machining", "Counterbore");
    enter(&mut kit, "Bottom machining diameter", "1.6");
    enter(&mut kit, "Bottom machining depth", "0.3");

    click(&mut kit, "Back-drill");
    choose(&mut kit, "Bottom back-drill", "To layer");
    enter(&mut kit, "Bottom back-drill diameter", "1.1");
    choose(&mut kit, "Bottom stop layer", "In2.Cu");
    choose(&mut kit, "Top back-drill", "To stub length");
    enter(&mut kit, "Top stub length", "0.25");

    let edited = draft(&kit);
    save(&mut kit, "Save", "saved padstack `TH`");
    let saved = p.project_lib().load("TH").expect("TH");
    assert_eq!(PadstackDef { name: edited.name.clone(), ..saved.clone() }, edited, "the file holds every field");
    assert_eq!(saved.kind, PadstackKind::Pad(PadKind::ThruHole));
    assert_eq!((saved.mask_margin, saved.paste_margin, saved.paste_ratio), (Some(120_000), Some(-50_000), Some(-0.1)));
    assert_eq!((saved.thermal_gap, saved.thermal_bridge_width), (Some(300_000), Some(400_000)));
    let cuts: Vec<_> = saved.padstack.post_machining.iter().map(|m| (m.face, m.mode, m.size, m.depth, m.angle)).collect();
    assert_eq!(
        cuts,
        [(Face::Top, PostMachiningMode::Countersink, 1_800_000, 0, 82.0), (Face::Bottom, PostMachiningMode::Counterbore, 1_600_000, 300_000, 0.0)]
    );
    assert_eq!(saved.backdrill_to, [(Face::Bottom, 1_100_000, LayerId::inner(2))]);
    assert!(saved.padstack.back_drill.top.is_some());
}

/// A save reply that arrives after `New Pad` belongs to the saved draft, not the new one.
// req: REQ_LIB_031
#[test]
fn req_lib_031_late_save_reply_leaves_a_newer_draft_alone() {
    let p = Project::new("late");
    let (mut kit, release) = p.open_held();
    click(&mut kit, "New Pad");
    enter(&mut kit, "Name", "P1");
    click(&mut kit, "Save");
    click(&mut kit, "New Pad");
    enter(&mut kit, "Pad width", "3");
    assert!(panel(&kit).message().is_none(), "the save is still held");
    release.send(()).expect("release");
    wait_message(&mut kit, "saved padstack `P1`");
    assert!(find(&kit, |n| n == "Open padstack: Choose").is_some(), "the new pad was not opened from P1");

    // `Save` of the new pad asks for a name and does not replace P1.
    save(&mut kit, "Save", "Enter a name");
    assert_eq!(p.project_lib().load("P1").expect("P1").size, (1_500_000, 1_000_000));
}

/// A save reply that arrives after another board was opened does not tie the draft to that
/// board's project library.
// req: REQ_LIB_031
#[test]
fn req_lib_031_late_save_reply_does_not_follow_to_another_board() {
    let p = Project::new("moved");
    let other = p.dir.join("other");
    std::fs::create_dir_all(&other).expect("other dir");
    std::fs::write(other.join("board.kicad_pcb"), BOARD).expect("other board");
    let theirs = PadstackDef::pad("P1", PadKind::Smd, PadShape::Rect, (5_000_000, 5_000_000), None);
    let other_lib = PadstackLib::open(other.join("padstacks"));
    let mut engine = p.engine(&other.join("board.kicad_pcb"));
    let definition = theirs.to_text().lines().map(str::trim).collect::<Vec<_>>().join(" ");
    let reply = engine.invoke("padstack.new", Params::new().text("name", "P1").text("definition", &definition));
    assert!(!reply.is_error, "{}", reply.text);

    let (mut kit, release) = p.open_held();
    click(&mut kit, "New Pad");
    enter(&mut kit, "Name", "P1");
    click(&mut kit, "Save");
    // The panel is not drawn again until the other board is open, so that is where it reads
    // the reply.
    assert!(kit.shell_mut().workspace.hide_panel(PANEL_ID));
    redraw(&mut kit);
    let path = other.join("board.kicad_pcb").display().to_string();
    let opened = kit.shell().state.handle.invoke("board.open", Params::new().text("path", &path));
    release.send(()).expect("release");
    let opened = opened.recv_timeout(Duration::from_secs(60)).expect("board.open");
    assert!(!opened.is_error, "{}", opened.text);
    wait_until(&mut kit, "the other board", |k| k.shell().state.board_path.as_deref() == Some(other.join("board.kicad_pcb").as_path()));
    assert!(panel(&kit).message().is_none(), "the reply is not read yet");
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait_message(&mut kit, "saved padstack `P1`");
    assert!(find(&kit, |n| n == "Open padstack: Choose").is_some(), "nothing of this library is open");

    release.send(()).expect("release");
    save(&mut kit, "Save", "exists already");
    assert_eq!(other_lib.load("P1").expect("P1").size, (5_000_000, 5_000_000));
}

/// `Save` of an opened definition keeps its name, and says so when the name field differs.
// req: REQ_LIB_031
#[test]
fn req_lib_031_save_with_an_edited_name_points_to_save_as() {
    let p = Project::new("rename");
    let mut kit = p.open();
    click(&mut kit, "New Pad");
    enter(&mut kit, "Name", "P1");
    save(&mut kit, "Save", "saved padstack `P1`");
    assert!(panel(&kit).message().is_some_and(|m| !m.contains("Save As")), "{:?}", panel(&kit).message());

    enter(&mut kit, "Name", "P2");
    save(&mut kit, "Save", "Use Save As");
    assert!(panel(&kit).message().is_some_and(|m| m.contains("saved padstack `P1`")), "{:?}", panel(&kit).message());
    assert!(!p.project_lib().contains("P2"));
    // The typed name is still there.
    save(&mut kit, "Save As", "saved padstack `P2`");
    assert!(p.project_lib().contains("P2"));
}

/// Pixels of `rect` within a few levels of `colour`.
fn pixels(kit: &UiTestKit, rect: egui::Rect, colour: ticad_edit::appearance::Color) -> usize {
    let shot = kit.screenshot_region(rect.shrink(2.0));
    let want = [colour.r, colour.g, colour.b];
    let near = |p: [u8; 4]| p.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 6);
    (0..shot.height).flat_map(|y| (0..shot.width).map(move |x| (x, y))).filter(|&(x, y)| near(shot.pixel(x, y))).count()
}

// req: REQ_LIB_031
#[test]
fn req_lib_031_preview_top_view_and_cross_section() {
    let p = Project::new("preview");
    let mut kit = p.open();
    click(&mut kit, "New Pad");
    let (_, theme) = kit.shell().state.appearance_and_theme();
    let (front, inner, back) = (theme.layer_color(LayerId::F_CU), theme.layer_color(LayerId::inner(1)), theme.layer_color(LayerId::B_CU));
    let rects = |k: &UiTestKit| (panel(k).top_view_rect().expect("top view"), panel(k).section_rect().expect("section"));

    // A surface pad: copper on the front only, filled to the centre.
    let (top, section) = rects(&kit);
    let smd_front = pixels(&kit, top, front);
    assert!(smd_front > 2000, "the top view shows the front copper ({smd_front} pixels)");
    assert!(pixels(&kit, section, front) > 100);
    assert_eq!(pixels(&kit, section, back), 0, "a surface pad has nothing on the back");

    // A through hole: the hole is cut out of the copper, and the section runs through the stack.
    choose(&mut kit, "Pad type", "Through hole");
    let (top, section) = rects(&kit);
    let holed = pixels(&kit, egui::Rect::from_center_size(top.center(), egui::vec2(10.0, 10.0)), front);
    assert_eq!(holed, 0, "the hole is at the centre");
    for colour in [front, inner, back] {
        assert!(pixels(&kit, section, colour) > 50, "the section shows every copper layer");
    }

    // The preview follows the chosen layer.
    choose(&mut kit, "Preview layer", "In1.Cu");
    assert_eq!(panel(&kit).preview_layer(), LayerId::inner(1));
    let (top, _) = rects(&kit);
    assert!(pixels(&kit, top, inner) > 1000);
    assert_eq!(pixels(&kit, top, front), 0);

    // And every edit, without saving.
    let before = kit.screenshot_region(rects(&kit).0);
    edit_cell(&mut kit, "In1.Cu", ANTI_PAD, "3");
    assert_ne!(kit.screenshot_region(rects(&kit).0).rgba, before.rgba, "the anti-pad is drawn");
    let before = kit.screenshot_region(rects(&kit).1);
    click(&mut kit, "Post-machining");
    choose(&mut kit, "Top machining", "Countersink");
    assert_ne!(kit.screenshot_region(rects(&kit).1).rgba, before.rgba, "the countersink is drawn");
    let before = kit.screenshot_region(rects(&kit).1);
    click(&mut kit, "Back-drill");
    choose(&mut kit, "Bottom back-drill", "To layer");
    assert_ne!(kit.screenshot_region(rects(&kit).1).rgba, before.rgba, "the back-drill is drawn");

    let stack = kit.shell().state.snapshot.as_ref().expect("board").board.stack.clone();
    let shape = section_of(&draft(&kit), &stack);
    assert_eq!(shape.pads.len(), 4);
    assert_eq!(shape.barrel, Some((LayerId::F_CU, LayerId::B_CU)));
    assert_eq!(shape.back_drills.len(), 1);
    assert!(shape.back_drills[0].1 > 0, "the cut ends inside the board");
    assert_eq!(shape.post_machining.len(), 1);
    assert!(panel(&kit).draft().is_some() && !p.project_lib().dir().exists(), "previewing writes nothing");
}

// req: REQ_LIB_031
#[test]
fn req_lib_031_via_padstack_with_span() {
    let p = Project::new("via");
    let mut kit = p.open();
    click(&mut kit, "New Via");
    enter(&mut kit, "Name", "B13");
    let layers = |k: &UiTestKit| match draft(k).kind {
        PadstackKind::Via(v) => (v.kind, v.start, v.end),
        kind => panic!("not a via: {kind:?}"),
    };
    assert_eq!(layers(&kit), (ViaKind::Through, LayerId::F_CU, LayerId::B_CU));

    // Choosing a type gives it layers it may join.
    choose(&mut kit, "Via type", "Blind");
    assert_eq!(layers(&kit), (ViaKind::Blind, LayerId::F_CU, LayerId::inner(1)));
    choose(&mut kit, "End layer", "In2.Cu");
    assert_eq!(layers(&kit), (ViaKind::Blind, LayerId::F_CU, LayerId::inner(2)));
    // One it may not join is refused.
    choose(&mut kit, "End layer", "B.Cu");
    assert!(panel(&kit).message().is_some_and(|m| m.contains("cannot run from")), "{:?}", panel(&kit).message());
    assert_eq!(layers(&kit).2, LayerId::inner(2));
    enter(&mut kit, "Pad diameter", "0.5");
    click(&mut kit, "Drill");
    enter(&mut kit, "Hole diameter", "0.2");

    // The stack has no such span: the panel says so, and the section shows the span.
    assert!(find(&kit, |n| n.contains("not allowed by the layer stack")).is_some());
    let stack = kit.shell().state.snapshot.as_ref().expect("board").board.stack.clone();
    let shape = section_of(&draft(&kit), &stack);
    assert_eq!(shape.pads, [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2)]);
    assert_eq!(shape.barrel, Some((LayerId::F_CU, LayerId::inner(2))));
    let (_, theme) = kit.shell().state.appearance_and_theme();
    let section = panel(&kit).section_rect().expect("section");
    assert!(pixels(&kit, section, theme.layer_color(LayerId::F_CU)) > 50);
    assert_eq!(pixels(&kit, section, theme.layer_color(LayerId::B_CU)), 0, "the blind via stops short of the back");

    save(&mut kit, "Save", "saved padstack `B13`");
    let saved = p.project_lib().load("B13").expect("B13");
    assert_eq!((saved.size.0, saved.drill.as_ref().map(|d| d.size.0)), (500_000, Some(200_000)));
    assert!(matches!(saved.kind, PadstackKind::Via(v) if (v.kind, v.start, v.end) == (ViaKind::Blind, LayerId::F_CU, LayerId::inner(2))));

    // A micro via may have a slotted hole.
    choose(&mut kit, "Via type", "Micro");
    choose(&mut kit, "Slot", "Oval");
    enter(&mut kit, "Slot length", "0.3");
    enter(&mut kit, "Slot width", "0.15");
    enter(&mut kit, "Slot rotation", "45");
    enter(&mut kit, "Name", "Slot");
    save(&mut kit, "Save As", "saved padstack `Slot`");
    let slot = p.project_lib().load("Slot").expect("Slot").padstack.slot.expect("slot");
    assert_eq!((slot.length, slot.width, slot.rotation), (300_000, 150_000, 45.0));
}

/// The `definition` parameter the panel saves with writes the same file by the registry, tl and
/// MCP (UIG-065).
#[test]
fn padstack_definition_parameter_is_the_same_by_registry_tl_and_mcp() {
    let p = Project::new("parity");
    let mut def = PadstackDef::pad("any", PadKind::Smd, PadShape::Rect, (2_000_000, 1_000_000), None);
    def.mask_margin = Some(0);
    def.padstack.sizing.insert(Dependent::Mask, "size * 0.05".to_owned());
    def.resolve_sizing().expect("sizing");
    let definition = def.to_text().lines().map(str::trim).collect::<Vec<_>>().join(" ");

    let registry = ticad_edit::commands::registry();
    let params = Params::new().text("name", "Same").text("scope", "project").text("definition", &definition);
    let line = ticad_edit::tl::format_line(&registry, "padstack.new", &params).expect("tl line");
    let routes: Vec<String> = ["registry", "tl", "mcp"]
        .iter()
        .map(|route| {
            let dir = p.dir.join(route);
            std::fs::create_dir_all(&dir).expect("route dir");
            std::fs::write(dir.join("board.kicad_pcb"), BOARD).expect("board");
            let mut engine = p.engine(&dir.join("board.kicad_pcb"));
            match *route {
                "registry" => {
                    let r = engine.invoke("padstack.new", params.clone());
                    assert!(!r.is_error, "{}", r.text);
                }
                "tl" => {
                    let r = ticad_dsl::exec_line(&mut engine, &line).expect("a line");
                    assert!(!r.reply.is_error, "{}", r.reply.text);
                }
                _ => {
                    let handle = EngineHandle::spawn(engine);
                    let reg = ticad_edit::commands::registry();
                    let args = serde_json::json!({"name": "Same", "scope": "project", "definition": definition});
                    let r = ticad_mcp::generated::call(&reg, &handle, "padstack_new", args.as_object()).expect("an MCP tool");
                    assert_ne!(r.is_error, Some(true), "{r:?}");
                }
            }
            std::fs::read_to_string(dir.join("padstacks/Same.tpadstack")).expect("saved file")
        })
        .collect();
    assert_eq!(routes[0], routes[1]);
    assert_eq!(routes[0], routes[2]);
    assert_eq!(PadstackDef::from_text(&routes[0]).expect("reads back"), PadstackDef { name: "Same".to_owned(), ..def });

    let mut engine = p.engine(&p.dir.join("board.kicad_pcb"));
    let r = engine.invoke("padstack.new", Params::new().text("name", "Two").text("from", "U1.1").text("definition", &definition));
    assert!(r.is_error && r.text.contains("not both"), "{}", r.text);
}
