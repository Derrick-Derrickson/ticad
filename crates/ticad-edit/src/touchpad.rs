//! Touchpad pan/pinch preferences and `input.touchpad_defaults` command
//! (T2.128, REQ_UI_030, REQ_UI_031, REQ_UI_032, ARCH_UI_004, ARCH_UI_005).

use crate::prefs::{PrefError, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::view_pan::{PREF_PAN_DRAG_BUTTON, PREF_WHEEL_PAN_REVERSE};
use crate::view_zoom::{PREF_ZOOM_ACCELERATION, PREF_ZOOM_REVERSE_SCROLL};
use ticad_engine::Reply;

/// Preference path: enable two-finger touchpad scroll panning.
pub const PREF_TOUCHPAD_PAN: &str = "input.touchpad_pan";
/// Preference path: enable touchpad pinch-to-zoom.
pub const PREF_TOUCHPAD_PINCH_ZOOM: &str = "input.touchpad_pinch_zoom";
/// Preference path: speed multiplier for touchpad two-finger pan (`0.1` to `10.0`).
pub const PREF_TOUCHPAD_PAN_SPEED: &str = "input.touchpad_pan_speed";
/// Preference path: speed multiplier for touchpad pinch zoom (`0.1` to `10.0`).
pub const PREF_TOUCHPAD_PINCH_SPEED: &str = "input.touchpad_pinch_speed";
/// Preference path: reverse touchpad two-finger pan direction.
pub const PREF_TOUCHPAD_PAN_REVERSE: &str = "input.touchpad_reverse_pan";

const MIN_SPEED: f64 = 0.1;
const MAX_SPEED: f64 = 10.0;

/// Static representation of a documented touchpad default setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchpadDefaultValue {
    Bool(bool),
    Float(f64),
    Str(&'static str),
}

impl TouchpadDefaultValue {
    /// Convert this documented default into a [`PrefValue`].
    pub fn to_pref_value(self) -> PrefValue {
        match self {
            Self::Bool(b) => PrefValue::Bool(b),
            Self::Float(f) => PrefValue::Float(f),
            Self::Str(s) => PrefValue::String(s.to_owned()),
        }
    }
}

/// The documented set of mouse and gesture preferences applied by `input.touchpad_defaults`.
pub const TOUCHPAD_DEFAULTS: &[(&str, TouchpadDefaultValue)] = &[
    (PREF_TOUCHPAD_PAN, TouchpadDefaultValue::Bool(true)),
    (PREF_TOUCHPAD_PINCH_ZOOM, TouchpadDefaultValue::Bool(true)),
    (PREF_TOUCHPAD_PAN_SPEED, TouchpadDefaultValue::Float(1.0)),
    (PREF_TOUCHPAD_PINCH_SPEED, TouchpadDefaultValue::Float(1.0)),
    (PREF_TOUCHPAD_PAN_REVERSE, TouchpadDefaultValue::Bool(false)),
    (PREF_PAN_DRAG_BUTTON, TouchpadDefaultValue::Str("right")),
    (PREF_ZOOM_ACCELERATION, TouchpadDefaultValue::Bool(false)),
    (PREF_ZOOM_REVERSE_SCROLL, TouchpadDefaultValue::Bool(false)),
    (PREF_WHEEL_PAN_REVERSE, TouchpadDefaultValue::Bool(false)),
];

/// Resolved touchpad gesture settings read from [`PrefsHandle`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchpadSettings {
    /// Whether two-finger touchpad scroll pans the canvas.
    pub pan_enabled: bool,
    /// Whether touchpad pinch gestures zoom the canvas.
    pub pinch_zoom_enabled: bool,
    /// Speed multiplier for touchpad two-finger pan (`0.1..=10.0`).
    pub pan_speed: f64,
    /// Speed multiplier for touchpad pinch zoom (`0.1..=10.0`).
    pub pinch_speed: f64,
    /// When `true`, invert touchpad two-finger pan direction.
    pub reverse_pan: bool,
}

impl Default for TouchpadSettings {
    fn default() -> Self {
        Self {
            pan_enabled: true,
            pinch_zoom_enabled: true,
            pan_speed: 1.0,
            pinch_speed: 1.0,
            reverse_pan: false,
        }
    }
}

impl TouchpadSettings {
    /// Read touchpad settings from `prefs`, falling back to defaults for missing/invalid values.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let pan_enabled = prefs
            .get(PREF_TOUCHPAD_PAN)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let pinch_zoom_enabled = prefs
            .get(PREF_TOUCHPAD_PINCH_ZOOM)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let pan_speed = prefs
            .get(PREF_TOUCHPAD_PAN_SPEED)
            .and_then(|v| v.as_float())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_SPEED, MAX_SPEED))
            .unwrap_or(1.0);
        let pinch_speed = prefs
            .get(PREF_TOUCHPAD_PINCH_SPEED)
            .and_then(|v| v.as_float())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_SPEED, MAX_SPEED))
            .unwrap_or(1.0);
        let reverse_pan = prefs
            .get(PREF_TOUCHPAD_PAN_REVERSE)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        Self {
            pan_enabled,
            pinch_zoom_enabled,
            pan_speed,
            pinch_speed,
            reverse_pan,
        }
    }
}

/// Register the touchpad gesture preferences into `schema`.
pub fn register_touchpad_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_TOUCHPAD_PAN).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_TOUCHPAD_PAN,
            "Mouse",
            "Touchpad two-finger pan",
            "Pan the canvas pixel by pixel when scrolling with two fingers on a touchpad.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_TOUCHPAD_PINCH_ZOOM).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_TOUCHPAD_PINCH_ZOOM,
            "Mouse",
            "Touchpad pinch zoom",
            "Zoom the canvas about the gesture centre when pinching on a touchpad.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_TOUCHPAD_PAN_SPEED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_TOUCHPAD_PAN_SPEED,
            "Mouse",
            "Touchpad pan speed",
            "Speed multiplier applied to touchpad two-finger panning (0.1 to 10.0).",
            PrefValue::Float(1.0),
        ));
    }
    if schema.get(PREF_TOUCHPAD_PINCH_SPEED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_TOUCHPAD_PINCH_SPEED,
            "Mouse",
            "Touchpad pinch zoom speed",
            "Sensitivity multiplier applied to touchpad pinch-to-zoom (0.1 to 10.0).",
            PrefValue::Float(1.0),
        ));
    }
    if schema.get(PREF_TOUCHPAD_PAN_REVERSE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_TOUCHPAD_PAN_REVERSE,
            "Mouse",
            "Reverse touchpad pan direction",
            "Invert the direction of touchpad two-finger panning.",
            PrefValue::Bool(false),
        ));
    }
}

/// Apply [`TOUCHPAD_DEFAULTS`] to `prefs` as a single undoable preferences change.
pub fn apply_touchpad_defaults(prefs: &PrefsHandle) -> Result<usize, PrefError> {
    let updates: Vec<(&str, PrefValue)> = TOUCHPAD_DEFAULTS
        .iter()
        .map(|(path, val)| (*path, val.to_pref_value()))
        .collect();
    prefs.set_batch(&updates)
}

/// Register touchpad preferences and `input.touchpad_defaults` in `r`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();
    let _ = prefs.register_schema(register_touchpad_prefs);

    let mut spec = CommandSpec::new("input.touchpad_defaults", "Apply touchpad defaults");
    spec.description =
        "Set the mouse and gesture preferences to the touchpad defaults in one undoable change."
            .into();
    spec.keywords = vec![
        "touchpad".into(),
        "trackpad".into(),
        "defaults".into(),
        "gesture".into(),
        "mouse".into(),
        "pan".into(),
        "pinch".into(),
    ];
    spec.menu = Some("Edit/Preferences/Input".into());
    spec.example = Some("input.touchpad_defaults".into());
    spec.read_only = true;

    r.register(
        spec,
        Box::new(move |_, _| match apply_touchpad_defaults(&prefs) {
            Ok(n) => Reply::text(format!("applied touchpad defaults ({n} setting(s) updated)")),
            Err(e) => Reply::error(format!("input.touchpad_defaults: {e}")),
        }),
    )?;

    Ok(())
}
