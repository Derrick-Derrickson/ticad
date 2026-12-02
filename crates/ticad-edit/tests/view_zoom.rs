//! Acceptance tests for zoom commands, preset levels, and zoom settings (REQ_UI_022, REQ_UI_025, REQ_UI_033).

use ticad_edit::keymap::{Context, Key, KeyEvent, KeySequence, Keymap, Modifiers, Resolve};
use ticad_edit::prefs::{Prefs, Schema};
use ticad_edit::view::{MAX_NM_PER_PX, MIN_NM_PER_PX};
use ticad_edit::view_zoom::{
    PREF_ZOOM_ACCELERATION, PREF_ZOOM_REVERSE_SCROLL, PREF_ZOOM_SPEED, PRESET_ZOOM_LEVELS,
    ZoomSettings, level_to_nm_per_px, register_zoom_prefs, wheel_zoom, wheel_zoom_factor,
    zoom_percent,
};
use ticad_edit::{Registry, ScreenPoint, ViewState, ViewportSize};
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_model::Point;

fn test_registry() -> Registry {
    ticad_edit::commands::registry()
}

// req: REQ_UI_022
#[test]
fn req_ui_022_zoom_about_cursor_by_wheel_key_and_button() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let initial_rev = engine.s().ok().map(|s| s.board.footprints.len());

    let vp = ViewportSize::new(1280.0, 720.0);
    let cursor = ScreenPoint::new(340.0, 210.0);
    let initial_view = ViewState {
        center: Point::mm(50.0, 40.0),
        nm_per_px: 50_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let vh = reg.view();
    vh.set_state(initial_view.clone());
    vh.set_context(vp, Some(cursor));
    let anchor_board = initial_view.screen_to_board(cursor, vp);

    // 1. Mouse wheel route (zoom in and out about cursor).
    let settings = ZoomSettings::default();
    let wheel_in = wheel_zoom(&initial_view, 48.0, cursor, vp, settings);
    assert!(wheel_in.nm_per_px < initial_view.nm_per_px);
    assert_eq!(wheel_in.screen_to_board(cursor, vp), anchor_board);

    let wheel_out = wheel_zoom(&wheel_in, -48.0, cursor, vp, settings);
    assert!(wheel_out.nm_per_px > wheel_in.nm_per_px);
    assert_eq!(wheel_out.screen_to_board(cursor, vp), anchor_board);

    // 2. Keyboard shortcut route (Keymap resolves hotkey -> Registry executes command).
    let mut km = Keymap::new();
    km.bind(
        Context::Canvas,
        KeySequence::parse("+").unwrap(),
        "view.zoom_in",
    )
    .unwrap();
    km.bind(
        Context::Canvas,
        KeySequence::parse("-").unwrap(),
        "view.zoom_out",
    )
    .unwrap();

    let Resolve::Command(cmd_in) = km.resolve(KeyEvent::char('+'), Context::Canvas) else {
        panic!("expected + to resolve to view.zoom_in");
    };
    let reply = reg.invoke(&mut engine, cmd_in, Params::default());
    assert!(!reply.is_error, "zoom_in failed: {}", reply.text);
    let after_key_in = vh.state();
    assert!(after_key_in.nm_per_px < initial_view.nm_per_px);
    assert_eq!(after_key_in.screen_to_board(cursor, vp), anchor_board);

    let Resolve::Command(cmd_out) = km.resolve(KeyEvent::char('-'), Context::Canvas) else {
        panic!("expected - to resolve to view.zoom_out");
    };
    let reply = reg.invoke(&mut engine, cmd_out, Params::default());
    assert!(!reply.is_error, "zoom_out failed: {}", reply.text);
    let after_key_out = vh.state();
    assert_eq!(after_key_out.screen_to_board(cursor, vp), anchor_board);

    // 3. Toolbar button / command route:
    //    a) when cursor is over canvas, zooms about cursor;
    //    b) when cursor is off canvas (None), zooms about viewport centre.
    let reply = reg.invoke(&mut engine, "view.zoom_in", Params::default());
    assert!(!reply.is_error, "toolbar zoom_in failed: {}", reply.text);
    assert_eq!(vh.state().screen_to_board(cursor, vp), anchor_board);

    vh.set_context(vp, None);
    let before_center_zoom = vh.state();
    let center_board = before_center_zoom.screen_to_board(vp.center(), vp);
    let reply = reg.invoke(&mut engine, "view.zoom_in", Params::default());
    assert!(!reply.is_error);
    let after_center_zoom = vh.state();
    assert!(after_center_zoom.nm_per_px < before_center_zoom.nm_per_px);
    assert_eq!(
        after_center_zoom.screen_to_board(vp.center(), vp),
        center_board
    );

    // View changes must never reach the commit thread / engine state.
    assert_eq!(
        engine.s().ok().map(|s| s.board.footprints.len()),
        initial_rev
    );
    assert!(engine.session.is_none());

    // Zoom limits prevent overflow in nanometre maths even at extreme zoom in/out.
    vh.set_context(vp, Some(cursor));
    for _ in 0..200 {
        let r = reg.invoke(&mut engine, "view.zoom_in", Params::default());
        assert!(!r.is_error);
    }
    assert!(vh.state().nm_per_px >= MIN_NM_PER_PX);

    for _ in 0..400 {
        let r = reg.invoke(&mut engine, "view.zoom_out", Params::default());
        assert!(!r.is_error);
    }
    assert!(vh.state().nm_per_px <= MAX_NM_PER_PX);
}

// req: REQ_UI_025
#[test]
fn req_ui_025_preset_zoom_levels() {
    assert!(PRESET_ZOOM_LEVELS.len() >= 6);
    assert!(PRESET_ZOOM_LEVELS.contains(&100.0));
    assert!(PRESET_ZOOM_LEVELS.contains(&200.0));
    assert!(PRESET_ZOOM_LEVELS.contains(&400.0));

    let reg = test_registry();
    let mut engine = Engine::new();
    let vp = ViewportSize::new(1000.0, 800.0);
    let cursor = ScreenPoint::new(250.0, 180.0);
    let vh = reg.view();
    vh.set_state(ViewState {
        center: Point::mm(20.0, 15.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    });
    vh.set_context(vp, Some(cursor));
    let anchor_board = vh.state().screen_to_board(cursor, vp);

    // Select each preset level via `view.zoom LEVEL`.
    for &lvl in PRESET_ZOOM_LEVELS {
        let params = Params::new().text("level", &format!("{lvl}%"));
        let reply = reg.invoke(&mut engine, "view.zoom", params);
        assert!(!reply.is_error, "view.zoom {lvl}% failed: {}", reply.text);
        let st = vh.state();
        let expected_scale = level_to_nm_per_px(lvl).clamp(MIN_NM_PER_PX, MAX_NM_PER_PX);
        assert!(
            (st.nm_per_px - expected_scale).abs() < 1e-6,
            "level {lvl}%: expected {expected_scale}, got {}",
            st.nm_per_px
        );
        let pct = zoom_percent(&st);
        assert!((pct - lvl).abs() < 1e-3, "expected {lvl}%, got {pct}%");
    }

    // `1:1` alias resolves to 100% and keeps the cursor board point fixed.
    let params = Params::new().text("level", "1:1");
    let reply = reg.invoke(&mut engine, "view.zoom", params);
    assert!(!reply.is_error, "view.zoom 1:1 failed: {}", reply.text);
    assert!((zoom_percent(&vh.state()) - 100.0).abs() < 1e-3);
    assert_eq!(vh.state().screen_to_board(cursor, vp), anchor_board);

    // `view.zoom` parameter doc exposes the preset levels to users and agents.
    let zoom_spec = reg.get("view.zoom").expect("view.zoom registered");
    for &lvl in PRESET_ZOOM_LEVELS {
        let token = format!("{lvl:.0}%");
        assert!(
            zoom_spec.params[0].doc.contains(&token),
            "view.zoom param doc missing preset {token}: {}",
            zoom_spec.params[0].doc
        );
    }

    // Hotkey binding for preset zoom commands resolves and changes the zoom level to the next/prev preset.
    let next_spec = reg
        .get("view.zoom_preset_next")
        .expect("view.zoom_preset_next registered");
    let prev_spec = reg
        .get("view.zoom_preset_prev")
        .expect("view.zoom_preset_prev registered");
    assert!(!next_spec.bindings.is_empty());
    assert!(!prev_spec.bindings.is_empty());

    let mut km = Keymap::new();
    km.bind(
        Context::Canvas,
        KeySequence::parse(&next_spec.bindings[0]).unwrap(),
        &next_spec.id,
    )
    .unwrap();
    km.bind(
        Context::Canvas,
        KeySequence::parse(&prev_spec.bindings[0]).unwrap(),
        &prev_spec.id,
    )
    .unwrap();

    // Currently at 100%; pressing Ctrl+PageUp steps to the next preset (150%) about the cursor.
    let Resolve::Command(cmd_next) =
        km.resolve(KeyEvent::new(Key::PageUp, Modifiers::CTRL), Context::Canvas)
    else {
        panic!("expected Ctrl+PageUp to resolve to view.zoom_preset_next");
    };
    let reply = reg.invoke(&mut engine, cmd_next, Params::default());
    assert!(!reply.is_error, "zoom_preset_next failed: {}", reply.text);
    assert!((zoom_percent(&vh.state()) - 150.0).abs() < 1e-3);
    assert_eq!(vh.state().screen_to_board(cursor, vp), anchor_board);

    // Pressing Ctrl+PageDown steps back to 100% about the cursor.
    let Resolve::Command(cmd_prev) = km.resolve(
        KeyEvent::new(Key::PageDown, Modifiers::CTRL),
        Context::Canvas,
    ) else {
        panic!("expected Ctrl+PageDown to resolve to view.zoom_preset_prev");
    };
    let reply = reg.invoke(&mut engine, cmd_prev, Params::default());
    assert!(!reply.is_error, "zoom_preset_prev failed: {}", reply.text);
    assert!((zoom_percent(&vh.state()) - 100.0).abs() < 1e-3);
    assert_eq!(vh.state().screen_to_board(cursor, vp), anchor_board);

    // Invalid levels return an error without mutating the view.
    let before_err = vh.state();
    for bad in ["0", "-25%", "abc", ""] {
        let p = Params::new().text("level", bad);
        let reply = reg.invoke(&mut engine, "view.zoom", p);
        assert!(reply.is_error, "expected error for level '{bad}'");
        assert_eq!(vh.state(), before_err);
    }
}

// req: REQ_UI_033
#[test]
fn req_ui_033_zoom_speed_acceleration_and_direction() {
    let reg = test_registry();
    let prefs_handle = reg.prefs();

    // Settings are registered in the preference schema with titles, descriptions, and defaults.
    let mut direct_prefs = Prefs::new(Schema::new());
    direct_prefs.register_schema(register_zoom_prefs);
    for path in [
        PREF_ZOOM_SPEED,
        PREF_ZOOM_ACCELERATION,
        PREF_ZOOM_REVERSE_SCROLL,
    ] {
        let def = direct_prefs
            .schema()
            .get(path)
            .unwrap_or_else(|| panic!("missing setting {path}"));
        assert!(!def.title.is_empty());
        assert!(!def.description.is_empty());
        assert!(!def.page.is_empty());
        assert!(prefs_handle.get(path).is_some());
    }

    let mut engine = Engine::new();

    // Default settings: positive scroll_y zooms in (factor > 1.0).
    let base_settings = ZoomSettings::from_prefs(&prefs_handle);
    let base_factor = wheel_zoom_factor(48.0, base_settings);
    assert!(base_factor > 1.0);

    // Higher zoom speed increases the zoom factor for the same wheel delta.
    let p = Params::new()
        .text("path", PREF_ZOOM_SPEED)
        .text("value", "2.5");
    assert!(!reg.invoke(&mut engine, "prefs.set", p).is_error);
    let fast_settings = ZoomSettings::from_prefs(&prefs_handle);
    let fast_factor = wheel_zoom_factor(48.0, fast_settings);
    assert!(fast_factor > base_factor);

    // Zoom acceleration increases the factor further on multi-line / fast wheel deltas.
    let p = Params::new()
        .text("path", PREF_ZOOM_ACCELERATION)
        .text("value", "true");
    assert!(!reg.invoke(&mut engine, "prefs.set", p).is_error);
    let accel_settings = ZoomSettings::from_prefs(&prefs_handle);
    let accel_factor = wheel_zoom_factor(48.0, accel_settings);
    assert!(accel_factor > fast_factor);

    // Reversing scroll direction flips zoom-in to zoom-out for the same positive wheel delta.
    let p = Params::new()
        .text("path", PREF_ZOOM_REVERSE_SCROLL)
        .text("value", "true");
    assert!(!reg.invoke(&mut engine, "prefs.set", p).is_error);
    let rev_settings = ZoomSettings::from_prefs(&prefs_handle);
    let rev_factor = wheel_zoom_factor(48.0, rev_settings);
    assert!(rev_factor < 1.0);
    assert!((rev_factor * accel_factor - 1.0).abs() < 1e-9);
}
