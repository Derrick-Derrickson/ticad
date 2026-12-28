//! Placing a footprint from the library (T3.140, REQ_BRD_085, ARCH_PLACE_001, ARCH_LIB_001):
//! `place.footprint` and the canvas tool that carries the chosen footprint on the cursor.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{AccessibleNode, UiTestKit};
use ticad_dsl::generated::format_line;
use ticad_edit::tool::{OverlayPrimitive, Tool};
use ticad_edit::tools::{PlaceFootprintTool, PLACE_FOOTPRINT_TOOL_ID};
use ticad_edit::view::ViewportSize;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_lib::{identity_of, LibId, UserLibraries};
use ticad_model::units::{to_mm, Point};
use ticad_model::{Footprint, LayerId, NetId};
use ticad_testkit::{parity_run, standard_registry};

/// The tests change the process environment, so they run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

const FOOTPRINT: &str = "T3140Lib:Part";

/// A footprint that is not symmetric, so a rotation and a flip both show.
const PART: &str = r#"(footprint "Part" (version 20241229) (generator "pcbnew") (layer "F.Cu")
  (descr "Test part") (attr smd)
  (property "Reference" "REF**" (at 0 -2.5 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "Part" (at 0 2.5 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (fp_rect (start -3 -1.5) (end 3 1.5) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "crtyd"))
  (pad "1" smd rect (at -2 0) (size 1.2 1.6) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-1"))
  (pad "2" smd rect (at 2 0.5) (size 1.2 0.8) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-2")))
"#;

/// A footprint as older library files write it: the reference is a text, and there is no value.
const OLD_PART: &str = r#"(footprint "Old" (layer "F.Cu")
  (fp_text reference "REF**" (at 0 -2) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (fp_text user "${REFERENCE}" (at 0 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu")))
"#;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen")
    (46 "B.CrtYd" user "B.Courtyard") (47 "F.CrtYd" user "F.Courtyard") (48 "B.Fab" user) (49 "F.Fab" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge-1"))
)
"#;

/// A board and its one library in a temporary directory that is removed on drop, with the user's
/// configuration and cache kept inside it.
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
        let dir = std::env::temp_dir().join(format!("ticad-place-lib-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let config = dir.join("config");
        let cache = dir.join("cache");
        let lib = dir.join("T3140Lib.pretty");
        for d in [&config, &cache, &lib] {
            std::fs::create_dir_all(d).expect("temp dirs");
        }
        // The machine's global library table and index cache stay out of the tests.
        // SAFETY: the tests of this binary hold `LOCK`, so none reads the environment meanwhile.
        unsafe {
            for name in ["XDG_CONFIG_HOME", "HOME", "APPDATA"] {
                std::env::set_var(name, &config);
            }
            for name in ["XDG_CACHE_HOME", "LOCALAPPDATA"] {
                std::env::set_var(name, &cache);
            }
            std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
        }
        std::fs::write(lib.join("Part.kicad_mod"), PART).expect("footprint");
        // An absolute path, so the table also serves the copies of the board the parity kit makes.
        let table = format!(
            "(fp_lib_table\n  (lib (name \"T3140Lib\") (type \"KiCad\") (uri \"{}\") (options \"\") (descr \"\"))\n)\n",
            lib.display().to_string().replace('\\', "/")
        );
        std::fs::write(dir.join("fp-lib-table"), table).expect("table");
        std::fs::write(dir.join("board.kicad_pcb"), BOARD).expect("board");
        Project { dir, _lock: lock }
    }

    fn board(&self) -> PathBuf {
        self.dir.join("board.kicad_pcb")
    }

    /// An application on the board, with the user's lists kept in the project directory.
    fn open(&self) -> (UiTestKit, UserLibraries) {
        let registry = ticad_edit::commands::registry();
        let user = registry.user_libraries();
        user.attach(self.dir.join("library_state.json"));
        let engine = engine_on(&self.board(), registry);
        let mut kit = UiTestKit::with_engine(engine, [1280, 800]).expect("headless kit");
        kit.render_initial();
        (kit, user)
    }
}

/// A headless engine with the standard commands, on the board `path`.
fn engine_on(path: &Path, registry: ticad_edit::Registry) -> Engine {
    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(registry));
    open_board(&mut engine, path);
    engine
}

fn open_board(engine: &mut Engine, path: &Path) {
    let reply = engine.invoke("board.open", Params::new().text("path", &path.display().to_string()));
    assert!(!reply.is_error, "board.open: {}", reply.text);
}

#[track_caller]
fn wait_until(kit: &mut UiTestKit, what: &str, mut done: impl FnMut(&mut UiTestKit) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        if done(kit) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
        // A frame on request too, so that a change with no wake is still seen.
        kit.feed_event(egui::Event::Zoom(1.0));
    }
}

fn node(kit: &UiTestKit, name: &str) -> Option<AccessibleNode> {
    kit.find_all_by_name(name).into_iter().next()
}

#[track_caller]
fn centre_of(kit: &mut UiTestKit, name: &str) -> egui::Pos2 {
    wait_until(kit, name, |k| node(k, name).and_then(|n| n.bounds).is_some());
    node(kit, name).and_then(|n| n.bounds).expect("bounds").center()
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn double_click(kit: &mut UiTestKit, pos: egui::Pos2) {
    // Past the double click time of any earlier click, which would make this a triple click.
    for _ in 0..30 {
        kit.feed_event(egui::Event::PointerMoved(pos));
    }
    for pressed in [true, false, true, false] {
        kit.feed_event(button(pos, pressed));
    }
    kit.settle();
}

fn press(kit: &mut UiTestKit, key: egui::Key, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        kit.feed_event(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers });
    }
    kit.settle();
}

fn screen(kit: &UiTestKit, x: f64, y: f64) -> egui::Pos2 {
    let canvas = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(canvas.width() as f64, canvas.height() as f64);
    let p = kit.shell().state.editor.view.board_to_screen(Point::mm(x, y), viewport);
    let pos = egui::pos2(canvas.min.x + p.x as f32, canvas.min.y + p.y as f32);
    assert!(canvas.contains(pos), "({x}, {y}) is off the canvas");
    pos
}

fn move_to(kit: &mut UiTestKit, x: f64, y: f64) {
    let pos = screen(kit, x, y);
    kit.feed_event(egui::Event::PointerMoved(pos));
    kit.settle();
}

fn tool_id(kit: &UiTestKit) -> Option<&str> {
    kit.shell().state.editor.active_tool_id()
}

/// The footprint the placement tool carries, once it is loaded.
fn carried(kit: &UiTestKit) -> Option<Footprint> {
    let tool: &dyn Tool = kit.shell().state.editor.tools.active()?;
    tool.as_any()?.downcast_ref::<PlaceFootprintTool>()?.preview_footprint()
}

#[track_caller]
fn wait_carried(kit: &mut UiTestKit) -> Footprint {
    wait_until(kit, "the footprint on the cursor", |k| carried(k).is_some());
    carried(kit).expect("carried")
}

fn footprints(kit: &UiTestKit) -> Vec<Footprint> {
    let snap = kit.shell().state.snapshot.as_ref().expect("board open");
    snap.board.footprints.iter().cloned().collect()
}

#[track_caller]
fn wait_footprints(kit: &mut UiTestKit, n: usize) -> Vec<Footprint> {
    wait_until(kit, &format!("{n} footprints"), |k| footprints(k).len() == n);
    footprints(kit)
}

fn near(p: Point, x: f64, y: f64) -> bool {
    (to_mm(p.x) - x).abs() < 0.6 && (to_mm(p.y) - y).abs() < 0.6
}

fn degrees(angle: f64) -> f64 {
    angle.rem_euclid(360.0)
}

fn assert_no_preview(kit: &UiTestKit) {
    let preview = kit.shell().state.editor.preview();
    let rects = preview.primitives.iter().filter(|p| matches!(p, OverlayPrimitive::Rect { .. })).count();
    assert_eq!(rects, 0, "no footprint outline is left on the canvas");
}

/// The part of the window round the point `(x, y)` mm of the board.
fn crop_at(kit: &UiTestKit, x: f64, y: f64) -> Vec<u8> {
    let pos = screen(kit, x, y);
    kit.screenshot_region(egui::Rect::from_center_size(pos, egui::vec2(12.0, 12.0))).rgba
}

// req: REQ_BRD_085
#[test]
fn req_brd_085_chosen_footprint_follows_cursor_and_places_on_click() {
    let project = Project::new("ui");
    let (mut kit, user) = project.open();
    // With no footprint named there is one to choose: the menu entry opens the Libraries panel.
    kit.shell_mut().state.send_command("place.footprint", Params::new());
    wait_until(&mut kit, "the library row", |k| node(k, "Library T3140Lib").is_some());
    let library = centre_of(&mut kit, "Library T3140Lib");
    kit.click_pos(library);
    let row = centre_of(&mut kit, FOOTPRINT);

    // Nothing is drawn where the courtyard corner will be while no footprint is chosen.
    move_to(&mut kit, 4.0, 4.0);
    let empty = crop_at(&kit, 17.0, 14.5);

    // Double click in the Libraries panel: the footprint is on the cursor.
    double_click(&mut kit, row);
    assert_eq!(tool_id(&kit), Some(PLACE_FOOTPRINT_TOOL_ID));
    wait_carried(&mut kit);
    move_to(&mut kit, 10.0, 10.0);
    assert!(near(wait_carried(&mut kit).pos, 10.0, 10.0));
    move_to(&mut kit, 20.0, 16.0);
    let fp = carried(&kit).expect("carried");
    assert!(near(fp.pos, 20.0, 16.0), "the footprint follows the cursor: {:?}", fp.pos);
    wait_until(&mut kit, "the preview drawn", |k| crop_at(k, 17.0, 14.5) != empty);
    let hint = kit.shell().state.status.tool_hint.clone().unwrap_or_default();
    for part in ["Click to place the footprint", "R rotate", "F flip", "Esc cancel"] {
        assert!(hint.contains(part), "status hint {hint:?} names {part:?}");
    }
    assert!(footprints(&kit).is_empty(), "nothing is committed before the click");

    // Rotate and flip while it is carried.
    press(&mut kit, egui::Key::R, egui::Modifiers::NONE);
    assert_eq!(degrees(carried(&kit).expect("carried").angle), 90.0);
    press(&mut kit, egui::Key::F, egui::Modifiers::NONE);
    let flipped = carried(&kit).expect("carried");
    assert_eq!(flipped.layer, LayerId::B_CU);
    assert_eq!(degrees(flipped.angle), 270.0, "the flip mirrors the rotation");
    press(&mut kit, egui::Key::F, egui::Modifiers::NONE);
    press(&mut kit, egui::Key::F, egui::Modifiers::NONE);

    move_to(&mut kit, 25.0, 18.0);
    let carried_at = carried(&kit).expect("carried");
    let pos = screen(&kit, 25.0, 18.0);
    kit.click_pos(pos);
    let placed = wait_footprints(&mut kit, 1).remove(0);
    assert_eq!(placed.pos, carried_at.pos, "it is placed where it was shown");
    assert_eq!(degrees(placed.angle), 270.0);
    assert_eq!(placed.layer, LayerId::B_CU);
    assert_eq!(placed.lib_id, FOOTPRINT);
    assert!(placed.is_board_only());
    for (a, b) in placed.pads.iter().zip(&carried_at.pads) {
        assert_eq!(a.pos, b.pos, "pads are where the preview had them");
    }
    assert_eq!(tool_id(&kit), Some("select"), "one click places one footprint");
    assert_eq!(kit.shell().state.active_tool, "Select");
    assert_eq!(user.recent(10), vec![LibId::parse(FOOTPRINT).unwrap()]);

    // The whole placement, rotation and flip included, is one undo step.
    let reply = kit.shell().state.handle.invoke_wait("edit.undo", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    wait_footprints(&mut kit, 0);

    // Escape drops the carried footprint and goes back to Select (UIG-056).
    let row = centre_of(&mut kit, FOOTPRINT);
    double_click(&mut kit, row);
    wait_carried(&mut kit);
    move_to(&mut kit, 20.0, 16.0);
    press(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(tool_id(&kit), Some("select"));
    assert_no_preview(&kit);
    assert!(footprints(&kit).is_empty());

    // From the palette: the command without a position starts the tool.
    move_to(&mut kit, 4.0, 4.0);
    press(&mut kit, egui::Key::P, egui::Modifiers { ctrl: true, shift: true, command: true, ..Default::default() });
    assert!(kit.shell().palette.is_open(), "Ctrl+Shift+P opens the palette");
    kit.feed_event(egui::Event::Text("place.footprint".into()));
    kit.settle();
    press(&mut kit, egui::Key::Enter, egui::Modifiers::NONE);
    assert!(kit.shell().palette.stepping().is_some(), "the palette asks for the footprint");
    kit.feed_event(egui::Event::Text(FOOTPRINT.into()));
    kit.settle();
    press(&mut kit, egui::Key::Enter, egui::Modifiers::NONE);
    assert_eq!(tool_id(&kit), Some(PLACE_FOOTPRINT_TOOL_ID));
    wait_carried(&mut kit);
    move_to(&mut kit, 10.0, 8.0);
    let pos = screen(&kit, 10.0, 8.0);
    kit.click_pos(pos);
    let placed = wait_footprints(&mut kit, 1).remove(0);
    assert!(near(placed.pos, 10.0, 8.0));
    assert_eq!(placed.layer, LayerId::F_CU);

    // A footprint the libraries do not have is reported in the tool hint, and places nothing.
    kit.shell_mut().state.send_command("place.footprint", Params::new().text("footprint", "T3140Lib:Missing"));
    wait_until(&mut kit, "the load to fail", |k| {
        k.shell().state.status.tool_hint.as_deref().is_some_and(|h| h.contains("T3140Lib:Missing"))
    });
    let pos = screen(&kit, 30.0, 6.0);
    kit.click_pos(pos);
    assert_eq!(tool_id(&kit), Some(PLACE_FOOTPRINT_TOOL_ID));
    press(&mut kit, egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(tool_id(&kit), Some("select"));
    assert_eq!(footprints(&kit).len(), 1);

    // Dragged from the Libraries panel onto the board.
    let row = centre_of(&mut kit, FOOTPRINT);
    let drop = screen(&kit, 28.0, 20.0);
    kit.feed_event(egui::Event::PointerMoved(row));
    kit.feed_event(button(row, true));
    for step in 1..=4 {
        kit.feed_event(egui::Event::PointerMoved(row + (drop - row) * (step as f32 / 4.0)));
    }
    assert_eq!(tool_id(&kit), Some(PLACE_FOOTPRINT_TOOL_ID), "dragging attaches the footprint");
    wait_carried(&mut kit);
    kit.feed_event(egui::Event::PointerMoved(drop));
    assert!(near(carried(&kit).expect("carried").pos, 28.0, 20.0));
    kit.feed_event(button(drop, false));
    let both = wait_footprints(&mut kit, 2);
    assert!(both.iter().any(|f| near(f.pos, 28.0, 20.0)), "it is placed where it was dropped");
    assert_ne!(both[0].reference, both[1].reference);
    assert_eq!(tool_id(&kit), Some("select"));
}

// req: REQ_BRD_085
#[test]
fn req_brd_085_same_board_by_registry_tl_mcp() {
    let project = Project::new("parity");
    let params = Params::new()
        .text("footprint", FOOTPRINT)
        .text("at", "12,8")
        .text("ref", "J7")
        .with("rot", Value::Angle(90.0))
        .text("side", "back");
    let out = parity_run(&standard_registry, &project.board(), &[], "place.footprint", params, |reg, p| {
        format_line(reg, "place.footprint", p).expect("tl line")
    });
    assert_eq!(out.steps, 1, "one undo step");
    let saved = project.dir.join("out.kicad_pcb");
    std::fs::write(&saved, &out.bytes).expect("write");
    let engine = engine_on(&saved, standard_registry());
    let fp = engine.board().unwrap().footprint("J7").expect("J7").clone();
    assert_eq!((fp.pos, fp.layer, degrees(fp.angle)), (Point::mm(12.0, 8.0), LayerId::B_CU, 90.0));
    assert_eq!(fp.lib_id, FOOTPRINT);
    assert!(fp.is_board_only());

    // Without a position there is nothing to do headless: the board is left alone.
    let mut engine = engine_on(&project.board(), standard_registry());
    let reply = engine.invoke("place.footprint", Params::new().text("footprint", FOOTPRINT));
    assert!(reply.is_error && reply.text.contains("at=X,Y"), "{}", reply.text);
    assert!(engine.board().unwrap().footprints.is_empty());
}

// req: REQ_BRD_085
#[test]
fn placed_footprint_has_identity_and_enters_recents() {
    let project = Project::new("identity");
    let registry = ticad_edit::commands::registry();
    let user = registry.user_libraries();
    let mut engine = engine_on(&project.board(), registry);
    let place = |engine: &mut Engine, footprint: &str, extra: &[(&str, &str)]| {
        let mut p = Params::new().text("footprint", footprint).text("at", "10,10");
        for (name, value) in extra {
            p = p.text(name, value);
        }
        engine.invoke("place.footprint", p)
    };

    for bad in ["T3140Lib:Missing", "Nowhere:Part", "Part"] {
        let reply = place(&mut engine, bad, &[]);
        assert!(reply.is_error, "{bad}: {}", reply.text);
    }
    assert!(engine.board().unwrap().footprints.is_empty());
    assert!(user.recent(10).is_empty(), "a refused placement is not a use");

    for _ in 0..2 {
        let reply = place(&mut engine, FOOTPRINT, &[]);
        assert!(!reply.is_error, "{}", reply.text);
    }
    let reply = place(&mut engine, FOOTPRINT, &[("ref", "REF1")]);
    assert!(reply.is_error && reply.text.contains("REF1"), "a taken reference is refused: {}", reply.text);

    let id = LibId::parse(FOOTPRINT).unwrap();
    assert_eq!(user.recent(10), vec![id.clone()]);

    // A library file in the old form, with its reference as a text and no value, keeps both.
    std::fs::write(project.dir.join("T3140Lib.pretty/Old.kicad_mod"), OLD_PART).expect("footprint");
    let reply = place(&mut engine, "T3140Lib:Old", &[("ref", "J3"), ("side", "back")]);
    assert!(!reply.is_error, "{}", reply.text);
    let saved = project.dir.join("saved.kicad_pcb");
    let reply = engine.invoke("board.save", Params::new().text("path", &saved.display().to_string()));
    assert!(!reply.is_error, "{}", reply.text);
    let reread = engine_on(&saved, standard_registry());
    let board = reread.board().unwrap();
    assert_eq!(board.footprints.len(), 3);
    let old = board.footprint("J3").expect("J3 is saved");
    assert_eq!((old.value.as_str(), old.layer), ("Old", LayerId::B_CU));
    // What was placed is what the saved board gives back.
    for live in engine.board().unwrap().footprints.iter() {
        assert_eq!(Some(live), board.footprint(&live.reference));
    }
    let parts: Vec<&Footprint> = board.footprints.iter().filter(|f| f.reference != "J3").collect();
    let mut refs: Vec<&str> = parts.iter().map(|f| f.reference.as_str()).collect();
    refs.sort();
    assert_eq!(refs, ["REF1", "REF2"]);
    let mut uuids = std::collections::HashSet::new();
    for fp in parts {
        assert_eq!(identity_of(fp), Some((id.clone(), None)));
        assert!(fp.is_board_only());
        assert!(uuids.insert(fp.uuid.clone()));
        for pad in &fp.pads {
            assert_eq!(pad.net, NetId::NONE);
            assert!(uuids.insert(pad.uuid.clone()), "placing twice repeats no uuid");
        }
        for graphic in &fp.graphics {
            assert!(uuids.insert(graphic.uuid.clone()), "placing twice repeats no uuid");
        }
    }
}
