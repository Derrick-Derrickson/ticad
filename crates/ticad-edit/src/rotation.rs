//! Rotation increment settings for placement and graphics (REQ_BRD_083, REQ_UI_069, ARCH_UI_007).
//!
//! Angles are stored in exact millionths of a degree (`Udeg`, where `1° = 1_000_000 udeg`) in user
//! preferences so any angle (including tenths of a millidegree and non-divisors of 90) is
//! represented without floating-point drift.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Value;
use ticad_engine::Reply;
use ticad_model::numeric::{Udeg, UDEG_PER_DEG};

/// Preference key for the default placement rotation increment (in `Udeg`).
pub const PREF_ROTATION_STEP_PLACEMENT: &str = "editor.rotation_step_placement";

/// Preference key for the default graphics rotation increment (in `Udeg`).
pub const PREF_ROTATION_STEP_GRAPHICS: &str = "editor.rotation_step_graphics";

/// Default placement rotation increment: 90° (`90_000_000` udeg).
pub const DEFAULT_PLACEMENT_STEP_UDEG: Udeg = 90 * UDEG_PER_DEG;

/// Default graphics rotation increment: 90° (`90_000_000` udeg).
pub const DEFAULT_GRAPHICS_STEP_UDEG: Udeg = 90 * UDEG_PER_DEG;

/// Which category of object is being rotated; determines which rotation increment applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RotationContext {
    /// Footprint and component placement rotation.
    Placement,
    /// Graphic items, text, and annotations.
    Graphics,
}

impl RotationContext {
    fn pref_key(self) -> &'static str {
        match self {
            RotationContext::Placement => PREF_ROTATION_STEP_PLACEMENT,
            RotationContext::Graphics => PREF_ROTATION_STEP_GRAPHICS,
        }
    }

    fn default_udeg(self) -> Udeg {
        match self {
            RotationContext::Placement => DEFAULT_PLACEMENT_STEP_UDEG,
            RotationContext::Graphics => DEFAULT_GRAPHICS_STEP_UDEG,
        }
    }
}

/// Register the placement and graphics rotation increment preferences into `schema`.
pub fn register_rotation_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ROTATION_STEP_PLACEMENT).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ROTATION_STEP_PLACEMENT,
            "Editor",
            "Placement rotation increment (udeg)",
            "Default angular increment in millionths of a degree for rotating placement items.",
            PrefValue::Int(DEFAULT_PLACEMENT_STEP_UDEG),
        ));
    }
    if schema.get(PREF_ROTATION_STEP_GRAPHICS).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_ROTATION_STEP_GRAPHICS,
            "Editor",
            "Graphics rotation increment (udeg)",
            "Default angular increment in millionths of a degree for rotating graphic items.",
            PrefValue::Int(DEFAULT_GRAPHICS_STEP_UDEG),
        ));
    }
}

/// Return the configured rotation increment in `Udeg` for `context`, falling back to the default
/// if the preference is unset or non-positive.
pub fn rotation_step(prefs: &PrefsHandle, context: RotationContext) -> Udeg {
    match prefs.get(context.pref_key()).and_then(|v| v.as_int()) {
        Some(u) if u > 0 => u,
        _ => context.default_udeg(),
    }
}

/// Return the configured rotation increment in degrees for `context`.
pub fn rotation_step_deg(prefs: &PrefsHandle, context: RotationContext) -> f64 {
    rotation_step(prefs, context) as f64 / UDEG_PER_DEG as f64
}

/// Set the rotation increment in `Udeg` for `context`. Rejects non-positive increments.
pub fn set_rotation_step(
    prefs: &PrefsHandle,
    context: RotationContext,
    angle_udeg: Udeg,
) -> Result<(), String> {
    if angle_udeg <= 0 {
        return Err("rotation step must be greater than 0 degrees".into());
    }
    prefs
        .set(context.pref_key(), PrefValue::Int(angle_udeg))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Convert a degree value (`f64`) to exact `Udeg`, rejecting non-finite or non-positive values.
pub fn deg_to_udeg(deg: f64) -> Result<Udeg, String> {
    if !deg.is_finite() || deg <= 0.0 {
        return Err("rotation step must be a finite angle greater than 0 degrees".into());
    }
    let scaled = (deg * UDEG_PER_DEG as f64).round();
    if scaled <= 0.0 || scaled > i64::MAX as f64 {
        return Err("rotation step is out of range".into());
    }
    Ok(scaled as Udeg)
}

/// Format a `Udeg` angle in degrees without trailing fractional zeroes.
pub fn format_angle_udeg(udeg: Udeg) -> String {
    let sign = if udeg < 0 { "-" } else { "" };
    let abs = udeg.unsigned_abs();
    let scale = UDEG_PER_DEG as u64;
    let whole = abs / scale;
    let frac = abs % scale;
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        let frac_str = format!("{frac:06}");
        let trimmed = frac_str.trim_end_matches('0');
        format!("{sign}{whole}.{trimmed}")
    }
}

/// Register `edit.rotation_step` and the rotation increment preferences.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_rotation_prefs);

    let mut cmd = CommandSpec::new("edit.rotation_step", "Set Rotation Increment");
    cmd.description =
        "Set the default angular increment in degrees for placement and/or graphics rotate commands."
            .into();
    cmd.keywords = vec![
        "rotate".into(),
        "rotation".into(),
        "angle".into(),
        "step".into(),
        "increment".into(),
    ];
    cmd.menu = Some("Edit/Rotation Step".into());
    cmd.example = Some("edit.rotation_step 45".into());
    cmd.read_only = true;
    cmd.params = vec![
        ParamSpec::required("angle", ParamType::Angle)
            .unit("deg")
            .doc("Rotation increment in degrees (e.g. 90, 45, 15, 22.5)."),
        ParamSpec::optional("context", ParamType::Text, Value::Text("both".into())).doc(
            "Which rotation increment to set: \"placement\", \"graphics\", or \"both\" (default \"both\").",
        ),
    ];

    r.register(
        cmd,
        Box::new(move |_, p| {
            let Some(deg) = p.num("angle") else {
                return Reply::error("edit.rotation_step: missing required parameter 'angle'");
            };
            let udeg = match deg_to_udeg(deg) {
                Ok(u) => u,
                Err(e) => return Reply::error(format!("edit.rotation_step: {e}")),
            };
            let ctx_str = p.str("context").unwrap_or("both").trim();
            let contexts: &[RotationContext] = match ctx_str {
                "both" | "" => &[RotationContext::Placement, RotationContext::Graphics],
                "placement" => &[RotationContext::Placement],
                "graphics" => &[RotationContext::Graphics],
                other => {
                    return Reply::error(format!(
                        "edit.rotation_step: context must be placement, graphics, or both, got '{other}'"
                    ))
                }
            };
            for &ctx in contexts {
                if let Err(e) = set_rotation_step(&prefs, ctx, udeg) {
                    return Reply::error(format!("edit.rotation_step: {e}"));
                }
            }
            let formatted = format_angle_udeg(udeg);
            match ctx_str {
                "placement" => Reply::text(format!("placement rotation step {formatted} deg")),
                "graphics" => Reply::text(format!("graphics rotation step {formatted} deg")),
                _ => Reply::text(format!("rotation step {formatted} deg")),
            }
        }),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udeg_conversion_and_formatting_are_exact() {
        // 0.0001 deg = 100 udeg (one tenth of a millidegree)
        assert_eq!(deg_to_udeg(0.0001).unwrap(), 100);
        assert_eq!(format_angle_udeg(100), "0.0001");

        // Arbitrary non-divisor of 90
        assert_eq!(deg_to_udeg(13.3701).unwrap(), 13_370_100);
        assert_eq!(format_angle_udeg(13_370_100), "13.3701");

        assert_eq!(format_angle_udeg(90 * UDEG_PER_DEG), "90");
        assert_eq!(format_angle_udeg(22_500_000), "22.5");
    }

    #[test]
    fn rejects_invalid_angles() {
        assert!(deg_to_udeg(0.0).is_err());
        assert!(deg_to_udeg(-45.0).is_err());
        assert!(deg_to_udeg(f64::NAN).is_err());
        assert!(deg_to_udeg(f64::INFINITY).is_err());
    }
}
