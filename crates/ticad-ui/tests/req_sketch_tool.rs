//! Sketch routing on the canvas (T3.072, REQ_RTE_031).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ticad_edit::view::ViewportSize;
use ticad_engine::command::Params;
use ticad_model::units::Point;
use ticad_ui::testkit::UiTestKit;

/// Pads of GND at (10, 12), (20, 12) and (7, 8) mm.
const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 5 5) (end 25 25) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge"))
  (footprint "Lib:P" (layer "F.Cu") (uuid "fp-a") (at 10 12)
    (property "Reference" "A1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-a")))
  (footprint "Lib:P" (layer "F.Cu") (uuid "fp-b") (at 20 12)
    (property "Reference" "B1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-b")))
  (footprint "Lib:P" (layer "F.Cu") (uuid "fp-c") (at 7 8)
    (property "Reference" "C1" (at 0 -2) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-c")))
)
"#;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn screen(kit: &UiTestKit, x: f64, y: f64) -> egui::Pos2 {
    let canvas = kit.regions().canvas.expect("canvas region");
    let viewport = ViewportSize::new(canvas.width() as f64, canvas.height() as f64);
    let p = kit.shell().state.editor.view.board_to_screen(Point::mm(x, y), viewport);
    let pos = egui::pos2(canvas.min.x + p.x as f32, canvas.min.y + p.y as f32);
    assert!(canvas.contains(pos), "({x}, {y}) is off the canvas");
    pos
}

fn button(kit: &mut UiTestKit, pos: egui::Pos2, pressed: bool) {
    kit.feed_event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
}

// req: REQ_RTE_031
#[test]
fn req_rte_031_user_sketches_a_route_on_the_canvas() {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_sketch_tool_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut kit = UiTestKit::new(Some(&path), [1280, 800]).expect("headless UiTestKit opens board");
    kit.render_initial();

    // The command from the menu or palette, with no parameters, takes the sketch from the canvas.
    kit.shell_mut().state.send_command("route.sketch", Params::new());
    kit.settle();
    assert_eq!(kit.shell().state.editor.active_tool_id(), Some("sketch_route"));

    // Drag from A1 to B1 by way of (15, 18). C1, on the same net, is nearer to A1 than B1 is.
    let from = screen(&kit, 10.0, 12.0);
    kit.feed_event(egui::Event::PointerMoved(from));
    button(&mut kit, from, true);
    for (x, y) in [(11.0, 15.0), (12.0, 18.0), (15.0, 18.0), (18.0, 18.0), (19.0, 15.0)] {
        let pos = screen(&kit, x, y);
        kit.feed_event(egui::Event::PointerMoved(pos));
    }
    let to = screen(&kit, 20.0, 12.0);
    kit.feed_event(egui::Event::PointerMoved(to));
    button(&mut kit, to, false);

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        kit.shell_mut().state.poll_changes();
        kit.settle();
        if kit.shell().state.snapshot.as_ref().is_some_and(|s| !s.board.tracks.is_empty()) {
            break;
        }
        assert!(Instant::now() < deadline, "the sketch routed nothing: {:?}", kit.shell().state.log);
        std::thread::sleep(Duration::from_millis(5));
    }
    let board = &kit.shell().state.snapshot.as_ref().unwrap().board;
    // Only the sketched connection is routed: C1 is still to do.
    let left = ticad_conn::ratsnest(board);
    let [line] = left.as_slice() else { panic!("one connection left, got {left:?}") };
    assert!([line.a, line.b].contains(&Point::mm(7.0, 8.0)), "A1 and B1 are not joined: {line:?}");
    let highest = board.tracks.iter().map(|t| t.endpoints().0.y.min(t.endpoints().1.y)).min().unwrap();
    assert!(highest > 11_000_000, "copper went towards C1: {highest}");
    let lowest = board.tracks.iter().map(|t| t.endpoints().0.y.max(t.endpoints().1.y)).max().unwrap();
    assert!(lowest > 15_500_000, "the track did not follow the sketch: {lowest}");
}
