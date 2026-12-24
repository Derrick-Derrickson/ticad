//! T3.061: live courtyard collision while the move tool drags components (REQ_BRD_202).

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::tool::{Input, Modifiers, MouseButton, OverlayColor, OverlayPrimitive};
use ticad_edit::tools::MoveTool;
use ticad_edit::units::UnitsHandle;
use ticad_edit::view::ViewportSize;
use ticad_edit::Selection;
use ticad_model::units::{Point, Rect};
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::testkit::{Screenshot, UiTestKit};

/// `canvas.error` of the default (dark) canvas theme.
const ERROR_RGB: [u8; 3] = [0xF0, 0x66, 0x74];

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// U1 at (20, 20), R2 10 mm to its right, R3 10 mm below: courtyards of 3.5 x 1.7 mm.
fn open_board(tag: &str) -> (TempDir, UiTestKit) {
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad_ui_live_courtyard_{tag}_{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let pcb = dir.0.join("board.kicad_pcb");
    BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 20.0, 20.0)
        .smd2("R2", 30.0, 20.0)
        .smd2("R3", 20.0, 30.0)
        .build()
        .save(Some(&pcb))
        .unwrap();
    let mut kit = UiTestKit::with_corpus_board(&pcb, [1280, 800]).expect("headless UiTestKit");
    kit.render_initial();
    assert!(kit.shell_mut().state.activate_interactive_tool("move"));
    wait_preview(&mut kit);
    (dir, kit)
}

/// Step frames until the move tool's background job has been applied and painted.
fn wait_preview(kit: &mut UiTestKit) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        kit.step_frame();
        if !kit.shell().state.editor.has_pending_work() {
            break;
        }
        assert!(Instant::now() < deadline, "move preview job did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    kit.settle();
}

fn screen_pos(kit: &UiTestKit, x_mm: f64, y_mm: f64) -> egui::Pos2 {
    let canvas = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(canvas.width() as f64, canvas.height() as f64);
    let p = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(Point::mm(x_mm, y_mm), viewport);
    egui::pos2(canvas.min.x + p.x as f32, canvas.min.y + p.y as f32)
}

fn pointer_move(kit: &mut UiTestKit, x_mm: f64, y_mm: f64) {
    let pos = screen_pos(kit, x_mm, y_mm);
    kit.feed_event(egui::Event::PointerMoved(pos));
    wait_preview(kit);
}

fn pointer_button(kit: &mut UiTestKit, x_mm: f64, y_mm: f64, pressed: bool) {
    let pos = screen_pos(kit, x_mm, y_mm);
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    wait_preview(kit);
}

/// Press on U1's pad 1 (19, 20), so a pointer at `(19 + dx, 20)` drags U1 to `(20 + dx, 20)`.
fn grab_u1(kit: &mut UiTestKit) {
    pointer_move(kit, 19.0, 20.0);
    pointer_button(kit, 19.0, 20.0, true);
}

/// Fraction of the pixels of the board-space box that have the `canvas.error` colour.
fn error_fraction(kit: &UiTestKit, shot: &Screenshot, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let rect = egui::Rect::from_two_pos(screen_pos(kit, x0, y0), screen_pos(kit, x1, y1));
    let crop = shot.crop(rect);
    let total = (crop.width * crop.height) as usize;
    assert!(total > 100, "sample box too small: {total} px");
    let hits = crop
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| (0..3).all(|i| p[i].abs_diff(ERROR_RGB[i]) <= 30))
        .count();
    hits as f64 / total as f64
}

fn tool_hint(kit: &UiTestKit) -> String {
    kit.shell().state.status.tool_hint.clone().unwrap_or_default()
}

fn error_primitives(kit: &UiTestKit) -> usize {
    kit.shell()
        .state
        .editor
        .preview()
        .primitives
        .iter()
        .filter(|p| match p {
            OverlayPrimitive::Line { color, .. } | OverlayPrimitive::Polyline { color, .. } => {
                *color == OverlayColor::CANVAS_ERROR
            }
            _ => false,
        })
        .count()
}

// Sample boxes while U1 is dragged to x = 28: inside one courtyard only, clear of its outline.
const MOVED_ONLY: [f64; 4] = [26.5, 19.4, 28.0, 20.6];
const OTHER_ONLY: [f64; 4] = [30.0, 19.4, 31.5, 20.6];

// req: REQ_BRD_202
#[test]
fn req_brd_202_overlap_hatched_while_dragging() {
    let (_dir, mut kit) = open_board("hatch");
    let before = kit.screenshot();
    for [x0, y0, x1, y1] in [MOVED_ONLY, OTHER_ONLY] {
        assert_eq!(error_fraction(&kit, &before, x0, y0, x1, y1), 0.0);
    }

    grab_u1(&mut kit);
    pointer_move(&mut kit, 27.0, 20.0);

    let during = kit.screenshot();
    for [x0, y0, x1, y1] in [MOVED_ONLY, OTHER_ONLY] {
        let f = error_fraction(&kit, &during, x0, y0, x1, y1);
        // Hatching: a pattern, not a solid fill (UIG-045, UIG-060).
        assert!(f > 0.02 && f < 0.6, "no error hatching in {x0}..{x1}: fraction {f}");
    }
    // R3 overlaps nothing.
    assert_eq!(error_fraction(&kit, &during, 18.5, 29.4, 21.5, 30.6), 0.0);

    let hint = tool_hint(&kit);
    assert!(hint.contains("R2"), "hint names the other component: {hint:?}");
    assert!(!hint.contains("R3") && !hint.contains("U1"), "{hint:?}");

    // The free placement mode does not block the move.
    pointer_button(&mut kit, 27.0, 20.0, false);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        kit.shell_mut().state.poll_changes();
        kit.step_frame();
        let snap = kit.shell().state.snapshot.clone().expect("snapshot");
        let u1 = snap.board.footprints.iter().find(|f| f.reference == "U1").unwrap();
        if u1.pos == Point::mm(28.0, 20.0) {
            break;
        }
        assert!(Instant::now() < deadline, "the overlapping move was not committed: U1 at {:?}", u1.pos);
        std::thread::sleep(Duration::from_millis(5));
    }
}

// req: REQ_BRD_202
#[test]
fn req_brd_202_highlight_clears_when_overlap_ends() {
    let (_dir, mut kit) = open_board("clears");
    grab_u1(&mut kit);
    pointer_move(&mut kit, 27.0, 20.0);
    assert!(error_primitives(&kit) > 0, "overlap must be highlighted first");
    assert!(tool_hint(&kit).contains("R2"));

    // Back clear of R2, still dragging.
    pointer_move(&mut kit, 22.0, 20.0);
    assert_eq!(error_primitives(&kit), 0);
    assert!(!tool_hint(&kit).contains("R2"), "{:?}", tool_hint(&kit));
    let shot = kit.screenshot();
    let [x0, y0, x1, y1] = OTHER_ONLY;
    assert_eq!(error_fraction(&kit, &shot, x0, y0, x1, y1), 0.0);
    assert_eq!(error_fraction(&kit, &shot, 21.5, 19.4, 24.5, 20.6), 0.0);

    // A result for an older cursor position is dropped: overlap, then clear again before the
    // first query has been collected.
    let snap = kit.shell().state.snapshot.clone().expect("snapshot");
    for x in [27.0, 22.0] {
        let input = Input::PointerMove { point: Point::mm(x, 20.0), modifiers: Modifiers::NONE };
        kit.shell_mut().state.editor.on_input(&input, &snap);
        if x == 27.0 {
            // Let the older query finish without collecting it.
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    wait_preview(&mut kit);
    assert_eq!(error_primitives(&kit), 0);
    assert!(!tool_hint(&kit).contains("R2"), "{:?}", tool_hint(&kit));
}

fn wait_job(kit: &mut UiTestKit) {
    let editor = &mut kit.shell_mut().state.editor;
    let deadline = Instant::now() + Duration::from_secs(30);
    while editor.has_pending_work() {
        editor.poll();
        assert!(Instant::now() < deadline, "move preview job did not finish");
        std::thread::yield_now();
    }
}

// req: REQ_BRD_202
#[test]
fn req_brd_202_latency_within_5_ms_on_largest_board() {
    let mut kit = common::start_with_corpus(
        "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb",
        UiTestKit::DEFAULT_SIZE,
    );
    kit.render_initial();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !kit.shell().state.handle.jobs().list().is_empty() {
        assert!(Instant::now() < deadline, "board load jobs did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
    let snap = kit.shell().state.snapshot.clone().expect("snapshot");
    let board = &snap.board;
    assert!(board.footprints.len() > 500, "the largest board has many footprints");

    // The footprint with the most pads and two small ones, each dragged onto its nearest
    // neighbour with a courtyard on the same side.
    let boxes: Vec<Rect> = board
        .footprints
        .iter()
        .map(ticad_drc::courtyard::courtyard_box)
        .collect();
    let mut with_courtyard: Vec<usize> =
        (0..boxes.len()).filter(|&i| !boxes[i].is_empty()).collect();
    with_courtyard.sort_by_key(|&i| (board.footprints[i].pads.len(), i));
    let subjects = [
        *with_courtyard.last().unwrap(),
        with_courtyard[with_courtyard.len() / 4],
        with_courtyard[with_courtyard.len() / 2],
    ];

    let mut times = Vec::new();
    let mut collided = 0;
    for i in subjects {
        let fp = &board.footprints[i];
        let near = with_courtyard
            .iter()
            .copied()
            .filter(|&j| j != i && board.footprints[j].layer == fp.layer)
            .min_by_key(|&j| {
                let d = board.footprints[j].pos - fp.pos;
                (d.x as i128).pow(2) + (d.y as i128).pow(2)
            })
            .expect("a neighbour");
        let towards = board.footprints[near].pos - fp.pos;

        let selection = Arc::new(Mutex::new(Selection::new()));
        selection.lock().unwrap().replace([fp.uuid.clone()]);
        let tool = MoveTool::new(selection, AppearanceHandle::default(), UnitsHandle::default());
        kit.shell_mut().state.editor.activate_tool(Box::new(tool), &snap);
        let down = Input::PointerDown {
            point: fp.pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        };
        kit.shell_mut().state.editor.on_input(&down, &snap);
        wait_job(&mut kit);

        for k in 1..=40i64 {
            let point = fp.pos + Point::new(towards.x * k / 40, towards.y * k / 40);
            let input = Input::PointerMove { point, modifiers: Modifiers::NONE };
            let t0 = Instant::now();
            kit.shell_mut().state.editor.on_input(&input, &snap);
            wait_job(&mut kit);
            times.push(t0.elapsed());
            if error_primitives(&kit) > 0 {
                collided += 1;
            }
        }
    }
    assert!(collided > 0, "the drags must cross courtyards");

    times.sort();
    let median = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    eprintln!("move collision latency: median {median:?}, p95 {p95:?}");
    // 5 ms from pointer move to highlight; unoptimised debug builds are allowed 4x.
    let budget = Duration::from_millis(if cfg!(debug_assertions) { 20 } else { 5 });
    assert!(median <= budget, "median latency {median:?} over {budget:?}");
}
