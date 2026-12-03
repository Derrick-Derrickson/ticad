//! Acceptance tests for view history (`view.back`, `view.forward`) and named views
//! (`view.save`, `view.restore`, `view.delete`) (REQ_UI_026, REQ_UI_038, ARCH_UI_005).

use std::time::{Duration, Instant};
use ticad_edit::view_history::{
    DEFAULT_MAX_HISTORY, DEFAULT_SETTLE_DELAY, NamedViews, ViewHistory,
};
use ticad_edit::view_zoom::wheel_zoom;
use ticad_edit::{Registry, ScreenPoint, ViewState, ViewportSize};
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_model::Point;

fn test_registry() -> Registry {
    ticad_edit::commands::registry()
}

fn name_params(name: &str) -> Params {
    Params::new().text("name", name)
}

// req: REQ_UI_026
#[test]
fn req_ui_026_view_history_back_and_forward() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let vp = ViewportSize::new(1280.0, 720.0);
    let cursor = ScreenPoint::new(640.0, 360.0);

    let v0 = ViewState {
        center: Point::mm(50.0, 40.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let vh = reg.view();
    vh.set_state(v0.clone());
    vh.set_context(vp, Some(cursor));

    // At the start, there is no back or forward history.
    assert!(!vh.can_back());
    assert!(!vh.can_forward());
    assert!(reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert!(reg.invoke(&mut engine, "view.forward", Params::default()).is_error);

    // Step 1: discrete zoom_in creates a history entry.
    let r = reg.invoke(&mut engine, "view.zoom_in", Params::default());
    assert!(!r.is_error, "zoom_in failed: {}", r.text);
    let v1 = vh.state();
    assert_ne!(v1, v0);
    assert!(vh.can_back());
    assert!(!vh.can_forward());

    // Step 2: another zoom_in creates a second history entry.
    let r = reg.invoke(&mut engine, "view.zoom_in", Params::default());
    assert!(!r.is_error, "zoom_in 2 failed: {}", r.text);
    let v2 = vh.state();
    assert_ne!(v2, v1);

    // Step back twice: v2 -> v1 -> v0.
    let r = reg.invoke(&mut engine, "view.back", Params::default());
    assert!(!r.is_error, "view.back 1 failed: {}", r.text);
    assert_eq!(vh.state(), v1);
    assert!(vh.can_back());
    assert!(vh.can_forward());

    let r = reg.invoke(&mut engine, "view.back", Params::default());
    assert!(!r.is_error, "view.back 2 failed: {}", r.text);
    assert_eq!(vh.state(), v0);
    assert!(!vh.can_back());
    assert!(vh.can_forward());

    // Further back fails without changing state.
    assert!(reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v0);

    // Step forward twice: v0 -> v1 -> v2.
    let r = reg.invoke(&mut engine, "view.forward", Params::default());
    assert!(!r.is_error, "view.forward 1 failed: {}", r.text);
    assert_eq!(vh.state(), v1);

    let r = reg.invoke(&mut engine, "view.forward", Params::default());
    assert!(!r.is_error, "view.forward 2 failed: {}", r.text);
    assert_eq!(vh.state(), v2);
    assert!(!vh.can_forward());

    // Further forward fails without changing state.
    assert!(reg.invoke(&mut engine, "view.forward", Params::default()).is_error);
    assert_eq!(vh.state(), v2);

    // Branching: go back to v1, then zoom_out -> truncates v2 from forward history.
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v1);
    assert!(!reg.invoke(&mut engine, "view.zoom_out", Params::default()).is_error);
    let v3 = vh.state();
    assert!(!vh.can_forward());
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v1);
    assert!(!reg.invoke(&mut engine, "view.forward", Params::default()).is_error);
    assert_eq!(vh.state(), v3);

    // View history commands never touch the engine commit thread.
    assert!(engine.session.is_none());
}

// req: REQ_UI_038
#[test]
fn req_ui_038_named_views_save_and_restore() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let vh = reg.view();

    let saved_view = ViewState {
        center: Point::mm(123.456, 78.901),
        nm_per_px: 12_345.678,
        rotation_deg: 90.0,
        mirrored: true,
    };
    let other_view = ViewState {
        center: Point::mm(10.0, 20.0),
        nm_per_px: 250_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    // Save a named view.
    vh.set_state(saved_view.clone());
    let r = reg.invoke(&mut engine, "view.save", name_params("u1_pin1"));
    assert!(!r.is_error, "view.save failed: {}", r.text);
    assert_eq!(vh.named_view("u1_pin1"), Some(saved_view.clone()));

    // Move elsewhere and verify restoring returns location, zoom, rotation, and mirror exactly.
    vh.set_state(other_view.clone());
    assert_eq!(vh.state(), other_view);

    let r = reg.invoke(&mut engine, "view.restore", name_params("u1_pin1"));
    assert!(!r.is_error, "view.restore failed: {}", r.text);
    assert_eq!(vh.state(), saved_view);

    // Restoring a named view also pushes to view history so view.back returns to other_view.
    let r = reg.invoke(&mut engine, "view.back", Params::default());
    assert!(!r.is_error, "view.back after restore failed: {}", r.text);
    assert_eq!(vh.state(), other_view);

    // Delete the named view; subsequent restore or delete fails cleanly.
    let r = reg.invoke(&mut engine, "view.delete", name_params("u1_pin1"));
    assert!(!r.is_error, "view.delete failed: {}", r.text);
    assert_eq!(vh.named_view("u1_pin1"), None);
    assert!(reg.invoke(&mut engine, "view.restore", name_params("u1_pin1")).is_error);
    assert!(reg.invoke(&mut engine, "view.delete", name_params("u1_pin1")).is_error);

    // Empty name is rejected.
    assert!(reg.invoke(&mut engine, "view.save", name_params("   ")).is_error);

    // Named view commands never touch the engine commit thread.
    assert!(engine.session.is_none());
}

#[test]
fn continuous_wheel_zoom_makes_one_history_entry() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let vp = ViewportSize::new(1280.0, 720.0);
    let cursor = ScreenPoint::new(400.0, 300.0);

    let v0 = ViewState {
        center: Point::mm(50.0, 50.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let vh = reg.view();
    vh.set_state(v0.clone());

    let t0 = Instant::now();
    let mut current = v0.clone();
    // Simulate 10 rapid mouse-wheel notches (16 ms apart, well within settle delay).
    for i in 1..=10 {
        current = wheel_zoom(&current, 24.0, cursor, vp, Default::default());
        vh.record_continuous(current.clone(), t0 + Duration::from_millis(i * 16));
    }

    // Before settling, only the initial anchor v0 is committed, with a pending gesture.
    assert_eq!(vh.history_len(), 1);
    // Not yet idle before settle delay elapses.
    assert!(!vh.settle_history_if_idle(t0 + Duration::from_millis(160 + 50)));

    // After settle delay elapses, the entire wheel zoom commits as ONE entry (v0 -> current).
    assert!(vh.settle_history_if_idle(t0 + Duration::from_millis(160) + DEFAULT_SETTLE_DELAY));
    assert_eq!(vh.history_len(), 2);

    // One view.back returns straight to v0 (not to notch 9).
    let r = reg.invoke(&mut engine, "view.back", Params::default());
    assert!(!r.is_error);
    assert_eq!(vh.state(), v0);

    // One view.forward returns to the final zoomed state.
    let r = reg.invoke(&mut engine, "view.forward", Params::default());
    assert!(!r.is_error);
    assert_eq!(vh.state(), current);
}

#[test]
fn continuous_pan_settles_on_explicit_settle_or_back() {
    let mut history = ViewHistory::new(DEFAULT_MAX_HISTORY);
    let v0 = ViewState::default();
    let t0 = Instant::now();

    history.seed(v0.clone());
    let mut pan_view = v0.clone();
    for i in 1..=5 {
        pan_view = pan_view.pan_board(Point::mm(5.0, 2.0));
        history.record_continuous(pan_view.clone(), t0 + Duration::from_millis(i * 10));
    }
    assert_eq!(history.len(), 1);

    // Calling back() before the timeout settles the pending pan first, then steps back to v0.
    let prev = history.back().expect("back should return v0");
    assert_eq!(prev, v0);
    assert_eq!(history.len(), 2);
    assert_eq!(history.forward().expect("forward should return final pan"), pan_view);
}

#[test]
fn history_is_bounded_and_evicts_oldest() {
    let mut history = ViewHistory::new(4);
    let mut views = Vec::new();
    for i in 0..7 {
        let v = ViewState {
            center: Point::mm(i as f64 * 10.0, 0.0),
            ..ViewState::default()
        };
        history.push_settled(v.clone());
        views.push(v);
    }

    assert_eq!(history.len(), 4);
    // Stepping back 3 times reaches views[3] (oldest retained), and a 4th back fails.
    assert_eq!(history.back().unwrap(), views[5]);
    assert_eq!(history.back().unwrap(), views[4]);
    assert_eq!(history.back().unwrap(), views[3]);
    assert!(history.back().is_err());
}

#[test]
fn named_views_overwrite_and_list_deterministically() {
    let mut nv = NamedViews::new();
    let v1 = ViewState {
        center: Point::mm(1.0, 2.0),
        nm_per_px: 50_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };
    let v2 = ViewState {
        center: Point::mm(3.0, 4.0),
        nm_per_px: 25_000.0,
        rotation_deg: 180.0,
        mirrored: true,
    };

    nv.save("zeta", v1.clone()).unwrap();
    nv.save("alpha", v2.clone()).unwrap();
    assert_eq!(nv.names(), vec!["alpha", "zeta"]);

    // Overwrite "alpha" with v1.
    nv.save("alpha", v1.clone()).unwrap();
    assert_eq!(nv.restore("alpha").unwrap(), v1);
    assert_eq!(nv.len(), 2);
}

#[test]
fn continuous_gesture_after_set_state_preserves_pre_gesture_view_and_set_state_settles_pending() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let vh = reg.view();

    let v0 = ViewState {
        center: Point::mm(10.0, 10.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };
    let v1 = ViewState {
        center: Point::mm(20.0, 20.0),
        ..v0.clone()
    };
    let v2 = ViewState {
        center: Point::mm(30.0, 30.0),
        ..v0.clone()
    };
    let v3 = ViewState {
        center: Point::mm(40.0, 40.0),
        ..v0.clone()
    };

    // Seed non-empty history: [v0, v1].
    vh.set_state(v0.clone());
    vh.record_settled(v1.clone());
    assert_eq!(vh.history_len(), 2);

    // Move view via set_state (as the UI does for non-history updates) to v2.
    vh.set_state(v2.clone());

    // Start a continuous gesture -> v2 must be preserved before v3.
    let t0 = Instant::now();
    vh.record_continuous(v3.clone(), t0);
    assert!(vh.settle_history());
    assert_eq!(vh.history_len(), 4);

    // view.back must return v2 (not skip it to v1), then v1, then v0.
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v2);
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v1);
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v0);

    // Start a continuous gesture and call set_state before settling: set_state must settle it.
    let v4 = ViewState {
        center: Point::mm(50.0, 50.0),
        ..v0.clone()
    };
    let v5 = ViewState {
        center: Point::mm(60.0, 60.0),
        ..v0.clone()
    };
    vh.record_continuous(v4.clone(), t0 + Duration::from_millis(10));
    vh.set_state(v5.clone());
    assert_eq!(vh.history_len(), 2);
    assert!(!reg.invoke(&mut engine, "view.back", Params::default()).is_error);
    assert_eq!(vh.state(), v0);
    assert!(!reg.invoke(&mut engine, "view.forward", Params::default()).is_error);
    assert_eq!(vh.state(), v4);
}
