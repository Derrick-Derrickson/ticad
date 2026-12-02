//! Shell latency probe integration and debug histogram overlay (ARCH_UI_001, ARCH_CORE_010, UIG-106).
//!
//! Re-exports stage 1's [`LatencyProbe`] and [`LatencyReport`] unchanged and wraps them with
//! event-id tracking, report flushing on exit, and an optional egui histogram overlay.

use std::path::{Path, PathBuf};

pub use ticad_core::latency::{LatencyProbe, LatencyReport};

use crate::app::RegionRects;
use crate::tokens::Tokens;

/// Default per-event latency buffer capacity (65,536 events, allocated once at startup).
pub const DEFAULT_PROBE_CAPACITY: usize = 1 << 16;

/// 5 ms budget in nanoseconds (UIG-106).
const BUDGET_NS: u64 = 5_000_000;

/// Power-of-two bucket index containing `BUDGET_NS` (bucket 23 covers 4.2..8.4 ms, straddling 5 ms).
const BUDGET_BUCKET: usize = (u64::BITS - BUDGET_NS.leading_zeros()) as usize;

/// Power-of-two histogram bucket range displayed in the debug overlay:
/// bucket 10 = 512..1024 ns (~1 µs) through bucket 25 = 16.8..33.6 ms.
const OVERLAY_FIRST_BUCKET: usize = 10;
const OVERLAY_LAST_BUCKET: usize = 25;

/// Shell wrapper around stage 1's [`LatencyProbe`] for tracking input-to-present latency.
pub struct ShellLatency {
    probe: LatencyProbe,
    events_in: u64,
    events_out: u64,
    report_path: Option<PathBuf>,
    overlay_visible: bool,
}

impl ShellLatency {
    /// Create a shell latency tracker with a pre-allocated [`LatencyProbe`].
    pub fn new(capacity: usize, report_path: Option<PathBuf>) -> Self {
        Self {
            probe: LatencyProbe::new(capacity),
            events_in: 0,
            events_out: 0,
            report_path,
            overlay_visible: false,
        }
    }

    /// Record receipt of an input event on the probe's monotonic clock and return its event ID.
    pub fn on_input(&mut self) -> u64 {
        let id = self.events_in;
        self.probe.input(id);
        self.events_in += 1;
        id
    }

    /// Record presentation of the first frame showing all pending input events received so far.
    pub fn on_presented(&mut self) {
        while self.events_out < self.events_in {
            self.probe.presented(self.events_out);
            self.events_out += 1;
        }
    }

    /// Show or hide the latency histogram debug overlay.
    pub fn set_overlay_visible(&mut self, visible: bool) {
        self.overlay_visible = visible;
    }

    /// Whether the latency histogram debug overlay is currently visible.
    pub fn overlay_visible(&self) -> bool {
        self.overlay_visible
    }

    /// Access the underlying stage 1 [`LatencyProbe`].
    pub fn probe(&self) -> &LatencyProbe {
        &self.probe
    }

    /// Snapshot the stage 1 [`LatencyReport`].
    pub fn report(&self) -> LatencyReport {
        self.probe.report()
    }

    /// Write the stage 1 report to `path`.
    pub fn write_report(&self, path: &Path) -> std::io::Result<()> {
        self.probe.write_report(path)
    }

    /// Write the stage 1 report to the configured `report_path`, if any.
    pub fn flush_report(&self) -> std::io::Result<()> {
        if let Some(path) = &self.report_path {
            self.probe.write_report(path)?;
        }
        Ok(())
    }

    /// Draw the debug overlay showing the headline maximum latency and power-of-two histogram.
    pub fn draw_overlay(&self, ctx: &egui::Context, tokens: &Tokens, regions: &RegionRects) {
        let report = self.probe.report();
        let max_ms = report.max_ns as f64 / 1_000_000.0;
        let headline_color = if report.max_ns <= BUDGET_NS {
            tokens.fg_positive
        } else {
            tokens.fg_negative
        };
        let top_base = regions
            .dock_area
            .or(regions.canvas)
            .map(|r| r.top())
            .or_else(|| regions.tool_options.map(|r| r.bottom()))
            .unwrap_or(0.0);
        let top_offset = top_base + tokens.space_m;

        egui::Area::new(egui::Id::unique("latency_debug_overlay"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-tokens.space_l, top_offset))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(tokens.bg_tooltip)
                    .stroke(egui::Stroke::new(1.0, tokens.border_control))
                    .corner_radius(tokens.radius)
                    .inner_margin(tokens.space_m)
                    .show(ui, |ui| {
                        let max_ms_str = format!("{max_ms:.2}");
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "latency-headline",
                                context: "Headline in latency debug overlay showing max latency and event count",
                                max_ms = max_ms_str,
                                count = report.events
                            ))
                            .font(tokens.text_mono.clone())
                            .color(headline_color),
                        );
                        ui.add_space(tokens.space_s);

                        let buckets = &report.histogram[OVERLAY_FIRST_BUCKET..=OVERLAY_LAST_BUCKET];
                        let peak = buckets.iter().copied().max().unwrap_or(0).max(1);
                        let bar_w = 8.0;
                        let gap = 2.0;
                        let chart_h = 36.0;
                        let chart_w = buckets.len() as f32 * (bar_w + gap) - gap;
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(chart_w, chart_h),
                            egui::Sense::hover(),
                        );
                        let painter = ui.painter_at(rect);

                        for (idx, &count) in buckets.iter().enumerate() {
                            let bucket_idx = OVERLAY_FIRST_BUCKET + idx;
                            let h = if count == 0 {
                                1.0
                            } else {
                                ((count as f32 / peak as f32) * chart_h).max(2.0)
                            };
                            let x = rect.left() + idx as f32 * (bar_w + gap);
                            let bar_rect = egui::Rect::from_min_max(
                                egui::pos2(x, rect.bottom() - h),
                                egui::pos2(x + bar_w, rect.bottom()),
                            );
                            let color = if count == 0 {
                                tokens.border_subtle
                            } else if bucket_idx < BUDGET_BUCKET {
                                tokens.fg_positive
                            } else if bucket_idx == BUDGET_BUCKET {
                                tokens.fg_neutral
                            } else {
                                tokens.fg_negative
                            };
                            painter.rect_filled(bar_rect, 1.0, color);
                        }

                        ui.add_space(tokens.space_s);
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "latency-histogram-axis",
                                context: "Axis range label under the latency debug histogram"
                            ))
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                        );
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_bucket_matches_budget_ns() {
        assert_eq!(BUDGET_BUCKET, 23);
        let lo = 1u64 << (BUDGET_BUCKET - 1);
        let hi = (1u64 << BUDGET_BUCKET) - 1;
        assert!(lo <= BUDGET_NS && BUDGET_NS <= hi);
    }

    #[test]
    fn shell_latency_tracks_overlay_visibility() {
        let mut lat = ShellLatency::new(16, None);
        assert!(!lat.overlay_visible());
        lat.set_overlay_visible(true);
        assert!(lat.overlay_visible());
    }
}
