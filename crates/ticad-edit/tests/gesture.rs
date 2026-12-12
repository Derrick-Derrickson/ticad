//! Mouse stroke gesture recognition, keymap binding, and preference tests
//! (T2.140, REQ_UI_208, ARCH_UI_004, UIG-003, UIG-088, UIG-115).

use ticad_edit::commands::registry;
use ticad_edit::gesture::{
    finish_and_resolve, recognise_points, GestureButton, GestureOutcome, GestureSettings,
    StrokeConfig, StrokeDirection, StrokePattern, StrokeRecorder, PREF_GESTURE_BUTTON,
    PREF_GESTURE_ENABLED,
};
use ticad_edit::keymap::{Context, Keymap};
use ticad_edit::prefs::{PrefValue, Prefs};
use ticad_edit::tool::MouseButton;
use ticad_edit::units::UnitsHandle;
use ticad_edit::view::ScreenPoint;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::Engine;
use ticad_model::numeric::LengthUnit;

fn synth_line_with_jitter(
    start: (f64, f64),
    end: (f64, f64),
    steps: usize,
    perp_amp: f64,
) -> Vec<ScreenPoint> {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len = dx.hypot(dy).max(1.0);
    let nx = -dy / len;
    let ny = dx / len;
    (0..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            // Deterministic pseudo-jitter along the normal, zero at endpoints.
            let env = (t * std::f64::consts::PI).sin();
            let jitter = perp_amp * env * ((i as f64 * 1.7).sin());
            ScreenPoint::new(start.0 + dx * t + nx * jitter, start.1 + dy * t + ny * jitter)
        })
        .collect()
}

fn synth_z_stroke(jitter: f64) -> Vec<ScreenPoint> {
    let mut pts = synth_line_with_jitter((100.0, 100.0), (220.0, 100.0), 12, jitter);
    pts.extend(synth_line_with_jitter((220.0, 100.0), (100.0, 220.0), 14, jitter).into_iter().skip(1));
    pts.extend(synth_line_with_jitter((100.0, 220.0), (220.0, 220.0), 12, jitter).into_iter().skip(1));
    pts
}

// req: REQ_UI_208
#[test]
fn req_ui_208_stroke_gesture_runs_mapped_command() {
    let reg = registry();
    let units: UnitsHandle = reg.units();
    let initial_units = units.get();

    // Bind a "Z" stroke (E-SW-E) in Canvas context to view.toggle_units.
    let z_pattern = StrokePattern::parse("E-SW-E").expect("parse Z pattern");
    {
        let km_handle = reg.keymap();
        let mut km = km_handle.lock();
        km.bind_gesture(Context::Canvas, z_pattern.clone(), "view.toggle_units")
            .expect("bind gesture");
    }

    // Feed a synthetic "Z" stroke with hand jitter into StrokeRecorder.
    let mut recorder = StrokeRecorder::new();
    let pts = synth_z_stroke(3.5);
    recorder.begin(MouseButton::Right, pts[0]);
    for p in &pts[1..] {
        recorder.push(*p);
    }
    assert!(recorder.is_active());
    assert_eq!(recorder.current_pattern(), Some(z_pattern.clone()));

    let outcome = {
        let km_handle = reg.keymap();
        let km = km_handle.lock();
        finish_and_resolve(&mut recorder, &km, Context::Canvas)
    };
    assert!(!recorder.is_active());
    assert_eq!(
        outcome,
        GestureOutcome::Matched {
            pattern: z_pattern,
            command: "view.toggle_units".into(),
        }
    );

    // Execute the resolved command through the engine/registry and verify effect.
    let mut engine = Engine::new();
    if let GestureOutcome::Matched { command, .. } = outcome {
        let spec = reg.get(&command).expect("command registered");
        let reply = reg.dispatch(&mut engine, &spec.id, Params::new());
        assert!(!reply.is_error, "command failed: {}", reply.text);
    }
    assert_ne!(units.get(), initial_units, "mapped command must run");
    assert_eq!(units.get().unit, LengthUnit::Mil);

    // Unknown stroke does nothing and reports the unknown pattern.
    let mut unknown_rec = StrokeRecorder::new();
    let l_pts = {
        let mut p = synth_line_with_jitter((50.0, 50.0), (50.0, 170.0), 10, 2.5);
        p.extend(synth_line_with_jitter((50.0, 170.0), (170.0, 170.0), 10, 2.5).into_iter().skip(1));
        p
    };
    unknown_rec.begin(MouseButton::Right, l_pts[0]);
    for p in &l_pts[1..] {
        unknown_rec.push(*p);
    }
    let unknown_outcome = {
        let km_handle = reg.keymap();
        let km = km_handle.lock();
        finish_and_resolve(&mut unknown_rec, &km, Context::Canvas)
    };
    assert_eq!(
        unknown_outcome,
        GestureOutcome::Unknown {
            pattern: StrokePattern::parse("S-E").unwrap()
        }
    );
    // Board/units state unchanged on unknown stroke.
    assert_eq!(units.get().unit, LengthUnit::Mil);
}

#[test]
fn stroke_directions_cover_all_eight_sectors() {
    let cases = [
        ((0.0, -50.0), StrokeDirection::N),
        ((50.0, -50.0), StrokeDirection::NE),
        ((50.0, 0.0), StrokeDirection::E),
        ((50.0, 50.0), StrokeDirection::SE),
        ((0.0, 50.0), StrokeDirection::S),
        ((-50.0, 50.0), StrokeDirection::SW),
        ((-50.0, 0.0), StrokeDirection::W),
        ((-50.0, -50.0), StrokeDirection::NW),
    ];
    for ((dx, dy), expected) in cases {
        let pts = vec![ScreenPoint::new(100.0, 100.0), ScreenPoint::new(100.0 + dx, 100.0 + dy)];
        let pat = recognise_points(&pts, &StrokeConfig::default()).expect("recognise direction");
        assert_eq!(pat.directions(), &[expected], "delta ({dx}, {dy})");
    }
}

#[test]
fn short_click_is_not_a_stroke() {
    let mut rec = StrokeRecorder::new();
    rec.begin(MouseButton::Right, ScreenPoint::new(100.0, 100.0));
    rec.push(ScreenPoint::new(104.0, 103.0));
    let km = Keymap::new();
    assert_eq!(
        finish_and_resolve(&mut rec, &km, Context::Canvas),
        GestureOutcome::TooShort
    );
}

#[test]
fn keymap_gesture_text_round_trip_and_unbind() {
    let mut km = Keymap::new();
    let pat = StrokePattern::parse("E-SW-E").unwrap();
    km.bind_gesture(Context::Canvas, pat.clone(), "view.zoom_fit_board")
        .unwrap();
    assert_eq!(
        km.resolve_gesture(&pat, Context::Canvas),
        Some("view.zoom_fit_board")
    );
    assert_eq!(km.resolve_gesture(&pat, Context::Panel), None);

    let text = km.to_text();
    let reloaded = Keymap::from_text(&text).expect("reload keymap");
    assert_eq!(
        reloaded.resolve_gesture(&pat, Context::Canvas),
        Some("view.zoom_fit_board")
    );

    let mut km2 = reloaded;
    assert!(km2.unbind_gesture(Context::Canvas, pat.clone()));
    assert_eq!(km2.resolve_gesture(&pat, Context::Canvas), None);
}

#[test]
fn gesture_button_preference_configures_button_and_enabled() {
    let reg = registry();
    let prefs_handle = reg.prefs();
    let defaults = GestureSettings::from_prefs(&prefs_handle);
    assert!(defaults.enabled);
    assert_eq!(defaults.button, GestureButton::Right);

    let mut schema = ticad_edit::prefs::Schema::new();
    ticad_edit::gesture::register_gesture_prefs(&mut schema);
    let mut p = Prefs::new(schema);
    p.set(PREF_GESTURE_BUTTON, PrefValue::String("middle".into()))
        .unwrap();
    p.set(PREF_GESTURE_ENABLED, PrefValue::Bool(false)).unwrap();
    let handle = ticad_edit::prefs::PrefsHandle::new(p);
    let loaded = GestureSettings::from_prefs(&handle);
    assert!(!loaded.enabled);
    assert_eq!(loaded.button, GestureButton::Middle);
    assert!(loaded.button.matches(MouseButton::Middle));
    assert!(!loaded.button.matches(MouseButton::Right));
}
