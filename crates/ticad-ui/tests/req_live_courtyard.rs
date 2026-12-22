//! Live courtyard collision while the move tool drags components (T3.061, REQ_BRD_202).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::selection::Selection;
use ticad_edit::state::EditorState;
use ticad_edit::tools::{CollisionReport, MoveTool, COLLISION_COLOR};
use ticad_edit::units::UnitsHandle;
use ticad_edit::view::ViewportSize;
use ticad_edit::{Input, Modifiers, MouseButton};
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::testkit::{Screenshot, UiTestKit};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_ui_courtyard_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn settle(kit: &mut UiTestKit) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        if !kit.shell().state.editor.has_pending_work() {
            break;
        }
        assert!(Instant::now() < deadline, "move preview job did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    kit.settle();
}

/// Returns the screen position of a board point on the canvas.
fn screen(kit: &UiTestKit, point: Point) -> egui::Pos2 {
    let state = &kit.shell().state;
    let rect = kit.regions().canvas.expect("canvas rect");
    let viewport = ViewportSize::new(f64::from(rect.width()), f64::from(rect.height()));
    let at = state.editor.view.board_to_screen(point, viewport);
    egui::pos2(rect.min.x + at.x as f32, rect.min.y + at.y as f32)
}

fn pointer_to(kit: &mut UiTestKit, point: Point) {
    let pos = screen(kit, point);
    kit.feed_event(egui::Event::PointerMoved(pos));
    settle(kit);
}

fn press(kit: &mut UiTestKit, point: Point) {
    pointer_to(kit, point);
    let pos = screen(kit, point);
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    settle(kit);
}

/// Open two 0805-sized parts, M1 at (20, 20) and M2 at (30, 20), and pick M1 up with the move tool.
fn drag_fixture(dir: &TempDir) -> UiTestKit {
    let path = dir.0.join("board.kicad_pcb");
    BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("M1", 20.0, 20.0)
        .smd2("M2", 30.0, 20.0)
        .build()
        .save(Some(&path))
        .unwrap();
    let mut kit = UiTestKit::with_corpus_board(&path, [1280, 800]).expect("headless UiTestKit");
    kit.render_initial();
    settle(&mut kit);
    // Zoom in, so that the hatched courtyards cover enough pixels to count.
    kit.shell_mut().state.editor.view.center = Point::mm(25.0, 20.0);
    kit.shell_mut().state.editor.view.nm_per_px = 25_000.0;
    settle(&mut kit);

    let snap = kit.shell().state.snapshot.clone().expect("snapshot");
    kit.shell_mut()
        .state
        .editor
        .activate_tool(Box::new(MoveTool::default()), &snap);
    press(&mut kit, Point::mm(20.0, 20.0));
    kit
}

fn move_tool(kit: &UiTestKit) -> CollisionReport {
    kit.shell()
        .state
        .editor
        .tools
        .active()
        .and_then(|t| t.as_any())
        .and_then(|a| a.downcast_ref::<MoveTool>())
        .expect("the move tool is active")
        .collisions()
}

/// Counts the canvas.error pixels in a 5 mm by 3 mm box of the board around `centre`.
fn error_pixels(kit: &UiTestKit, shot: &Screenshot, centre: Point) -> usize {
    let a = screen(kit, centre + Point::mm(-2.5, -1.5));
    let b = screen(kit, centre + Point::mm(2.5, 1.5));
    let want = [COLLISION_COLOR.r, COLLISION_COLOR.g, COLLISION_COLOR.b];
    let mut n = 0;
    for y in a.y.min(b.y) as u32..a.y.max(b.y) as u32 {
        for x in a.x.min(b.x) as u32..a.x.max(b.x) as u32 {
            let p = shot.pixel(x, y);
            if p.iter().zip(want).all(|(&got, w)| got.abs_diff(w) <= 40) {
                n += 1;
            }
        }
    }
    n
}

fn hint(kit: &UiTestKit) -> String {
    kit.shell().state.status.tool_hint.clone().unwrap_or_default()
}

// req: REQ_BRD_202
#[test]
fn req_brd_202_overlap_hatched_while_dragging() {
    let dir = TempDir::new("hatched");
    let mut kit = drag_fixture(&dir);
    let other = Point::mm(30.0, 20.0);
    let shot = kit.screenshot();
    assert_eq!(error_pixels(&kit, &shot, other), 0, "no error colour before the overlap");

    // M1 moves 8 mm, so the two courtyards overlap. The button stays down: the move is live.
    pointer_to(&mut kit, Point::mm(28.0, 20.0));

    let report = move_tool(&kit);
    assert_eq!(report.names, ["M2"]);
    assert_eq!(report.highlights.len(), 2, "both overlapping courtyards are highlighted");
    assert!(report.highlights.iter().all(|h| h.hatch.len() >= 4), "hatched, not only coloured");
    assert!(hint(&kit).contains("M2"), "the tool hint names the other component: {}", hint(&kit));

    let shot = kit.screenshot();
    let on_other = error_pixels(&kit, &shot, other);
    assert!(on_other > 100, "M2 courtyard hatched in canvas.error: {on_other} pixels");
    let on_moved = error_pixels(&kit, &shot, Point::mm(28.0, 20.0));
    assert!(on_moved > 100, "moved courtyard hatched in canvas.error: {on_moved} pixels");
}

// req: REQ_BRD_202
#[test]
fn req_brd_202_highlight_clears_when_overlap_ends() {
    let dir = TempDir::new("clears");
    let mut kit = drag_fixture(&dir);
    pointer_to(&mut kit, Point::mm(28.0, 20.0));
    assert!(!move_tool(&kit).is_empty());

    pointer_to(&mut kit, Point::mm(20.0, 28.0));

    assert!(move_tool(&kit).is_empty());
    assert!(!hint(&kit).contains("M2"), "the hint no longer names M2: {}", hint(&kit));
    let shot = kit.screenshot();
    assert_eq!(error_pixels(&kit, &shot, Point::mm(30.0, 20.0)), 0);
    assert_eq!(error_pixels(&kit, &shot, Point::mm(20.0, 28.0)), 0);
}

fn wait(state: &mut EditorState) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.has_pending_work() {
        state.poll();
        assert!(Instant::now() < deadline, "move preview job did not finish");
        std::thread::yield_now();
    }
}

// req: REQ_BRD_202
#[test]
fn req_brd_202_latency_within_5_ms_on_largest_board() {
    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb");
    let mut engine = Engine::new();
    engine.open(&corpus).expect("open the largest corpus board");
    engine.item_index().expect("item index");
    let snap = engine.snapshot().expect("snapshot");
    assert!(snap.board.footprints.len() > 500, "the largest board has many footprints");

    // Drag one courtyard footprint across another. Some measured cursor positions then collide.
    let with_courtyard: Vec<_> = snap
        .board
        .footprints
        .iter()
        .filter(|f| f.courtyard(ticad_model::LayerId::F_CRTYD).is_some())
        .collect();
    let (subject, target) = (with_courtyard[0], with_courtyard[1]);
    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace([subject.uuid.clone()]);
    let tool = MoveTool::new(selection, AppearanceHandle::default(), UnitsHandle::default());
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(
        &Input::PointerDown {
            point: subject.pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait(&mut state);

    let mut times = Vec::new();
    let mut collided = false;
    for i in 0..41 {
        let point = target.pos + Point::mm(f64::from(i - 20) * 0.1, 0.0);
        let start = Instant::now();
        state.on_input(&Input::PointerMove { point, modifiers: Modifiers::NONE }, &snap);
        wait(&mut state);
        times.push(start.elapsed());
        let tool = state.tools.active().and_then(|t| t.as_any());
        let tool = tool.and_then(|a| a.downcast_ref::<MoveTool>());
        collided |= tool.is_some_and(|t| !t.collisions().is_empty());
    }
    assert!(collided, "no cursor position collided");
    times.sort_unstable();
    let median = times[times.len() / 2];
    assert!(median < Duration::from_millis(5), "median pointer-to-highlight {median:?}");
    eprintln!("median pointer-to-highlight {median:?}, worst {:?}", times[times.len() - 1]);
}
