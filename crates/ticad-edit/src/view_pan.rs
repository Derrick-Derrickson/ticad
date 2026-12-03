//! Pan commands (`view.pan_left`, `view.pan_right`, `view.pan_up`, `view.pan_down`) and
//! mouse/wheel pan settings (REQ_UI_027, REQ_UI_028, REQ_UI_029, ARCH_UI_005, ARCH_UI_004).
//!
//! All operations act on editor/view state only and never reach the commit thread.

use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::tool::{Modifiers, MouseButton};
use crate::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_engine::{Engine, Reply};

/// Preference path: mouse button that drags to pan (`"middle"`, `"right"`, `"left"`, or `"none"`).
pub const PREF_PAN_DRAG_BUTTON: &str = "view.pan_drag_button";
/// Preference path: fraction of the viewport panned per `view.pan_*` command press.
pub const PREF_PAN_STEP_FRACTION: &str = "view.pan_step_fraction";
/// Preference path: modifier key held with mouse wheel to pan vertically (`"shift"`, `"ctrl"`, `"alt"`, `"none"`).
pub const PREF_WHEEL_PAN_VERTICAL_MODIFIER: &str = "view.wheel_pan_vertical_modifier";
/// Preference path: modifier key held with mouse wheel to pan horizontally (`"ctrl"`, `"shift"`, `"alt"`, `"none"`).
pub const PREF_WHEEL_PAN_HORIZONTAL_MODIFIER: &str = "view.wheel_pan_horizontal_modifier";
/// Preference path: invert the modified-wheel pan direction.
pub const PREF_WHEEL_PAN_REVERSE: &str = "view.wheel_pan_reverse";

/// Default fraction of the viewport panned per `view.pan_left|right|up|down` press.
pub const DEFAULT_PAN_STEP_FRACTION: f64 = 0.25;
const MIN_PAN_STEP_FRACTION: f64 = 0.01;
const MAX_PAN_STEP_FRACTION: f64 = 1.0;

/// Mouse button assignable to canvas drag panning (UIG-084, UIG-088).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PanDragButton {
    #[default]
    Middle,
    Right,
    Left,
    None,
}

impl PanDragButton {
    /// All assignable drag-pan button options.
    pub const ALL: &[Self] = &[Self::Middle, Self::Right, Self::Left, Self::None];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Middle => "middle",
            Self::Right => "right",
            Self::Left => "left",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "middle" => Some(Self::Middle),
            "right" => Some(Self::Right),
            "left" => Some(Self::Left),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    pub const fn matches(self, button: MouseButton) -> bool {
        matches!(
            (self, button),
            (Self::Middle, MouseButton::Middle)
                | (Self::Right, MouseButton::Right)
                | (Self::Left, MouseButton::Left)
        )
    }
}

/// Modifier key assignable to mouse-wheel panning (UIG-085).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelModifier {
    Shift,
    Ctrl,
    Alt,
    None,
}

impl WheelModifier {
    /// All assignable wheel modifier options (`None` disables that axis).
    pub const ALL: &[Self] = &[Self::Shift, Self::Ctrl, Self::Alt, Self::None];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shift => "shift",
            Self::Ctrl => "ctrl",
            Self::Alt => "alt",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "shift" => Some(Self::Shift),
            "ctrl" | "control" => Some(Self::Ctrl),
            "alt" => Some(Self::Alt),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    /// True when `modifiers` has exactly this modifier active (and no others).
    pub const fn matches(self, modifiers: Modifiers) -> bool {
        match self {
            Self::Shift => modifiers.shift && !modifiers.ctrl && !modifiers.alt,
            Self::Ctrl => modifiers.ctrl && !modifiers.shift && !modifiers.alt,
            Self::Alt => modifiers.alt && !modifiers.shift && !modifiers.ctrl,
            Self::None => false,
        }
    }
}

/// Axis along which modified-wheel panning scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelPanDirection {
    Vertical,
    Horizontal,
}

/// Resolved action for a mouse-wheel event given the active modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelAction {
    Zoom,
    Pan(WheelPanDirection),
}

/// Cardinal direction for `view.pan_*` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanDirection {
    Left,
    Right,
    Up,
    Down,
}

/// Resolved mouse and wheel panning settings read from preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MousePanMap {
    /// Mouse button that drags to pan (default `Middle`, never `Alt+drag`).
    pub drag_button: PanDragButton,
    /// Modifier held with the wheel to pan vertically (default `Shift`).
    pub wheel_vertical: WheelModifier,
    /// Modifier held with the wheel to pan horizontally (default `Ctrl`).
    pub wheel_horizontal: WheelModifier,
    /// When `true`, invert the modified-wheel pan direction.
    pub wheel_reverse: bool,
    /// Fraction of the viewport panned per `view.pan_*` command press.
    pub step_fraction: f64,
}

impl Default for MousePanMap {
    fn default() -> Self {
        Self {
            drag_button: PanDragButton::Middle,
            wheel_vertical: WheelModifier::Shift,
            wheel_horizontal: WheelModifier::Ctrl,
            wheel_reverse: false,
            step_fraction: DEFAULT_PAN_STEP_FRACTION,
        }
    }
}

impl MousePanMap {
    /// Read mouse/wheel pan settings from a [`PrefsHandle`], falling back to defaults.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let drag_button = prefs
            .get(PREF_PAN_DRAG_BUTTON)
            .and_then(|v| v.as_str().and_then(PanDragButton::parse))
            .unwrap_or_default();
        let wheel_vertical = prefs
            .get(PREF_WHEEL_PAN_VERTICAL_MODIFIER)
            .and_then(|v| v.as_str().and_then(WheelModifier::parse))
            .unwrap_or(WheelModifier::Shift);
        let wheel_horizontal = prefs
            .get(PREF_WHEEL_PAN_HORIZONTAL_MODIFIER)
            .and_then(|v| v.as_str().and_then(WheelModifier::parse))
            .unwrap_or(WheelModifier::Ctrl);
        let wheel_reverse = prefs
            .get(PREF_WHEEL_PAN_REVERSE)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let step_fraction = prefs
            .get(PREF_PAN_STEP_FRACTION)
            .and_then(|v| v.as_float())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_PAN_STEP_FRACTION, MAX_PAN_STEP_FRACTION))
            .unwrap_or(DEFAULT_PAN_STEP_FRACTION);
        Self {
            drag_button,
            wheel_vertical,
            wheel_horizontal,
            wheel_reverse,
            step_fraction,
        }
    }

    /// True if `button` is assigned to drag panning.
    pub const fn is_pan_drag_button(&self, button: MouseButton) -> bool {
        self.drag_button.matches(button)
    }

    /// Apply a drag-pan delta if `button` is the configured pan button and `delta_px` is non-zero.
    pub fn drag_pan(
        &self,
        view: &ViewState,
        button: MouseButton,
        delta_px: ScreenPoint,
    ) -> Option<ViewState> {
        if !self.is_pan_drag_button(button)
            || !delta_px.x.is_finite()
            || !delta_px.y.is_finite()
            || (delta_px.x == 0.0 && delta_px.y == 0.0)
        {
            return None;
        }
        Some(view.pan_screen(delta_px))
    }

    /// Resolve whether a mouse-wheel event with `modifiers` should zoom, pan, or do nothing.
    pub fn resolve_wheel_action(&self, modifiers: Modifiers) -> Option<WheelAction> {
        if self.wheel_horizontal.matches(modifiers) {
            Some(WheelAction::Pan(WheelPanDirection::Horizontal))
        } else if self.wheel_vertical.matches(modifiers) {
            Some(WheelAction::Pan(WheelPanDirection::Vertical))
        } else if !modifiers.any() {
            Some(WheelAction::Zoom)
        } else {
            None
        }
    }

    /// Apply modified-wheel panning to `view` when `modifiers` matches a configured pan modifier.
    pub fn wheel_pan(
        &self,
        view: &ViewState,
        delta_px: f64,
        modifiers: Modifiers,
    ) -> Option<ViewState> {
        if !delta_px.is_finite() || delta_px == 0.0 {
            return None;
        }
        let WheelAction::Pan(dir) = self.resolve_wheel_action(modifiers)? else {
            return None;
        };
        let signed = if self.wheel_reverse {
            -delta_px
        } else {
            delta_px
        };
        let screen_delta = match dir {
            WheelPanDirection::Vertical => ScreenPoint::new(0.0, signed),
            WheelPanDirection::Horizontal => ScreenPoint::new(signed, 0.0),
        };
        Some(view.pan_screen(screen_delta))
    }
}

/// Pan `view` by `fraction` of `viewport` in `direction`.
pub fn pan_step(
    view: &ViewState,
    viewport: ViewportSize,
    direction: PanDirection,
    fraction: f64,
) -> ViewState {
    if !fraction.is_finite()
        || !viewport.width.is_finite()
        || !viewport.height.is_finite()
        || viewport.width <= 0.0
        || viewport.height <= 0.0
    {
        return view.clone();
    }
    let f = fraction.clamp(MIN_PAN_STEP_FRACTION, MAX_PAN_STEP_FRACTION);
    let delta = match direction {
        PanDirection::Left => ScreenPoint::new(viewport.width * f, 0.0),
        PanDirection::Right => ScreenPoint::new(-viewport.width * f, 0.0),
        PanDirection::Up => ScreenPoint::new(0.0, viewport.height * f),
        PanDirection::Down => ScreenPoint::new(0.0, -viewport.height * f),
    };
    view.pan_screen(delta)
}

/// Register pan preference settings into a [`PrefSchema`].
pub fn register_pan_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_PAN_DRAG_BUTTON).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_PAN_DRAG_BUTTON,
                "View",
                "Pan drag button",
                "Mouse button that pans the canvas when dragged (middle, right, left, or none).",
                PrefValue::String(PanDragButton::default().as_str().into()),
            )
            .with_type(PrefType::Enum(
                PanDragButton::ALL
                    .iter()
                    .map(|b| b.as_str().into())
                    .collect(),
            )),
        );
    }
    if schema.get(PREF_PAN_STEP_FRACTION).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_PAN_STEP_FRACTION,
            "View",
            "Pan step fraction",
            "Fraction of the viewport panned per pan hotkey press (0.01 to 1.0).",
            PrefValue::Float(DEFAULT_PAN_STEP_FRACTION),
        ));
    }
    if schema.get(PREF_WHEEL_PAN_VERTICAL_MODIFIER).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_WHEEL_PAN_VERTICAL_MODIFIER,
                "View",
                "Vertical wheel pan modifier",
                "Modifier key held with the mouse wheel to pan vertically (shift, ctrl, alt, or none).",
                PrefValue::String(WheelModifier::Shift.as_str().into()),
            )
            .with_type(PrefType::Enum(
                WheelModifier::ALL
                    .iter()
                    .map(|m| m.as_str().into())
                    .collect(),
            )),
        );
    }
    if schema.get(PREF_WHEEL_PAN_HORIZONTAL_MODIFIER).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_WHEEL_PAN_HORIZONTAL_MODIFIER,
                "View",
                "Horizontal wheel pan modifier",
                "Modifier key held with the mouse wheel to pan horizontally (ctrl, shift, alt, or none).",
                PrefValue::String(WheelModifier::Ctrl.as_str().into()),
            )
            .with_type(PrefType::Enum(
                WheelModifier::ALL
                    .iter()
                    .map(|m| m.as_str().into())
                    .collect(),
            )),
        );
    }
    if schema.get(PREF_WHEEL_PAN_REVERSE).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_WHEEL_PAN_REVERSE,
            "View",
            "Reverse wheel pan direction",
            "Invert the direction of modifier+wheel panning.",
            PrefValue::Bool(false),
        ));
    }
}

/// Register `view.pan_left`, `view.pan_right`, `view.pan_up`, `view.pan_down`, and pan preferences.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_pan_prefs);

    let specs = [
        (
            "view.pan_left",
            "Pan left",
            "Pan the canvas view left by a fraction of the viewport.",
            "View/Pan/Pan Left",
            "Left",
            PanDirection::Left,
            "pan left",
        ),
        (
            "view.pan_right",
            "Pan right",
            "Pan the canvas view right by a fraction of the viewport.",
            "View/Pan/Pan Right",
            "Right",
            PanDirection::Right,
            "pan right",
        ),
        (
            "view.pan_up",
            "Pan up",
            "Pan the canvas view up by a fraction of the viewport.",
            "View/Pan/Pan Up",
            "Up",
            PanDirection::Up,
            "pan up",
        ),
        (
            "view.pan_down",
            "Pan down",
            "Pan the canvas view down by a fraction of the viewport.",
            "View/Pan/Pan Down",
            "Down",
            PanDirection::Down,
            "pan down",
        ),
    ];

    for (id, title, desc, menu, binding, dir, reply_text) in specs {
        let view = r.view();
        let prefs = r.prefs();
        let mut cmd = CommandSpec::new(id, title);
        cmd.description = desc.into();
        cmd.keywords = vec![
            "pan".into(),
            "move".into(),
            "scroll".into(),
            "view".into(),
            binding.to_ascii_lowercase(),
        ];
        cmd.menu = Some(menu.into());
        cmd.bindings = vec![binding.into()];
        cmd.example = Some(id.into());
        cmd.read_only = true;
        r.register(
            cmd,
            Box::new(move |_: &mut Engine, _| {
                let fraction = MousePanMap::from_prefs(&prefs).step_fraction;
                view.update(|st, vp, _| pan_step(st, vp, dir, fraction));
                Reply::text(reply_text)
            }),
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;

    #[test]
    fn pan_step_ignores_invalid_inputs() {
        let view = ViewState::default();
        assert_eq!(
            pan_step(
                &view,
                ViewportSize::new(0.0, 600.0),
                PanDirection::Left,
                0.25
            ),
            view
        );
        assert_eq!(
            pan_step(
                &view,
                ViewportSize::new(800.0, 600.0),
                PanDirection::Up,
                f64::NAN
            ),
            view
        );
    }

    #[test]
    fn wheel_pan_ignores_zero_or_non_finite_delta() {
        let map = MousePanMap::default();
        let view = ViewState::default();
        let shift = Modifiers {
            shift: true,
            ctrl: false,
            alt: false,
        };
        assert!(map.wheel_pan(&view, 0.0, shift).is_none());
        assert!(map.wheel_pan(&view, f64::NAN, shift).is_none());
        assert!(map.wheel_pan(&view, f64::INFINITY, shift).is_none());
    }

    #[test]
    fn step_fraction_is_clamped_from_prefs() {
        let mut schema = PrefSchema::new();
        register_pan_prefs(&mut schema);
        let prefs = PrefsHandle::new(Prefs::new(schema));
        prefs
            .set(PREF_PAN_STEP_FRACTION, PrefValue::Float(5.0))
            .unwrap();
        assert_eq!(
            MousePanMap::from_prefs(&prefs).step_fraction,
            MAX_PAN_STEP_FRACTION
        );
        prefs
            .set(PREF_PAN_STEP_FRACTION, PrefValue::Float(0.0))
            .unwrap();
        assert_eq!(
            MousePanMap::from_prefs(&prefs).step_fraction,
            MIN_PAN_STEP_FRACTION
        );
    }
}
