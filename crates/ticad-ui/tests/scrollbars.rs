mod common;

use ticad_ui::canvas::scrollbars::{ScrollbarLayout, SCROLLBAR_THICKNESS};

fn drag_primary(kit: &mut common::UiTestKit, start: egui::Pos2, end: egui::Pos2) {
    kit.feed_event(egui::Event::PointerMoved(start));
    kit.feed_event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    let steps = 4;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let pos = egui::pos2(
            start.x + (end.x - start.x) * t,
            start.y + (end.y - start.y) * t,
        );
        kit.feed_event(egui::Event::PointerMoved(pos));
    }
    kit.feed_event(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();
}

fn run_tl(kit: &mut common::UiTestKit, line: &str) {
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl");
    assert!(!res.reply.is_error, "tl '{line}' failed: {}", res.reply.text);
    kit.settle();
}

fn canvas_outer_rect(kit: &common::UiTestKit) -> egui::Rect {
    kit.shell()
        .regions
        .canvas
        .expect("canvas region should be recorded")
}

// req: REQ_UI_042
#[test]
fn req_ui_042_scrollbars_toggle() {
    let mut kit =
        common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    // Initially scrollbars are off and canvas occupies the full outer area.
    assert!(
        !kit.shell().state.scrollbars,
        "scrollbars should be off by default"
    );
    let initial_canvas = canvas_outer_rect(&kit);

    // Zoom in so the board is larger than the viewport and thumbs have room to drag.
    run_tl(&mut kit, "view.zoom 400%");

    // Turn scrollbars on via view.scrollbars on.
    run_tl(&mut kit, "view.scrollbars on");
    assert!(
        kit.shell().state.scrollbars,
        "view.scrollbars on should enable scrollbars"
    );

    let with_bars_canvas = canvas_outer_rect(&kit);
    assert!(
        (initial_canvas.width() - with_bars_canvas.width() - SCROLLBAR_THICKNESS).abs() < 1.5,
        "vertical scrollbar should reserve {SCROLLBAR_THICKNESS}px on the right edge"
    );
    assert!(
        (initial_canvas.height() - with_bars_canvas.height() - SCROLLBAR_THICKNESS).abs() < 1.5,
        "horizontal scrollbar should reserve {SCROLLBAR_THICKNESS}px on the bottom edge"
    );

    // UIG-013: canvas area must remain >= 60% of the window area with scrollbars on.
    let window_area = 1280.0 * 800.0;
    let canvas_area = with_bars_canvas.width() * with_bars_canvas.height();
    assert!(
        canvas_area / window_area >= 0.60,
        "UIG-013 violated with scrollbars on: canvas_area/window_area = {:.3}",
        canvas_area / window_area
    );

    // Compute scrollbar layout for the current view and verify both thumbs exist inside tracks.
    let snap = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot loaded")
        .clone();
    let outer_rect = egui::Rect::from_min_max(
        with_bars_canvas.min,
        egui::pos2(
            with_bars_canvas.max.x + SCROLLBAR_THICKNESS,
            with_bars_canvas.max.y + SCROLLBAR_THICKNESS,
        ),
    );
    let layout = ScrollbarLayout::compute(
        outer_rect,
        &kit.shell().state.editor.view,
        snap.board.bbox(),
    );
    assert!(layout.h_thumb.width() < layout.h_track.width());
    assert!(layout.v_thumb.height() < layout.v_track.height());

    // Drag the horizontal scrollbar thumb right and verify the view pans horizontally.
    let before_h = kit.shell().state.editor.view.center;
    let h_start = layout.h_thumb.center();
    let h_end = egui::pos2(h_start.x + 24.0, h_start.y);
    drag_primary(&mut kit, h_start, h_end);
    let after_h = kit.shell().state.editor.view.center;
    assert!(
        after_h.x > before_h.x,
        "dragging horizontal thumb right should pan view right (before={}, after={})",
        before_h.x,
        after_h.x
    );
    assert_eq!(
        after_h.y, before_h.y,
        "dragging horizontal thumb should not change vertical center"
    );

    // Recompute layout after horizontal pan, then drag vertical thumb down and verify vertical pan.
    let layout_v = ScrollbarLayout::compute(
        outer_rect,
        &kit.shell().state.editor.view,
        snap.board.bbox(),
    );
    let before_v = kit.shell().state.editor.view.center;
    let v_start = layout_v.v_thumb.center();
    let v_end = egui::pos2(v_start.x, v_start.y + 24.0);
    drag_primary(&mut kit, v_start, v_end);
    let after_v = kit.shell().state.editor.view.center;
    assert!(
        after_v.y > before_v.y,
        "dragging vertical thumb down should pan view down (before={}, after={})",
        before_v.y,
        after_v.y
    );
    assert_eq!(
        after_v.x, before_v.x,
        "dragging vertical thumb should not change horizontal center"
    );

    // Turn scrollbars off via view.scrollbars off and verify they hide.
    run_tl(&mut kit, "view.scrollbars off");
    assert!(
        !kit.shell().state.scrollbars,
        "view.scrollbars off should hide scrollbars"
    );
    let after_off_canvas = canvas_outer_rect(&kit);
    assert!(
        (after_off_canvas.width() - initial_canvas.width()).abs() < 1.5
            && (after_off_canvas.height() - initial_canvas.height()).abs() < 1.5,
        "canvas rect should return to full size when scrollbars are off"
    );
}
