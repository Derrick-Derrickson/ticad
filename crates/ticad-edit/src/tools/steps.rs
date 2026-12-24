//! Confirmed points and segments helper (`StepList`) for multi-point tools and the
//! `tool.back` command (REQ_UI_179, ARCH_UI_006, UIG-058).

use crate::registry::{CommandSpec, Registry};
use crate::tool::{Overlay, OverlayColor, OverlayPrimitive, ToolStep};
use std::sync::{Arc, Mutex};
use ticad_engine::{Engine, Reply};
use ticad_model::units::{Nm, Point};

/// A confirmed straight segment between two consecutive points in a [`StepList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub start: Point,
    pub end: Point,
}

/// Helper state for multi-point tools (drawing, routing, measuring) tracking confirmed points,
/// derived segments, cursor rubber-band preview, and a UIG-058 status-bar hint line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepList {
    points: Vec<Point>,
    cursor: Option<Point>,
    first_prompt: String,
    next_prompt: String,
    min_points: usize,
    extra_keys: Vec<String>,
}

impl Default for StepList {
    fn default() -> Self {
        Self::new()
    }
}

impl StepList {
    /// Create an empty step list with default prompts and a 2-point minimum to finish.
    pub fn new() -> Self {
        Self {
            points: Vec::new(),
            cursor: None,
            first_prompt: "Click to place first point".into(),
            next_prompt: "Click to add next point".into(),
            min_points: 2,
            extra_keys: Vec::new(),
        }
    }

    /// Create an empty step list with custom prompts for the first and subsequent points.
    pub fn with_prompts(first: impl Into<String>, next: impl Into<String>) -> Self {
        Self {
            first_prompt: first.into(),
            next_prompt: next.into(),
            ..Self::new()
        }
    }

    /// Set the minimum number of confirmed points required before `Enter finish` is offered.
    pub fn with_min_points(mut self, min_points: usize) -> Self {
        self.min_points = min_points;
        self
    }

    /// Append extra tool-specific key hints (e.g. `"V via"`, `"/ posture"`) to the status line.
    pub fn with_extra_keys(
        mut self,
        keys: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.extra_keys = keys.into_iter().map(Into::into).collect();
        self
    }

    /// Confirm and append a point.
    pub fn push(&mut self, point: Point) {
        self.points.push(point);
    }

    /// Remove and return the last confirmed point, if any.
    pub fn pop(&mut self) -> Option<Point> {
        self.points.pop()
    }

    /// Remove the last confirmed point without cancelling the operation (`tool.back`).
    /// Returns `true` if a point was removed, or `false` if the list was already empty.
    pub fn back(&mut self) -> bool {
        self.points.pop().is_some()
    }

    /// Discard all confirmed points and the cursor preview position.
    pub fn clear(&mut self) {
        self.points.clear();
        self.cursor = None;
    }

    /// Confirmed points in placement order.
    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// Confirmed segments between consecutive points.
    pub fn segments(&self) -> Vec<Segment> {
        self.points
            .windows(2)
            .map(|w| Segment { start: w[0], end: w[1] })
            .collect()
    }

    /// Number of confirmed points.
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether no points have been confirmed yet.
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// First confirmed point, if any.
    pub fn first(&self) -> Option<Point> {
        self.points.first().copied()
    }

    /// Most recently confirmed point, if any.
    pub fn last(&self) -> Option<Point> {
        self.points.last().copied()
    }

    /// Current rubber-band cursor position, if any.
    pub fn cursor(&self) -> Option<Point> {
        self.cursor
    }

    /// Update the rubber-band cursor position for preview rendering.
    pub fn set_cursor(&mut self, cursor: Option<Point>) {
        self.cursor = cursor;
    }

    /// Confirmed points plus the current cursor position (if set) for rubber-band preview.
    pub fn preview_points(&self) -> Vec<Point> {
        let mut pts = self.points.clone();
        if let Some(c) = self.cursor {
            pts.push(c);
        }
        pts
    }

    /// Build pure-data preview geometry for the confirmed points and active rubber-band segment.
    pub fn preview_overlay(&self, width_nm: Nm, color: OverlayColor) -> Overlay {
        let mut ov = Overlay::new();
        let pts = self.preview_points();
        if pts.len() >= 2 {
            ov.push(OverlayPrimitive::Polyline {
                points: pts,
                closed: false,
                width_nm,
                color,
            });
        } else if let Some(&pt) = pts.first() {
            ov.push(OverlayPrimitive::Marker {
                at: pt,
                label: None,
                color,
            });
        }
        ov
    }

    /// Whether enough points have been confirmed to finish the operation.
    pub fn can_finish(&self) -> bool {
        self.points.len() >= self.min_points
    }

    /// One-line status bar hint describing the next expected input and main keys (UIG-058).
    pub fn hint(&self) -> String {
        let mut parts = Vec::with_capacity(4 + self.extra_keys.len());
        if self.points.is_empty() {
            parts.push(self.first_prompt.clone());
        } else {
            parts.push(self.next_prompt.clone());
        }
        parts.extend(self.extra_keys.iter().cloned());
        if !self.points.is_empty() {
            parts.push("Backspace back".into());
        }
        if self.can_finish() {
            parts.push("Enter finish".into());
        }
        parts.push("Esc cancel".into());
        parts.join(" · ")
    }

    /// Convenience [`ToolStep::cont()`] carrying the current [`StepList::hint`].
    pub fn cont_step(&self) -> ToolStep {
        ToolStep::cont().with_hint(self.hint())
    }
}

type BackHandler = Box<dyn FnMut() -> bool + Send>;

/// Handle connecting the `tool.back` registry command to the active interactive tool stack.
#[derive(Clone, Default)]
pub struct ToolBackHandle(Arc<Mutex<Option<BackHandler>>>);

impl ToolBackHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Install a callback invoked when `tool.back` runs; returns `true` if a step was removed.
    pub fn set_handler<F>(&self, f: F)
    where
        F: FnMut() -> bool + Send + 'static,
    {
        *self.0.lock().unwrap() = Some(Box::new(f));
    }

    /// Remove any installed tool-back callback.
    pub fn clear_handler(&self) {
        *self.0.lock().unwrap() = None;
    }

    /// Whether an interactive tool step-back callback is currently installed.
    pub fn has_handler(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    /// Invoke the installed callback, returning `true` if it handled the step-back.
    pub fn trigger(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        guard.as_mut().is_some_and(|f| f())
    }
}

/// Shared step-back helper used by `tool.back` and `route.undo` for uncommitted route steps.
pub(crate) fn step_back_route(engine: &mut Engine, steps: usize) -> Result<Reply, String> {
    engine.route_undo(steps).map_err(|e| e.0)
}

/// Register the `tool.back` command in `r`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let handle = r.tool_back();
    let enabled_handle = r.tool_back();
    let mut spec = CommandSpec::new("tool.back", "Remove Last Point");
    spec.description =
        "Remove the last point or segment of the active multi-step operation without cancelling it."
            .into();
    spec.keywords = vec![
        "back".into(),
        "undo".into(),
        "step".into(),
        "point".into(),
        "remove".into(),
        "tool".into(),
    ];
    spec.menu = Some("Edit/Remove Last Point".into());
    spec.bindings = vec!["Backspace".into()];
    spec.example = Some("tool.back".into());
    // Not read-only: fallback calls engine.route_undo(1) on the live engine's active route.
    spec.read_only = false;

    r.register_with(
        spec,
        Box::new(move |e, _| {
            if handle.trigger() {
                return Reply::text("removed last point");
            }
            if let Ok(reply) = step_back_route(e, 1) {
                return reply;
            }
            Reply::text("no active step to remove")
        }),
        Some(Box::new(move |e| {
            if enabled_handle.has_handler() || e.has_active_route() {
                Ok(())
            } else {
                Err("no active route or tool step".into())
            }
        })),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_list_back_and_preview() {
        let mut list = StepList::with_prompts("Click start", "Click corner")
            .with_extra_keys(["V via"]);
        assert_eq!(list.hint(), "Click start · V via · Esc cancel");

        let a = Point::mm(0.0, 0.0);
        let b = Point::mm(5.0, 0.0);
        list.push(a);
        list.set_cursor(Some(b));
        assert_eq!(list.preview_points(), vec![a, b]);
        assert!(!list.can_finish());
        assert_eq!(list.hint(), "Click corner · V via · Backspace back · Esc cancel");

        list.push(b);
        assert!(list.can_finish());
        assert_eq!(
            list.hint(),
            "Click corner · V via · Backspace back · Enter finish · Esc cancel"
        );
        assert!(list.back());
        assert_eq!(list.points(), &[a]);
    }
}
