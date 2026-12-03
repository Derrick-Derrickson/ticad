//! Acceptance tests for drag panning, hotkey panning, and modified-wheel panning
//! (REQ_UI_027, REQ_UI_028, REQ_UI_029).

use ticad_edit::keymap::{
    Context, Key, KeyEvent, KeySequence, Keymap, Modifiers as KeyModifiers, Resolve,
};
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::tool::{Modifiers, MouseButton};
use ticad_edit::view_pan::{
    MousePanMap, PREF_PAN_DRAG_BUTTON, PREF_PAN_STEP_FRACTION, PREF_WHEEL_PAN_HORIZONTAL_MODIFIER,
    PREF_WHEEL_PAN_REVERSE, PREF_WHEEL_PAN_VERTICAL_MODIFIER, PanDragButton, WheelAction,
    WheelPanDirection, register_pan_prefs,
};
use ticad_edit::{Registry, ScreenPoint, ViewState, ViewportSize};
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_model::Point;

fn test_registry() -> Registry {
    ticad_edit::commands::registry()
}

fn pan_prefs() -> PrefsHandle {
    let mut schema = Schema::new();
    register_pan_prefs(&mut schema);
    PrefsHandle::new(Prefs::new(schema))
}

// req: REQ_UI_027
#[test]
fn req_ui_027_pan_with_assigned_mouse_button() {
    let prefs = pan_prefs();
    let base_view = ViewState {
        center: Point::mm(50.0, 40.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };
    let drag_delta = ScreenPoint::new(25.0, -15.0);
    let expected = base_view.pan_screen(drag_delta);

    // Default mouse map uses Middle button drag (UIG-084, UIG-088: no Alt+drag default).
    let default_map = MousePanMap::from_prefs(&prefs);
    assert_eq!(default_map.drag_button, PanDragButton::Middle);
    assert_eq!(
        default_map.drag_pan(&base_view, MouseButton::Middle, drag_delta),
        Some(expected.clone())
    );
    assert_eq!(
        default_map.drag_pan(&base_view, MouseButton::Left, drag_delta),
        None
    );
    assert_eq!(
        default_map.drag_pan(&base_view, MouseButton::Right, drag_delta),
        None
    );

    // Each assignable button (Middle, Right, Left) pans when assigned, and other buttons do not.
    for (pref_str, expected_btn, other_btns) in [
        (
            "middle",
            MouseButton::Middle,
            [MouseButton::Left, MouseButton::Right],
        ),
        (
            "right",
            MouseButton::Right,
            [MouseButton::Left, MouseButton::Middle],
        ),
        (
            "left",
            MouseButton::Left,
            [MouseButton::Middle, MouseButton::Right],
        ),
    ] {
        prefs
            .set(PREF_PAN_DRAG_BUTTON, PrefValue::String(pref_str.into()))
            .expect("set drag button pref");
        let map = MousePanMap::from_prefs(&prefs);
        assert_eq!(
            map.drag_pan(&base_view, expected_btn, drag_delta),
            Some(expected.clone()),
            "assigned button '{pref_str}' should pan"
        );
        for other in other_btns {
            assert_eq!(
                map.drag_pan(&base_view, other, drag_delta),
                None,
                "unassigned button {other:?} must not pan when '{pref_str}' is assigned"
            );
        }
    }

    // Assigning "none" disables drag panning for all buttons.
    prefs
        .set(PREF_PAN_DRAG_BUTTON, PrefValue::String("none".into()))
        .expect("set drag button none");
    let none_map = MousePanMap::from_prefs(&prefs);
    for btn in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
        assert_eq!(none_map.drag_pan(&base_view, btn, drag_delta), None);
    }
}

// req: REQ_UI_028
#[test]
fn req_ui_028_pan_by_hotkey() {
    let reg = test_registry();
    let mut engine = Engine::new();
    let vp = ViewportSize::new(1000.0, 800.0);
    let initial = ViewState {
        center: Point::mm(50.0, 50.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let vh = reg.view();
    vh.set_state(initial.clone());
    vh.set_context(vp, None);

    // Set a known pan step fraction (20% of viewport).
    reg.prefs()
        .set(PREF_PAN_STEP_FRACTION, PrefValue::Float(0.20))
        .expect("set pan step fraction");

    let mut km = Keymap::new();
    for (id, key) in [
        ("view.pan_left", Key::Left),
        ("view.pan_right", Key::Right),
        ("view.pan_up", Key::Up),
        ("view.pan_down", Key::Down),
    ] {
        let spec = reg
            .get(id)
            .unwrap_or_else(|| panic!("missing command {id}"));
        assert!(spec.read_only, "{id} must be read_only");
        assert!(
            !spec.bindings.is_empty(),
            "{id} should have a default hotkey"
        );
        let seq = KeySequence::parse(&spec.bindings[0]).expect("valid pan hotkey");
        km.bind(Context::Canvas, seq, id).expect("bind pan hotkey");

        let Resolve::Command(resolved) =
            km.resolve(KeyEvent::new(key, KeyModifiers::NONE), Context::Canvas)
        else {
            panic!("expected {key:?} to resolve to {id}");
        };
        assert_eq!(resolved, id);
    }

    // Pan left: viewport centre moves left (-X in board space).
    let before = vh.state();
    let reply = reg.invoke(&mut engine, "view.pan_left", Params::default());
    assert!(!reply.is_error, "view.pan_left failed: {}", reply.text);
    let after_left = vh.state();
    assert!(after_left.center.x < before.center.x);
    assert_eq!(after_left.center.y, before.center.y);
    assert_eq!(
        after_left,
        before.pan_screen(ScreenPoint::new(vp.width * 0.20, 0.0))
    );

    // Pan right: returns to the initial centre.
    let reply = reg.invoke(&mut engine, "view.pan_right", Params::default());
    assert!(!reply.is_error, "view.pan_right failed: {}", reply.text);
    assert_eq!(vh.state(), initial);

    // Pan up: viewport centre moves up (-Y in Y-down board space).
    let reply = reg.invoke(&mut engine, "view.pan_up", Params::default());
    assert!(!reply.is_error, "view.pan_up failed: {}", reply.text);
    let after_up = vh.state();
    assert_eq!(after_up.center.x, initial.center.x);
    assert!(after_up.center.y < initial.center.y);
    assert_eq!(
        after_up,
        initial.pan_screen(ScreenPoint::new(0.0, vp.height * 0.20))
    );

    // Pan down: returns to the initial centre.
    let reply = reg.invoke(&mut engine, "view.pan_down", Params::default());
    assert!(!reply.is_error, "view.pan_down failed: {}", reply.text);
    assert_eq!(vh.state(), initial);
}

// req: REQ_UI_029
#[test]
fn req_ui_029_wheel_pan_with_modifier_and_direction() {
    let prefs = pan_prefs();
    let base_view = ViewState {
        center: Point::mm(50.0, 50.0),
        nm_per_px: 100_000.0,
        rotation_deg: 0.0,
        mirrored: false,
    };

    let shift = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
    };
    let ctrl = Modifiers {
        shift: false,
        ctrl: true,
        alt: false,
    };
    let alt = Modifiers {
        shift: false,
        ctrl: false,
        alt: true,
    };

    // Default UIG-085 mapping: unmodified wheel zooms, Shift+wheel pans vertically, Ctrl+wheel pans horizontally.
    let default_map = MousePanMap::from_prefs(&prefs);
    assert_eq!(
        default_map.resolve_wheel_action(Modifiers::NONE),
        Some(WheelAction::Zoom)
    );
    assert_eq!(
        default_map.resolve_wheel_action(shift),
        Some(WheelAction::Pan(WheelPanDirection::Vertical))
    );
    assert_eq!(
        default_map.resolve_wheel_action(ctrl),
        Some(WheelAction::Pan(WheelPanDirection::Horizontal))
    );
    assert_eq!(default_map.resolve_wheel_action(alt), None);

    let scroll = 24.0;
    let shift_panned = default_map
        .wheel_pan(&base_view, scroll, shift)
        .expect("Shift+wheel should pan vertically");
    assert_eq!(shift_panned.center.x, base_view.center.x);
    assert_ne!(shift_panned.center.y, base_view.center.y);

    let ctrl_panned = default_map
        .wheel_pan(&base_view, scroll, ctrl)
        .expect("Ctrl+wheel should pan horizontally");
    assert_ne!(ctrl_panned.center.x, base_view.center.x);
    assert_eq!(ctrl_panned.center.y, base_view.center.y);

    assert!(
        default_map
            .wheel_pan(&base_view, scroll, Modifiers::NONE)
            .is_none(),
        "unmodified wheel must not pan"
    );

    // Reversing wheel pan direction flips the pan delta along the active axis.
    prefs
        .set(PREF_WHEEL_PAN_REVERSE, PrefValue::Bool(true))
        .expect("set wheel_pan_reverse");
    let reversed_map = MousePanMap::from_prefs(&prefs);
    let rev_shift = reversed_map
        .wheel_pan(&base_view, scroll, shift)
        .expect("reversed Shift+wheel should pan");
    assert_eq!(
        rev_shift.center.y - base_view.center.y,
        -(shift_panned.center.y - base_view.center.y)
    );

    // Reconfiguring modifiers (e.g. Altium-style Shift+wheel horizontal, Alt+wheel vertical).
    prefs
        .set(PREF_WHEEL_PAN_REVERSE, PrefValue::Bool(false))
        .expect("reset wheel_pan_reverse");
    prefs
        .set(
            PREF_WHEEL_PAN_HORIZONTAL_MODIFIER,
            PrefValue::String("shift".into()),
        )
        .expect("set horizontal modifier to shift");
    prefs
        .set(
            PREF_WHEEL_PAN_VERTICAL_MODIFIER,
            PrefValue::String("alt".into()),
        )
        .expect("set vertical modifier to alt");

    let custom_map = MousePanMap::from_prefs(&prefs);
    assert_eq!(
        custom_map.resolve_wheel_action(shift),
        Some(WheelAction::Pan(WheelPanDirection::Horizontal))
    );
    assert_eq!(
        custom_map.resolve_wheel_action(alt),
        Some(WheelAction::Pan(WheelPanDirection::Vertical))
    );
    assert_eq!(custom_map.resolve_wheel_action(ctrl), None);

    let custom_shift = custom_map
        .wheel_pan(&base_view, scroll, shift)
        .expect("reconfigured Shift+wheel should pan horizontally");
    assert_ne!(custom_shift.center.x, base_view.center.x);
    assert_eq!(custom_shift.center.y, base_view.center.y);
}
