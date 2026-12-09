mod common;

use std::time::Duration;
use ticad_edit::view::ViewportSize;
use ticad_ui::panels::overview::{
    PANEL_ID, compute_image_rect, overview_view_for_board, view_rect_in_overview,
};
use ticad_ui::testkit::UiTestKit;

fn wait_for_overview_render(kit: &mut UiTestKit) {
    for _ in 0..40 {
        kit.step_frame();
        if kit.shell().state.snapshot.is_some() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    kit.settle();
}

fn overview_panel_rect(kit: &UiTestKit) -> egui::Rect {
    let regions = kit.regions();
    let canvas_rect = regions.canvas.expect("canvas rect present");
    let dock_rect = regions.dock_area.expect("dock_area rect present");
    let top = dock_rect.min.y + 28.0;
    let r = egui::Rect::from_min_max(
        egui::pos2(dock_rect.min.x, top),
        egui::pos2(canvas_rect.min.x - 1.0, canvas_rect.max.y),
    );
    assert!(
        r.width() > 20.0 && r.height() > 20.0,
        "unexpected overview panel rect {r:?}, regions={regions:?}"
    );
    r
}

fn overview_rects(kit: &UiTestKit) -> (egui::Rect, egui::Rect, egui::Rect) {
    let panel_rect = overview_panel_rect(kit);
    let state = &kit.shell().state;
    let snap = state.snapshot.as_ref().expect("board snapshot loaded");
    let ov = overview_view_for_board(&snap.board, &state.tokens);
    let img_rect = compute_image_rect(panel_rect, &ov, state.ui_tokens.space_s);
    let viewport = state
        .view_handle()
        .map(|vh| vh.context().0)
        .filter(|v| v.width > 0.0 && v.height > 0.0)
        .unwrap_or_else(|| {
            let c = kit.regions().canvas.unwrap();
            ViewportSize::new(c.width() as f64, c.height() as f64)
        });
    let view_rect = view_rect_in_overview(&state.editor.view, viewport, &ov, img_rect);
    (panel_rect, img_rect, view_rect)
}

fn color_dist(a: [u8; 4], b: egui::Color32) -> i32 {
    (a[0] as i32 - b.r() as i32).abs()
        + (a[1] as i32 - b.g() as i32).abs()
        + (a[2] as i32 - b.b() as i32).abs()
}

fn count_matching_pixels(
    shot: &ticad_ui::testkit::Screenshot,
    rect: egui::Rect,
    target: egui::Color32,
    max_dist: i32,
) -> usize {
    let x0 = (rect.min.x.max(0.0) as u32).min(shot.width);
    let y0 = (rect.min.y.max(0.0) as u32).min(shot.height);
    let x1 = (rect.max.x.ceil().max(0.0) as u32).min(shot.width);
    let y1 = (rect.max.y.ceil().max(0.0) as u32).min(shot.height);
    let mut count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if color_dist(shot.pixel(x, y), target) <= max_dist {
                count += 1;
            }
        }
    }
    count
}

fn drag_primary(kit: &mut UiTestKit, start: egui::Pos2, end: egui::Pos2) {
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

fn set_view(kit: &mut UiTestKit, view: ticad_edit::view::ViewState) {
    if let Some(vh) = kit.shell().state.view_handle() {
        vh.set_state(view);
    } else {
        kit.shell_mut().state.editor.view = view;
    }
    kit.settle();
}

// req: REQ_UI_035
#[test]
fn req_ui_035_overview_shows_board_and_view_rectangle() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait_for_overview_render(&mut kit);
    assert!(kit.shell().workspace.is_panel_visible(PANEL_ID));

    // Zoom in so the view rectangle is strictly inside the overview image.
    let mut v = kit.shell().state.editor.view.clone();
    v.nm_per_px *= 0.4;
    set_view(&mut kit, v);

    let (_panel_rect, img_rect, view_rect) = overview_rects(&kit);
    assert!(
        img_rect.width() > 40.0 && img_rect.height() > 40.0,
        "overview image rect too small: {img_rect:?}"
    );
    assert!(
        view_rect.width() > 10.0 && view_rect.height() > 10.0,
        "view rectangle too small: {view_rect:?}"
    );

    let shot = kit.screenshot();
    let bg = kit.shell().state.ui_tokens.bg_view;
    let accent = kit.shell().state.ui_tokens.accent;

    let non_bg = {
        let mut n = 0usize;
        for y in (img_rect.min.y as u32 + 2)..(img_rect.max.y as u32).saturating_sub(2) {
            for x in (img_rect.min.x as u32 + 2)..(img_rect.max.x as u32).saturating_sub(2) {
                if color_dist(shot.pixel(x, y), bg) > 25 {
                    n += 1;
                }
            }
        }
        n
    };
    assert!(
        non_bg > 50,
        "expected rendered board pixels in overview image, got {non_bg}"
    );

    // Check accent pixels along the view rectangle perimeter.
    let top_edge = egui::Rect::from_min_max(
        egui::pos2(view_rect.min.x, view_rect.min.y - 5.0),
        egui::pos2(view_rect.max.x, view_rect.min.y + 5.0),
    );
    let accent_count = count_matching_pixels(&shot, top_edge, accent, 80);
    assert!(
        accent_count > 5,
        "expected accent-coloured view rectangle top edge at {top_edge:?}, got {accent_count} pixels"
    );

    // Flip the view (mirrored = true) and shift center; rectangle must still follow accurately.
    let old_center = kit.shell().state.editor.view.center;
    let mut flipped = kit.shell().state.editor.view.clone();
    flipped.mirrored = true;
    flipped.center.x += 10_000_000; // +10 mm in board X
    set_view(&mut kit, flipped);

    let (_panel_rect2, _img_rect2, flipped_view_rect) = overview_rects(&kit);
    assert!(
        flipped_view_rect.center().x > view_rect.center().x + 2.0,
        "expected flipped view rectangle to move right on overview when board center X increases (old={:?}, new={:?}, old_center={old_center:?})",
        view_rect,
        flipped_view_rect
    );
    let flipped_shot = kit.screenshot();
    let flipped_top_edge = egui::Rect::from_min_max(
        egui::pos2(flipped_view_rect.min.x, flipped_view_rect.min.y - 5.0),
        egui::pos2(flipped_view_rect.max.x, flipped_view_rect.min.y + 5.0),
    );
    let flipped_accent = count_matching_pixels(&flipped_shot, flipped_top_edge, accent, 80);
    assert!(
        flipped_accent > 5,
        "expected accent-coloured flipped view rectangle top edge at {flipped_top_edge:?}, got {flipped_accent}"
    );
}

// req: REQ_UI_036
#[test]
fn req_ui_036_drag_rectangle_pans() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait_for_overview_render(&mut kit);

    // Zoom in so the view rectangle is small enough to drag inside the overview.
    let mut v = kit.shell().state.editor.view.clone();
    v.nm_per_px *= 0.35;
    set_view(&mut kit, v);

    let (_panel_rect, _img_rect, view_rect) = overview_rects(&kit);
    let before_center = kit.shell().state.editor.view.center;
    let before_scale = kit.shell().state.editor.view.nm_per_px;

    let start = view_rect.center();
    let end = egui::pos2(start.x + 24.0, start.y + 16.0);
    drag_primary(&mut kit, start, end);

    let after_center = kit.shell().state.editor.view.center;
    let after_scale = kit.shell().state.editor.view.nm_per_px;

    assert!(
        after_center.x > before_center.x && after_center.y > before_center.y,
        "expected dragging view rectangle (+24,+16) to pan center (+X,+Y): before={before_center:?}, after={after_center:?}"
    );
    assert!(
        (after_scale - before_scale).abs() < 1e-6,
        "panning via view rectangle drag must not change zoom scale: before={before_scale}, after={after_scale}"
    );

    // Clicking on the overview image outside the rectangle centres the view on that point.
    let (_panel_rect2, img_rect2, _view_rect2) = overview_rects(&kit);
    let click_target = egui::pos2(img_rect2.min.x + 12.0, img_rect2.min.y + 12.0);
    kit.click_pos(click_target);
    let clicked_center = kit.shell().state.editor.view.center;
    assert!(
        clicked_center.x < after_center.x && clicked_center.y < after_center.y,
        "expected clicking top-left of overview to centre view there: prev={after_center:?}, clicked={clicked_center:?}"
    );
}

// req: REQ_UI_037
#[test]
fn req_ui_037_resize_rectangle_zooms() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    wait_for_overview_render(&mut kit);

    // Start at a moderate zoom where all 4 corners of the view rectangle are inside img_rect.
    let mut v = kit.shell().state.editor.view.clone();
    v.nm_per_px *= 0.6;
    set_view(&mut kit, v);

    let (_panel_rect, _img_rect, view_rect) = overview_rects(&kit);
    let before_scale = kit.shell().state.editor.view.nm_per_px;

    // Drag bottom-right corner inward -> smaller view rect -> zoom in (smaller nm_per_px).
    let br = view_rect.right_bottom();
    let inward = egui::pos2(br.x - 18.0, br.y - 12.0);
    drag_primary(&mut kit, br, inward);

    let zoomed_in_scale = kit.shell().state.editor.view.nm_per_px;
    assert!(
        zoomed_in_scale < before_scale * 0.9,
        "expected dragging corner inward to zoom in (smaller nm_per_px): before={before_scale}, after={zoomed_in_scale}"
    );

    // Drag bottom-right corner outward -> larger view rect -> zoom out (larger nm_per_px).
    let (_panel_rect2, _img_rect2, view_rect2) = overview_rects(&kit);
    let br2 = view_rect2.right_bottom();
    let outward = egui::pos2(br2.x + 24.0, br2.y + 18.0);
    drag_primary(&mut kit, br2, outward);

    let zoomed_out_scale = kit.shell().state.editor.view.nm_per_px;
    assert!(
        zoomed_out_scale > zoomed_in_scale * 1.1,
        "expected dragging corner outward to zoom out (larger nm_per_px): before={zoomed_in_scale}, after={zoomed_out_scale}"
    );
}
