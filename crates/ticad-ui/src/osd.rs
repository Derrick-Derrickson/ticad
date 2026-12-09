//! On-screen display (OSD) indicator for display-mode changes invoked by hotkey
//! (REQ_UI_078, ARCH_UI_013, UIG-062, UIG-117).
//!
//! Draws a non-interactive pill centred near the bottom of the canvas for one second.
//! It paints directly onto the canvas painter so it never takes focus or blocks input.

use std::time::Duration;

use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::tokens::Tokens;

/// Total time the on-screen indicator remains visible after a hotkey toggle (UIG-062).
pub const OSD_DURATION_SECS: f64 = 1.0;

/// Optional fade-out tail at the end of the indicator's lifetime (UIG-117: <= 200 ms,
/// disabled when reduced motion is active).
pub const OSD_FADE_OUT_SECS: f64 = 0.15;

/// Distance from the bottom edge of the canvas to the bottom of the indicator pill.
pub const OSD_BOTTOM_MARGIN_PX: f32 = 24.0;

#[derive(Clone, Debug)]
struct OsdIndicator {
    text: String,
    started_at: Option<f64>,
}

/// State of the canvas on-screen display indicator.
#[derive(Clone, Debug, Default)]
pub struct OsdState {
    active: Option<OsdIndicator>,
}

impl OsdState {
    /// Show a new indicator label, replacing any currently visible indicator.
    pub fn show(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text.trim().is_empty() {
            return;
        }
        self.active = Some(OsdIndicator {
            text,
            started_at: None,
        });
    }

    /// Clear any active indicator.
    pub fn clear(&mut self) {
        self.active = None;
    }

    /// Text of the currently active indicator, if any.
    pub fn active_text(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.text.as_str())
    }

    /// Whether an indicator is currently pending or visible.
    pub fn is_visible(&self) -> bool {
        self.active.is_some()
    }

    /// Paint the active indicator centred near the bottom of `canvas_rect` and expire it
    /// after [`OSD_DURATION_SECS`]. Returns the painted pill rectangle if drawn.
    pub fn draw(
        &mut self,
        painter: &egui::Painter,
        canvas_rect: Rect,
        ctx: &egui::Context,
        tokens: &Tokens,
    ) -> Option<Rect> {
        let active = self.active.as_mut()?;
        if !canvas_rect.is_positive() {
            return None;
        }

        let now = ctx.input(|i| i.time);
        let start = *active.started_at.get_or_insert(now);
        let elapsed = (now - start).max(0.0);
        if elapsed >= OSD_DURATION_SECS {
            self.active = None;
            return None;
        }

        let reduce_motion = ctx.style_of(ctx.theme()).animation_time <= 0.0;
        let fade_start = OSD_DURATION_SECS - OSD_FADE_OUT_SECS;
        let alpha = if reduce_motion || elapsed <= fade_start {
            1.0
        } else {
            ((OSD_DURATION_SECS - elapsed) / OSD_FADE_OUT_SECS).clamp(0.0, 1.0) as f32
        };

        if reduce_motion || elapsed < fade_start {
            let next_wakeup = if reduce_motion {
                OSD_DURATION_SECS - elapsed
            } else {
                fade_start - elapsed
            };
            ctx.request_repaint_after(Duration::from_secs_f64(next_wakeup.max(0.001)));
        } else {
            ctx.request_repaint();
        }

        let fg = tokens.fg_text.gamma_multiply(alpha);
        let bg = tokens.bg_tooltip.gamma_multiply(alpha);
        let border = tokens.border_control.gamma_multiply(alpha);

        let painter = painter.with_clip_rect(canvas_rect);
        let galley = painter.layout_no_wrap(active.text.clone(), tokens.text_heading.clone(), fg);

        let pad_x = tokens.space_l;
        let pad_y = tokens.space_s;
        let pill_size = galley.size() + Vec2::new(pad_x * 2.0, pad_y * 2.0);

        let center_x = canvas_rect.center().x;
        let bottom_y =
            (canvas_rect.max.y - OSD_BOTTOM_MARGIN_PX).max(canvas_rect.min.y + pill_size.y);
        let pill_rect = Rect::from_min_size(
            Pos2::new(center_x - pill_size.x * 0.5, bottom_y - pill_size.y),
            pill_size,
        );

        painter.rect_filled(pill_rect, tokens.radius, bg);
        painter.rect_stroke(
            pill_rect,
            tokens.radius,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let text_pos = pill_rect.min + Vec2::new(pad_x, pad_y);
        painter.galley(text_pos, galley, fg);

        Some(pill_rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_ignores_empty_and_replaces_previous() {
        let mut osd = OsdState::default();
        assert!(!osd.is_visible());

        osd.show("   ");
        assert!(!osd.is_visible());

        osd.show("Ratsnest: On");
        assert_eq!(osd.active_text(), Some("Ratsnest: On"));

        osd.show("View: Bottom (Flipped)");
        assert_eq!(osd.active_text(), Some("View: Bottom (Flipped)"));

        osd.clear();
        assert!(!osd.is_visible());
    }

    #[test]
    fn draw_expires_after_one_second() {
        let mut osd = OsdState::default();
        osd.show("Grid: 0.5 mm");
        let tokens = Tokens::dark();
        let canvas_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let ctx = egui::Context::default();

        let mut drawn_at_0 = None;
        let mut out0 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas_rect),
                time: Some(0.1),
                ..Default::default()
            },
            |ui| {
                drawn_at_0 = osd.draw(ui.painter(), canvas_rect, ui.ctx(), &tokens);
            },
        );
        out0.textures_delta.clear();
        assert!(drawn_at_0.is_some());
        assert!(osd.is_visible());

        let mut drawn_at_1_1 = None;
        let mut out1 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(canvas_rect),
                time: Some(1.1),
                ..Default::default()
            },
            |ui| {
                drawn_at_1_1 = osd.draw(ui.painter(), canvas_rect, ui.ctx(), &tokens);
            },
        );
        out1.textures_delta.clear();
        assert!(drawn_at_1_1.is_none());
        assert!(!osd.is_visible());
    }
}
