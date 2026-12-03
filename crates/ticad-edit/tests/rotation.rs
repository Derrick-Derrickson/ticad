//! Acceptance and unit-level integration tests for rotation increment settings (T2.057).

use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::rotation::{
    rotation_step, rotation_step_deg, set_rotation_step, RotationContext,
    DEFAULT_GRAPHICS_STEP_UDEG, DEFAULT_PLACEMENT_STEP_UDEG, PREF_ROTATION_STEP_GRAPHICS,
    PREF_ROTATION_STEP_PLACEMENT,
};
use ticad_edit::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::numeric::UDEG_PER_DEG;

fn params_text(pairs: &[(&str, &str)]) -> Params {
    let mut p = Params::new();
    for &(k, v) in pairs {
        p.0.insert(k.to_string(), Value::Text(v.to_string()));
    }
    p
}

// req: REQ_BRD_083
#[test]
fn req_brd_083_default_rotation_increment() {
    let reg = registry();
    let prefs = reg.prefs();

    // Defaults for both placement and graphics are 90 degrees (90_000_000 udeg).
    assert_eq!(rotation_step(&prefs, RotationContext::Placement), DEFAULT_PLACEMENT_STEP_UDEG);
    assert_eq!(rotation_step(&prefs, RotationContext::Graphics), DEFAULT_GRAPHICS_STEP_UDEG);
    assert_eq!(rotation_step(&prefs, RotationContext::Placement), 90 * UDEG_PER_DEG);

    // Setting placement independently leaves graphics unchanged, and any angle (including
    // non-divisors of 90 and exact tenths of a millidegree) is allowed.
    let mut engine = Engine::new();
    let reply = reg.invoke(
        &mut engine,
        "edit.rotation_step",
        params_text(&[("angle", "17.5"), ("context", "placement")]),
    );
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    assert_eq!(rotation_step(&prefs, RotationContext::Placement), 17_500_000);
    assert_eq!(rotation_step(&prefs, RotationContext::Graphics), DEFAULT_GRAPHICS_STEP_UDEG);

    // Setting graphics independently to an exact tenth of a millidegree (0.0001 deg = 100 udeg)
    // plus an arbitrary non-90-divisor angle (13.3701 deg = 13_370_100 udeg).
    let reply = reg.invoke(
        &mut engine,
        "edit.rotation_step",
        params_text(&[("angle", "13.3701"), ("context", "graphics")]),
    );
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    assert_eq!(rotation_step(&prefs, RotationContext::Placement), 17_500_000);
    assert_eq!(rotation_step(&prefs, RotationContext::Graphics), 13_370_100);

    // Setting with no context updates both placement and graphics.
    let reply = reg.invoke(&mut engine, "edit.rotation_step", params_text(&[("angle", "7")]));
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    assert_eq!(rotation_step(&prefs, RotationContext::Placement), 7 * UDEG_PER_DEG);
    assert_eq!(rotation_step(&prefs, RotationContext::Graphics), 7 * UDEG_PER_DEG);

    // Also verify the underlying preference keys are registered and reflect the values.
    assert_eq!(
        prefs.get(PREF_ROTATION_STEP_PLACEMENT).and_then(|v| v.as_int()),
        Some(7 * UDEG_PER_DEG)
    );
    assert_eq!(
        prefs.get(PREF_ROTATION_STEP_GRAPHICS).and_then(|v| v.as_int()),
        Some(7 * UDEG_PER_DEG)
    );

    // Reject zero or negative increments.
    let bad_zero = reg.invoke(&mut engine, "edit.rotation_step", params_text(&[("angle", "0")]));
    assert!(bad_zero.is_error);
    let bad_neg = set_rotation_step(&prefs, RotationContext::Placement, -15 * UDEG_PER_DEG);
    assert!(bad_neg.is_err());
}

// req: REQ_UI_069
#[test]
fn req_ui_069_rotate_command_angular_increment() {
    // Build a registry with the standard commands (including edit.rotation_step and prefs)
    // plus a scripted rotate command (part B seam) that takes its default angle from
    // `rotation_step(context)` when no angle is given.
    let mut reg = registry();
    let prefs_for_place = reg.prefs();
    let prefs_for_gfx = reg.prefs();

    let mut rot_place = CommandSpec::new("test.rotate_placement", "Rotate placement");
    rot_place.description = "Scripted placement rotate command for testing rotation_step.".into();
    rot_place.keywords = vec!["rotate".into()];
    rot_place.menu = Some("Edit/Rotate".into());
    rot_place.example = Some("test.rotate_placement".into());
    rot_place.read_only = true;
    rot_place.params = vec![ParamSpec::optional_keep("angle", ParamType::Angle).unit("deg")];
    reg.register(
        rot_place,
        Box::new(move |_, p| {
            let deg = p
                .num("angle")
                .unwrap_or_else(|| rotation_step_deg(&prefs_for_place, RotationContext::Placement));
            Reply::text(format!("rotated placement by {deg}"))
        }),
    )
    .unwrap();

    let mut rot_gfx = CommandSpec::new("test.rotate_graphics", "Rotate graphics");
    rot_gfx.description = "Scripted graphics rotate command for testing rotation_step.".into();
    rot_gfx.keywords = vec!["rotate".into()];
    rot_gfx.menu = Some("Edit/Rotate".into());
    rot_gfx.example = Some("test.rotate_graphics".into());
    rot_gfx.read_only = true;
    rot_gfx.params = vec![ParamSpec::optional_keep("angle", ParamType::Angle).unit("deg")];
    reg.register(
        rot_gfx,
        Box::new(move |_, p| {
            let deg = p
                .num("angle")
                .unwrap_or_else(|| rotation_step_deg(&prefs_for_gfx, RotationContext::Graphics));
            Reply::text(format!("rotated graphics by {deg}"))
        }),
    )
    .unwrap();

    let mut engine = Engine::new();
    engine.set_dispatch(Arc::new(Registry::new()));

    // Default invocation with no angle given uses 90 deg.
    let r = reg.invoke(&mut engine, "test.rotate_placement", Params::new());
    assert!(!r.is_error);
    assert_eq!(r.text, "rotated placement by 90");

    // Change the rotation step via `edit.rotation_step ANGLE` (e.g. 22.5 deg).
    let r = reg.invoke(&mut engine, "edit.rotation_step", params_text(&[("angle", "22.5")]));
    assert!(!r.is_error, "unexpected error: {}", r.text);

    // Invoking the rotate commands with no angle given now uses 22.5 deg.
    let r = reg.invoke(&mut engine, "test.rotate_placement", Params::new());
    assert!(!r.is_error);
    assert_eq!(r.text, "rotated placement by 22.5");

    let r = reg.invoke(&mut engine, "test.rotate_graphics", Params::new());
    assert!(!r.is_error);
    assert_eq!(r.text, "rotated graphics by 22.5");

    // Changing only graphics step affects graphics rotate, not placement rotate.
    let r = reg.invoke(
        &mut engine,
        "edit.rotation_step",
        params_text(&[("angle", "11.25"), ("context", "graphics")]),
    );
    assert!(!r.is_error);
    assert_eq!(
        reg.invoke(&mut engine, "test.rotate_placement", Params::new()).text,
        "rotated placement by 22.5"
    );
    assert_eq!(
        reg.invoke(&mut engine, "test.rotate_graphics", Params::new()).text,
        "rotated graphics by 11.25"
    );

    // Explicit angle overrides the default step.
    let r = reg.invoke(&mut engine, "test.rotate_placement", params_text(&[("angle", "37.5")]));
    assert!(!r.is_error);
    assert_eq!(r.text, "rotated placement by 37.5");

    // Also check Value::Angle parameter directly.
    let mut params = Params::new();
    params.0.insert("angle".into(), Value::Angle(15.0));
    let r = reg.invoke(&mut engine, "test.rotate_placement", params);
    assert!(!r.is_error);
    assert_eq!(r.text, "rotated placement by 15");
}
