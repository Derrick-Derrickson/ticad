//! Mouse stroke gesture recognition and preferences
//! (T2.140, REQ_UI_208, ARCH_UI_004, UIG-003, UIG-088, UIG-115).
//!
//! Recognises a pointer drag drawn with a configured button held as a sequence
//! of the eight compass directions (`N`, `NE`, `E`, `SE`, `S`, `SW`, `W`, `NW`),
//! smooths out small hand jitter, and resolves the pattern through [`Keymap`].

use crate::keymap::{Context, Keymap};
use crate::prefs::{PrefType, PrefValue, PrefsHandle, Schema as PrefSchema, SettingDef};
use crate::registry::Registry;
use crate::tool::MouseButton;
use crate::view::ScreenPoint;
use std::fmt;

/// Maximum number of directions in a single stroke gesture pattern.
pub const MAX_STROKE_LEN: usize = 16;

/// Maximum number of raw screen points retained during an in-progress stroke.
const MAX_TRAIL_POINTS: usize = 2048;

/// Preference path: enable or disable mouse stroke gestures.
pub const PREF_GESTURE_ENABLED: &str = "input.gesture_enabled";

/// Preference path: mouse button held to draw a stroke gesture (`right`, `middle`, `left`, `none`).
pub const PREF_GESTURE_BUTTON: &str = "input.gesture_button";

/// The eight compass directions in screen coordinates (`+x` right = `E`, `+y` down = `S`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StrokeDirection {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

impl StrokeDirection {
    /// All eight directions in clockwise order starting from `E`.
    pub const ALL: [Self; 8] = [
        Self::E,
        Self::SE,
        Self::S,
        Self::SW,
        Self::W,
        Self::NW,
        Self::N,
        Self::NE,
    ];

    /// Canonical short name for this direction.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::N => "N",
            Self::NE => "NE",
            Self::E => "E",
            Self::SE => "SE",
            Self::S => "S",
            Self::SW => "SW",
            Self::W => "W",
            Self::NW => "NW",
        }
    }

    /// Parse a direction token (case-insensitive, e.g. `"N"`, `"NE"`, `"SW"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_uppercase().as_str() {
            "N" | "U" => Ok(Self::N),
            "NE" | "UR" => Ok(Self::NE),
            "E" | "R" => Ok(Self::E),
            "SE" | "DR" => Ok(Self::SE),
            "S" | "D" => Ok(Self::S),
            "SW" | "DL" => Ok(Self::SW),
            "W" | "L" => Ok(Self::W),
            "NW" | "UL" => Ok(Self::NW),
            other => Err(format!("unknown stroke direction '{other}'")),
        }
    }

    /// Quantise a screen-space displacement `(dx, dy)` into one of the eight directions.
    pub fn from_delta(dx: f64, dy: f64) -> Option<Self> {
        if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
            return None;
        }
        let angle = dy.atan2(dx).rem_euclid(std::f64::consts::TAU);
        let sector = ((angle + std::f64::consts::FRAC_PI_8) / std::f64::consts::FRAC_PI_4)
            .floor() as usize
            % 8;
        Some(Self::ALL[sector])
    }
}

impl fmt::Display for StrokeDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Ordered sequence of stroke directions (consecutive duplicates collapsed).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StrokePattern(Vec<StrokeDirection>);

impl StrokePattern {
    /// Construct a pattern from directions, collapsing consecutive duplicates.
    pub fn from_directions(dirs: &[StrokeDirection]) -> Result<Self, String> {
        let mut collapsed: Vec<StrokeDirection> = Vec::with_capacity(dirs.len());
        for &d in dirs {
            if collapsed.last().copied() != Some(d) {
                collapsed.push(d);
            }
        }
        if collapsed.is_empty() {
            return Err("stroke pattern cannot be empty".into());
        }
        if collapsed.len() > MAX_STROKE_LEN {
            return Err(format!(
                "stroke pattern length {} exceeds maximum of {MAX_STROKE_LEN}",
                collapsed.len()
            ));
        }
        Ok(Self(collapsed))
    }

    /// Parse a stroke pattern such as `"E-SW-E"` or `"N,E,S"`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut dirs = Vec::new();
        for tok in s.split(['-', ',', ' ', '\t']) {
            let trimmed = tok.trim();
            if trimmed.is_empty() {
                continue;
            }
            dirs.push(StrokeDirection::parse(trimmed)?);
        }
        Self::from_directions(&dirs)
    }

    /// Directions in this stroke pattern.
    pub fn directions(&self) -> &[StrokeDirection] {
        &self.0
    }

    /// Number of direction legs in the pattern.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// True if the pattern has no directions (always false for valid patterns).
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for StrokePattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("-")?;
            }
            f.write_str(d.as_str())?;
        }
        Ok(())
    }
}

/// Tunable thresholds for stroke recognition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeConfig {
    /// Minimum total path length (px) to treat a drag as a stroke rather than a click.
    pub min_stroke_px: f64,
    /// Minimum step distance (px) between resampled anchor points.
    pub min_segment_px: f64,
    /// Maximum length (px) of a transient `A -> B -> A` jitter spike to absorb.
    pub min_glitch_px: f64,
}

impl Default for StrokeConfig {
    fn default() -> Self {
        Self {
            min_stroke_px: 24.0,
            min_segment_px: 16.0,
            min_glitch_px: 20.0,
        }
    }
}

fn dist_px(a: ScreenPoint, b: ScreenPoint) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// Recognise a stroke pattern from a sequence of screen points.
///
/// Returns `None` if the drag is shorter than `config.min_stroke_px` or has no valid
/// directional movement.
pub fn recognise_points(points: &[ScreenPoint], config: &StrokeConfig) -> Option<StrokePattern> {
    if points.len() < 2 {
        return None;
    }

    let total_len: f64 = points.windows(2).map(|w| dist_px(w[0], w[1])).sum();
    if !total_len.is_finite() || total_len < config.min_stroke_px {
        return None;
    }

    // Resample at `min_segment_px` steps so 1-2 px jitter cannot flip direction sectors.
    let mut runs: Vec<(StrokeDirection, f64)> = Vec::new();
    let mut anchor = points[0];
    for &p in &points[1..] {
        let d = dist_px(anchor, p);
        if d >= config.min_segment_px {
            if let Some(dir) = StrokeDirection::from_delta(p.x - anchor.x, p.y - anchor.y) {
                push_run(&mut runs, dir, d);
            }
            anchor = p;
        }
    }

    // Include any meaningful tail segment after the last anchor.
    let last = *points.last()?;
    let tail_d = dist_px(anchor, last);
    if tail_d >= config.min_segment_px * 0.5
        && let Some(dir) = StrokeDirection::from_delta(last.x - anchor.x, last.y - anchor.y)
    {
        push_run(&mut runs, dir, tail_d);
    }

    if runs.is_empty() {
        return None;
    }

    // Absorb brief `A -> B -> A` jitter spikes shorter than `min_glitch_px`.
    loop {
        let mut removed = false;
        if runs.len() >= 3 {
            for i in 1..(runs.len() - 1) {
                if runs[i - 1].0 == runs[i + 1].0 && runs[i].1 < config.min_glitch_px {
                    let merged_len = runs[i - 1].1 + runs[i].1 + runs[i + 1].1;
                    runs[i - 1].1 = merged_len;
                    runs.drain(i..=i + 1);
                    removed = true;
                    break;
                }
            }
        }
        if !removed {
            break;
        }
    }

    let mut dirs: Vec<StrokeDirection> = runs.into_iter().map(|(d, _)| d).collect();
    if dirs.len() > MAX_STROKE_LEN {
        dirs.truncate(MAX_STROKE_LEN);
    }
    StrokePattern::from_directions(&dirs).ok()
}

fn push_run(runs: &mut Vec<(StrokeDirection, f64)>, dir: StrokeDirection, len: f64) {
    if let Some((last_dir, last_len)) = runs.last_mut()
        && *last_dir == dir
    {
        *last_len += len;
        return;
    }
    runs.push((dir, len));
}

/// Stateful recorder for an in-progress mouse stroke gesture.
#[derive(Clone, Debug)]
pub struct StrokeRecorder {
    active: bool,
    button: Option<MouseButton>,
    points: Vec<ScreenPoint>,
    config: StrokeConfig,
}

impl Default for StrokeRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl StrokeRecorder {
    /// Create an idle stroke recorder with default recognition thresholds.
    pub fn new() -> Self {
        Self {
            active: false,
            button: None,
            points: Vec::new(),
            config: StrokeConfig::default(),
        }
    }

    /// Begin recording a stroke with `button` at `start`.
    pub fn begin(&mut self, button: MouseButton, start: ScreenPoint) {
        self.active = true;
        self.button = Some(button);
        self.points.clear();
        self.points.push(start);
    }

    /// Record a pointer movement during an active stroke.
    pub fn push(&mut self, point: ScreenPoint) {
        if !self.active || self.points.len() >= MAX_TRAIL_POINTS {
            return;
        }
        if let Some(&prev) = self.points.last()
            && dist_px(prev, point) < 2.0
        {
            return;
        }
        self.points.push(point);
    }

    /// Cancel any in-progress stroke without resolving it.
    pub fn cancel(&mut self) {
        self.active = false;
        self.button = None;
        self.points.clear();
    }

    /// True while a gesture button drag is currently being recorded.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The button that initiated the active stroke, if any.
    pub fn button(&self) -> Option<MouseButton> {
        self.button
    }

    /// Screen-space trail points for rendering the stroke while in progress.
    pub fn points(&self) -> &[ScreenPoint] {
        &self.points
    }

    /// Current recognised pattern for the points recorded so far, if above threshold.
    pub fn current_pattern(&self) -> Option<StrokePattern> {
        if !self.active {
            return None;
        }
        recognise_points(&self.points, &self.config)
    }

    /// Finish the stroke and return the recognised pattern (or `None` if too short).
    pub fn finish(&mut self) -> Option<StrokePattern> {
        if !self.active {
            return None;
        }
        let pattern = recognise_points(&self.points, &self.config);
        self.cancel();
        pattern
    }
}

/// Outcome of finishing a stroke gesture and resolving it against [`Keymap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GestureOutcome {
    /// The stroke matched a bound command in `Keymap`.
    Matched {
        pattern: StrokePattern,
        command: String,
    },
    /// The stroke was recognised as a pattern, but no command is bound to it.
    Unknown { pattern: StrokePattern },
    /// The pointer drag was too short to be a stroke gesture (e.g. a normal click).
    TooShort,
}

/// Finish `recorder` and resolve the resulting pattern through `keymap` in `context`.
pub fn finish_and_resolve(
    recorder: &mut StrokeRecorder,
    keymap: &Keymap,
    context: Context,
) -> GestureOutcome {
    let Some(pattern) = recorder.finish() else {
        return GestureOutcome::TooShort;
    };
    match keymap.resolve_gesture(&pattern, context) {
        Some(cmd) => GestureOutcome::Matched {
            pattern,
            command: cmd.to_owned(),
        },
        None => GestureOutcome::Unknown { pattern },
    }
}

/// Mouse button assignable to drawing stroke gestures (UIG-084, UIG-088).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GestureButton {
    #[default]
    Right,
    Middle,
    Left,
    None,
}

impl GestureButton {
    /// All selectable gesture button options.
    pub const ALL: &[Self] = &[Self::Right, Self::Middle, Self::Left, Self::None];

    /// Canonical preference string for this button.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Middle => "middle",
            Self::Left => "left",
            Self::None => "none",
        }
    }

    /// Parse a gesture button preference string.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "right" => Some(Self::Right),
            "middle" => Some(Self::Middle),
            "left" => Some(Self::Left),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    /// True when `button` matches this configured gesture button.
    pub const fn matches(self, button: MouseButton) -> bool {
        matches!(
            (self, button),
            (Self::Right, MouseButton::Right)
                | (Self::Middle, MouseButton::Middle)
                | (Self::Left, MouseButton::Left)
        )
    }
}

/// Resolved mouse stroke gesture settings read from [`PrefsHandle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureSettings {
    /// Whether mouse stroke gestures are enabled.
    pub enabled: bool,
    /// Configured mouse button held to draw a stroke gesture.
    pub button: GestureButton,
}

impl Default for GestureSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            button: GestureButton::Right,
        }
    }
}

impl GestureSettings {
    /// Read gesture settings from `prefs`, falling back to defaults when missing/invalid.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let enabled = prefs
            .get(PREF_GESTURE_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let button = prefs
            .get(PREF_GESTURE_BUTTON)
            .and_then(|v| v.as_str().and_then(GestureButton::parse))
            .unwrap_or(GestureButton::Right);
        Self { enabled, button }
    }
}

/// Register mouse stroke gesture preferences into a [`PrefSchema`].
pub fn register_gesture_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_GESTURE_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_GESTURE_ENABLED,
            "Input",
            "Enable mouse stroke gestures",
            "Recognise mouse stroke gestures drawn with the configured gesture button.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_GESTURE_BUTTON).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_GESTURE_BUTTON,
                "Input",
                "Stroke gesture button",
                "Mouse button held on the canvas to draw a stroke gesture (right, middle, left, or none).",
                PrefValue::String(GestureButton::default().as_str().into()),
            )
            .with_type(PrefType::Enum(
                GestureButton::ALL
                    .iter()
                    .map(|b| b.as_str().into())
                    .collect(),
            )),
        );
    }
}

/// Register gesture preferences with `Registry`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_gesture_prefs);
    Ok(())
}
