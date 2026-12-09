mod common;

use ticad_edit::origin::{PREF_READOUT_ORIGIN, PREF_Y_AXIS_DIRECTION, ReadoutOrigin, YAxisDirection};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_ui::overlays::rulers::{RULER_THICKNESS, compute_rulers};

fn run_tl(kit: &mut common::UiTestKit, line: &str) {
    let res = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl");
    assert!(!res.reply.is_error, "tl '{line}' failed: {}", res.reply.text);
    kit.settle();
}

fn canvas_rect(kit: &common::UiTestKit) -> egui::Rect {
    kit.shell()
        .regions
        .canvas
        .expect("canvas region should be recorded")
}

fn compute_for_kit(kit: &common::UiTestKit) -> ticad_ui::overlays::rulers::RulerLayout {
    let state = &kit.shell().state;
    let rect = canvas_rect(kit);
    let origins = state
        .snapshot
        .as_ref()
        .map(|s| s.board.origins)
        .unwrap_or_default();
    let unit = state.editor.display_unit();
    let readout_origin = state
        .prefs_handle()
        .map(ticad_edit::origin::readout_origin)
        .unwrap_or_default();
    let y_axis = state
        .prefs_handle()
        .map(ticad_edit::origin::y_axis_direction)
        .unwrap_or_default();
    let cursor = state.editor.cursor().map(|c| c.snapped).or(state.status.cursor);
    compute_rulers(
        rect,
        &state.editor.view,
        &origins,
        readout_origin,
        y_axis,
        unit,
        cursor,
    )
}

// req: REQ_UI_146
#[test]
fn req_ui_146_rulers_in_units_relative_to_origin() {
    let mut kit =
        common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    kit.settle();

    // Rulers are off by default.
    assert!(
        !kit.shell().state.rulers,
        "rulers should be off by default"
    );
    let initial_rect = canvas_rect(&kit);

    // Enable rulers via view.rulers on; canvas rect must NOT shrink (rulers do not count against
    // the canvas area rule).
    run_tl(&mut kit, "view.rulers on");
    assert!(kit.shell().state.rulers, "view.rulers on should enable rulers");
    let with_rulers_rect = canvas_rect(&kit);
    assert_eq!(
        initial_rect, with_rulers_rect,
        "rulers must overlay the canvas edge without shrinking canvas rect"
    );

    // 1. Default units (mm) and page origin (0, 0).
    let mm_layout = compute_for_kit(&kit);
    assert_eq!(mm_layout.unit_label, "mm");
    assert_eq!(mm_layout.top.rect.height(), RULER_THICKNESS);
    assert_eq!(mm_layout.leading.rect.width(), RULER_THICKNESS);
    assert!(
        !mm_layout.top.major_ticks.is_empty(),
        "top ruler should have major ticks"
    );
    assert!(
        !mm_layout.leading.major_ticks.is_empty(),
        "leading ruler should have major ticks"
    );
    // In unflipped view, top ruler tick values increase from left to right.
    let top_vals_mm: Vec<f64> = mm_layout.top.major_ticks.iter().map(|t| t.value).collect();
    assert!(
        top_vals_mm.windows(2).all(|w| w[1] > w[0]),
        "unflipped top ruler values should increase left-to-right: {top_vals_mm:?}"
    );

    // 2. Units change: switch to mil -> unit label and step/tick labels change.
    run_tl(&mut kit, "view.units mil");
    let mil_layout = compute_for_kit(&kit);
    assert_eq!(mil_layout.unit_label, "mil");
    assert_ne!(
        mm_layout.top.major_ticks.iter().map(|t| &t.label).collect::<Vec<_>>(),
        mil_layout.top.major_ticks.iter().map(|t| &t.label).collect::<Vec<_>>(),
        "ruler labels must change when units switch from mm to mil"
    );

    // Switch back to mm for origin/zoom/flip checks.
    run_tl(&mut kit, "view.units mm");

    // 3. Origin change: set grid origin to the view center and switch readout origin to grid.
    let center_pt = kit.shell().state.editor.view.center;
    let cx_mm = ticad_model::to_mm(center_pt.x);
    let cy_mm = ticad_model::to_mm(center_pt.y);
    run_tl(&mut kit, &format!("origin.set grid {cx_mm:.3} {cy_mm:.3}"));
    kit.shell()
        .state
        .prefs_handle()
        .expect("prefs handle")
        .set(
            PREF_READOUT_ORIGIN,
            ticad_edit::prefs::PrefValue::String(ReadoutOrigin::Grid.as_str().into()),
        )
        .expect("set readout_origin");
    kit.settle();

    let origin_layout = compute_for_kit(&kit);
    assert_ne!(
        mm_layout.top.major_ticks, origin_layout.top.major_ticks,
        "top ruler ticks must shift when active origin moves to view center"
    );
    // UIG-124: zero tick label includes a space before the unit.
    let zero_tick = origin_layout
        .top
        .major_ticks
        .iter()
        .find(|t| t.value == 0.0)
        .expect("zero tick should be visible at view center");
    assert_eq!(zero_tick.label, "0 mm");
    assert!(
        (zero_tick.pos_px - with_rulers_rect.center().x).abs() < 2.0,
        "zero tick {} should be at canvas center {}",
        zero_tick.pos_px,
        with_rulers_rect.center().x
    );

    // Also verify Y-axis up flips leading ruler values.
    kit.shell()
        .state
        .prefs_handle()
        .expect("prefs handle")
        .set(
            PREF_Y_AXIS_DIRECTION,
            ticad_edit::prefs::PrefValue::String(YAxisDirection::Up.as_str().into()),
        )
        .expect("set y_axis_direction");
    let y_up_layout = compute_for_kit(&kit);
    let y_down_vals: Vec<f64> = origin_layout.leading.major_ticks.iter().map(|t| t.value).collect();
    let y_up_vals: Vec<f64> = y_up_layout.leading.major_ticks.iter().map(|t| t.value).collect();
    assert!(
        y_down_vals.windows(2).all(|w| w[1] > w[0]),
        "Y-down leading ruler values should increase top-to-bottom: {y_down_vals:?}"
    );
    assert!(
        y_up_vals.windows(2).all(|w| w[1] < w[0]),
        "Y-up leading ruler values should decrease top-to-bottom: {y_up_vals:?}"
    );

    // 4. Zoom change: zoom in 400% -> nice_step becomes smaller.
    run_tl(&mut kit, "view.zoom 400%");
    let zoomed_layout = compute_for_kit(&kit);
    assert!(
        zoomed_layout.top.step_units < origin_layout.top.step_units,
        "zooming in must reduce ruler step: before={}, after={}",
        origin_layout.top.step_units,
        zoomed_layout.top.step_units
    );

    // 5. Flip change: view.flip mirrors the view -> top ruler values reverse direction.
    run_tl(&mut kit, "view.flip");
    let flipped_layout = compute_for_kit(&kit);
    let flipped_vals: Vec<f64> = flipped_layout
        .top
        .major_ticks
        .iter()
        .map(|t| t.value)
        .collect();
    assert!(
        flipped_vals.windows(2).all(|w| w[1] < w[0]),
        "flipped top ruler values should decrease left-to-right: {flipped_vals:?}"
    );

    // 6. Cursor tick: moving pointer over canvas sets cursor tick on both rulers.
    let probe = egui::pos2(with_rulers_rect.center().x + 40.0, with_rulers_rect.center().y - 30.0);
    kit.feed_event(egui::Event::PointerMoved(probe));
    kit.settle();
    let cursor_layout = compute_for_kit(&kit);
    let top_cursor = cursor_layout
        .top
        .cursor_px
        .expect("top ruler should show cursor tick");
    let leading_cursor = cursor_layout
        .leading
        .cursor_px
        .expect("leading ruler should show cursor tick");
    let cursor_pt = kit
        .shell()
        .state
        .editor
        .cursor()
        .expect("cursor should be active over canvas")
        .snapped;
    let viewport = ticad_edit::view::ViewportSize::new(
        with_rulers_rect.width() as f64,
        with_rulers_rect.height() as f64,
    );
    let expected_sp = kit
        .shell()
        .state
        .editor
        .view
        .board_to_screen(cursor_pt, viewport);
    let expected_x = with_rulers_rect.min.x + expected_sp.x as f32;
    let expected_y = with_rulers_rect.min.y + expected_sp.y as f32;
    assert!(
        (top_cursor - expected_x).abs() < 1.0,
        "top cursor tick {top_cursor} should align with snapped cursor x {expected_x}"
    );
    assert!(
        (leading_cursor - expected_y).abs() < 1.0,
        "leading cursor tick {leading_cursor} should align with snapped cursor y {expected_y}"
    );

    // 7. Toggle off and bare toggle.
    run_tl(&mut kit, "view.rulers off");
    assert!(!kit.shell().state.rulers, "view.rulers off should hide rulers");
    run_tl(&mut kit, "view.rulers");
    assert!(kit.shell().state.rulers, "bare view.rulers should toggle back on");
}

#[test]
fn ruler_ticks_use_1_2_5_nice_steps_and_ascii_formatting() {
    let rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
    let view = ticad_edit::view::ViewState {
        center: Point::ZERO,
        nm_per_px: 100_000.0, // 0.1 mm/px -> 80 mm across 800 px
        rotation_deg: 0.0,
        mirrored: false,
    };
    let origins = ticad_model::layerdefs::Origins::default();
    let layout = compute_rulers(
        rect,
        &view,
        &origins,
        ReadoutOrigin::Page,
        YAxisDirection::Down,
        LengthUnit::Mm,
        None,
    );
    // 1-2-5 step check: mantissa in {1, 2, 5}.
    let exp = layout.top.step_units.log10().floor();
    let mantissa = layout.top.step_units / 10f64.powf(exp);
    assert!(
        (mantissa - 1.0).abs() < 1e-6
            || (mantissa - 2.0).abs() < 1e-6
            || (mantissa - 5.0).abs() < 1e-6,
        "step {} should have 1-2-5 mantissa (got {mantissa})",
        layout.top.step_units
    );
    // UIG-125: ASCII minus sign and '.' decimal mark, no '-0'.
    for tick in &layout.top.major_ticks {
        assert!(!tick.label.contains('−'), "must use ASCII minus: {}", tick.label);
        assert!(!tick.label.starts_with("-0"), "must not format -0: {}", tick.label);
    }
}
