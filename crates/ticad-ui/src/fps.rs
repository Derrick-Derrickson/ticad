//! Large-board pan and zoom frame-rate benchmark (REQ_UI_253, T2.127).
//!
//! Drives the real [`HeadlessShell`] through a deterministic pan and zoom tour on a board,
//! asserts that no frame in the tour redraws geometry on the UI thread (`geometry_passes == 0`),
//! and formats results in the stage-1 `ticad-report 1 fps` text format.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::app::HeadlessShell;

/// Maximum 99th-percentile frame time in milliseconds for 30 fps (REQ_UI_253).
pub const MAX_P99_FRAME_MS: f64 = 33.3;

/// Maximum time in milliseconds from a cache-crossing zoom to the sharp re-rendered image (T3.196, UIG-108).
///
/// Set from the release `ticad bench fps` runs on the reference board (20,000 components,
/// 200,000 tracks, 50 layers) on the RTX 4070 and both RTX 4070 Ti cards, GPUs idle, on
/// 2026-12-23 (bench/t3196-fps-rerender-2026-12-23.txt): the worst of 130 cache-crossing zooms
/// was 36.7 ms, with the CPU busy with other builds. 100 ms keeps about 3x headroom for machine
/// noise, stays within the usual 100 ms limit for a response to feel immediate, and still fails
/// a regression that makes the sharp image wait for a full scene rebuild.
pub const MAX_RERENDER_MS: f64 = 100.0;

/// Smallest board the REQ_UI_253 gate measures on: components, track segments, layers.
pub const REFERENCE_MIN: (usize, usize, usize) = (20_000, 200_000, 50);

/// Configuration for the scripted pan and zoom tour.
#[derive(Clone, Debug)]
pub struct FpsConfig {
    pub size: [u32; 2],
    pub pan_frames: usize,
    pub zoom_frames: usize,
    pub rerender_steps: usize,
    pub prefer_adapter: Option<String>,
    pub capture_keyframes: bool,
}

impl Default for FpsConfig {
    fn default() -> Self {
        Self {
            size: [1280, 720],
            pan_frames: 30,
            zoom_frames: 30,
            rerender_steps: 10,
            prefer_adapter: std::env::var("TICAD_GPU").ok(),
            capture_keyframes: false,
        }
    }
}

/// Summary of a pan/zoom tour in the stage-1 `ticad-report 1 fps` format.
#[derive(Clone, Debug, PartialEq)]
pub struct FpsReport {
    pub adapter: String,
    pub kind: String,
    pub frames: usize,
    pub components: usize,
    pub tracks: usize,
    pub layers: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub fps: f64,
    pub geometry_passes: u64,
    pub composite_passes: u64,
    pub rerender_samples: usize,
    pub rerender_p95_ms: f64,
    pub rerender_max_ms: f64,
    pub rerender_bound_ms: f64,
    pub rerender_geometry_passes: u64,
    pub rerender_frame_p99_ms: f64,
}

impl FpsReport {
    /// Format as a `ticad-report 1 fps` document.
    pub fn to_text(&self) -> String {
        format!(
            "ticad-report 1 fps\n\
             adapter {}\n\
             kind {}\n\
             frames {}\n\
             components {}\n\
             tracks {}\n\
             layers {}\n\
             p50_ms {:.3}\n\
             p95_ms {:.3}\n\
             p99_ms {:.3}\n\
             max_ms {:.3}\n\
             fps {:.2}\n\
             geometry_passes {}\n\
             composite_passes {}\n\
             rerender_samples {}\n\
             rerender_p95_ms {:.3}\n\
             rerender_max_ms {:.3}\n\
             rerender_bound_ms {:.3}\n\
             rerender_geometry_passes {}\n\
             rerender_frame_p99_ms {:.3}\n",
            self.adapter,
            self.kind,
            self.frames,
            self.components,
            self.tracks,
            self.layers,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.max_ms,
            self.fps,
            self.geometry_passes,
            self.composite_passes,
            self.rerender_samples,
            self.rerender_p95_ms,
            self.rerender_max_ms,
            self.rerender_bound_ms,
            self.rerender_geometry_passes,
            self.rerender_frame_p99_ms,
        )
    }

    /// Parse a `ticad-report 1 fps` document.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != "ticad-report 1 fps" {
            return None;
        }
        let adapter = lines.next()?.strip_prefix("adapter ")?.to_owned();
        let kind = lines.next()?.strip_prefix("kind ")?.to_owned();
        let frames = lines.next()?.strip_prefix("frames ")?.parse().ok()?;
        let components = lines.next()?.strip_prefix("components ")?.parse().ok()?;
        let tracks = lines.next()?.strip_prefix("tracks ")?.parse().ok()?;
        let layers = lines.next()?.strip_prefix("layers ")?.parse().ok()?;
        let p50_ms = lines.next()?.strip_prefix("p50_ms ")?.parse().ok()?;
        let p95_ms = lines.next()?.strip_prefix("p95_ms ")?.parse().ok()?;
        let p99_ms = lines.next()?.strip_prefix("p99_ms ")?.parse().ok()?;
        let max_ms = lines.next()?.strip_prefix("max_ms ")?.parse().ok()?;
        let fps = lines.next()?.strip_prefix("fps ")?.parse().ok()?;
        let geometry_passes = lines.next()?.strip_prefix("geometry_passes ")?.parse().ok()?;
        let composite_passes = lines.next()?.strip_prefix("composite_passes ")?.parse().ok()?;
        let rerender_samples = match lines.next() {
            Some(line) => line.strip_prefix("rerender_samples ")?.parse().ok()?,
            None => 0,
        };
        let rerender_p95_ms = match lines.next() {
            Some(line) => line.strip_prefix("rerender_p95_ms ")?.parse().ok()?,
            None => 0.0,
        };
        let rerender_max_ms = match lines.next() {
            Some(line) => line.strip_prefix("rerender_max_ms ")?.parse().ok()?,
            None => 0.0,
        };
        let rerender_bound_ms = match lines.next() {
            Some(line) => line.strip_prefix("rerender_bound_ms ")?.parse().ok()?,
            None => MAX_RERENDER_MS,
        };
        let rerender_geometry_passes = match lines.next() {
            Some(line) => line.strip_prefix("rerender_geometry_passes ")?.parse().ok()?,
            None => 0,
        };
        let rerender_frame_p99_ms = match lines.next() {
            Some(line) => line.strip_prefix("rerender_frame_p99_ms ")?.parse().ok()?,
            None => 0.0,
        };
        Some(Self {
            adapter,
            kind,
            frames,
            components,
            tracks,
            layers,
            p50_ms,
            p95_ms,
            p99_ms,
            max_ms,
            fps,
            geometry_passes,
            composite_passes,
            rerender_samples,
            rerender_p95_ms,
            rerender_max_ms,
            rerender_bound_ms,
            rerender_geometry_passes,
            rerender_frame_p99_ms,
        })
    }

    /// One-line human summary printed after the report.
    pub fn summary(&self) -> String {
        format!(
            "{} ({}) | {} frames | p50 {:.2} ms | p95 {:.2} ms | p99 {:.2} ms ({:.1} fps) | max {:.2} ms | geom {} comp {} | rerender ({}x) frame_p99 {:.2} ms p95 {:.2} ms max {:.2} ms (bound {:.1} ms)",
            self.adapter,
            self.kind,
            self.frames,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.fps,
            self.max_ms,
            self.geometry_passes,
            self.composite_passes,
            self.rerender_samples,
            self.rerender_frame_p99_ms,
            self.rerender_p95_ms,
            self.rerender_max_ms,
            self.rerender_bound_ms,
        )
    }

    /// Verify that no tour frame redrew geometry, 99th-percentile frame time is <= 33.3 ms (30 fps),
    /// and cache-crossing zoom re-render times stay within the recorded bound.
    pub fn check(&self) -> Result<(), String> {
        if self.frames == 0 {
            return Err("no frames recorded".into());
        }
        if self.geometry_passes > 0 {
            return Err(format!(
                "{} geometry pass(es) occurred on the UI thread during pan/zoom tour",
                self.geometry_passes
            ));
        }
        if self.p99_ms > MAX_P99_FRAME_MS {
            return Err(format!(
                "p99 frame time {:.2} ms exceeds {:.1} ms ({:.1} fps < 30.0 fps)",
                self.p99_ms, MAX_P99_FRAME_MS, self.fps
            ));
        }
        if self.rerender_samples > 0 {
            if self.rerender_frame_p99_ms > MAX_P99_FRAME_MS {
                return Err(format!(
                    "cache-crossing zoom frame p99 {:.2} ms exceeds {:.1} ms (< 30.0 fps)",
                    self.rerender_frame_p99_ms, MAX_P99_FRAME_MS
                ));
            }
            if self.rerender_geometry_passes == 0 {
                return Err(
                    "cache-crossing zoom sequence did not invalidate/redraw any layer caches".into(),
                );
            }
            if self.rerender_max_ms > self.rerender_bound_ms {
                return Err(format!(
                    "rerender max time {:.2} ms exceeds bound {:.1} ms",
                    self.rerender_max_ms, self.rerender_bound_ms
                ));
            }
        }
        Ok(())
    }

    /// Verify the tour ran on a board at least as large as the REQ_UI_253 reference board, so a
    /// stale or small board cannot pass the gate.
    pub fn check_reference_size(&self) -> Result<(), String> {
        let (c, t, l) = REFERENCE_MIN;
        if self.components < c || self.tracks < t || self.layers < l {
            return Err(format!(
                "board too small for the reference measurement: {} components, {} tracks, {} layers \
                 (need at least {c}, {t}, {l}); regenerate it with `ticad bench refboard`",
                self.components, self.tracks, self.layers
            ));
        }
        Ok(())
    }
}

/// Output of [`run_tour`].
#[derive(Clone, Debug)]
pub struct FpsTourResult {
    pub report: FpsReport,
    pub frame_times_ms: Vec<f64>,
    pub rerender_frame_times_ms: Vec<f64>,
    pub rerender_times_ms: Vec<f64>,
    pub cached_layer_count: usize,
    pub max_step_geometry_passes: u64,
    pub keyframes: Vec<(String, Vec<u8>)>,
}

fn percentile_ms(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (((sorted.len() - 1) as f64) * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn settle_rerender(shell: &mut HeadlessShell, t_ms: &mut u64) -> Result<u64, String> {
    let mut geom = 0u64;
    for _ in 0..16 {
        if !shell.is_canvas_rerender_pending() {
            return Ok(geom);
        }
        *t_ms += 16;
        if shell.step_idle(Duration::from_millis(*t_ms)) {
            shell.wait_gpu();
            geom += shell.last_canvas_stats().geometry_passes;
        }
    }
    if shell.is_canvas_rerender_pending() {
        return Err("canvas rerender still pending after 16 idle steps".into());
    }
    Ok(geom)
}

/// Run the scripted pan and zoom tour on `board` in [`HeadlessShell`].
pub fn run_tour(
    board: &Path,
    cfg: &FpsConfig,
) -> Result<FpsTourResult, Box<dyn std::error::Error>> {
    let jobs = std::sync::Arc::new(ticad_core::jobs::Jobs::new(2));
    let mut shell = HeadlessShell::new_with_adapter_and_jobs(
        Some(board.to_path_buf()),
        cfg.size,
        cfg.prefer_adapter.as_deref(),
        jobs,
    )?;

    // Disable the 500 ms hover card during the tour so keyframe captures are independent of wall-clock time.
    if let Some(ph) = &shell.shell.state.prefs_handle {
        let _ = ph.set(
            crate::overlays::hover::PREF_HOVER_CARD_ENABLED,
            ticad_edit::prefs::PrefValue::Bool(false),
        );
        shell.shell.state.sync_hover_settings();
    } else {
        let mut settings = shell.shell.state.hover_settings.get();
        settings.card_enabled = false;
        shell.shell.state.hover_settings.set(settings);
    }

    let (components, tracks, layers) = {
        let snap = shell
            .shell
            .state
            .snapshot
            .as_ref()
            .ok_or("board snapshot not loaded")?;
        (
            snap.board.footprints.len(),
            snap.board.tracks.len(),
            snap.board.layers.len(),
        )
    };

    shell.render_initial();
    shell.wait_gpu();

    let mut keyframes = Vec::new();
    if cfg.capture_keyframes {
        keyframes.push(("initial".to_owned(), shell.screenshot_rgba()));
    }

    let canvas_rect = shell
        .regions()
        .canvas
        .ok_or("canvas region missing after initial render")?;
    let center = canvas_rect.center();
    let radius = canvas_rect.width().min(canvas_rect.height()) * 0.12;

    // Position pointer at canvas center and press middle mouse button to begin panning.
    let mut t_ms = 100u64;
    shell.step_input(egui::Event::PointerMoved(center), Duration::from_millis(t_ms));
    t_ms += 16;
    shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(t_ms),
    );
    shell.wait_gpu();

    let total_frames = cfg.pan_frames + cfg.zoom_frames;
    let mut frame_times_ms = Vec::with_capacity(total_frames);
    let mut geometry_passes = 0u64;
    let mut composite_passes = 0u64;
    let mut last_pos = center;

    // Pan phase: smooth circular/elliptical drag within canvas_rect.
    for i in 0..cfg.pan_frames {
        t_ms += 16;
        let frac = (i + 1) as f32 / cfg.pan_frames.max(1) as f32;
        let angle = frac * std::f32::consts::TAU;
        let pos = egui::pos2(
            center.x + radius * angle.cos(),
            center.y + radius * 0.6 * angle.sin(),
        );
        last_pos = pos;

        let t0 = Instant::now();
        let presented = shell.step_input(
            egui::Event::PointerMoved(pos),
            Duration::from_millis(t_ms),
        );
        shell.wait_gpu();
        let dt_ms = t0.elapsed().as_secs_f64() * 1_000.0;

        if !presented {
            return Err(format!("pan frame {i} did not present").into());
        }
        let stats = shell.last_canvas_stats();
        geometry_passes += stats.geometry_passes;
        composite_passes += stats.composite_passes;
        frame_times_ms.push(dt_ms);

        if cfg.capture_keyframes && i == cfg.pan_frames / 2 {
            keyframes.push(("mid_pan".to_owned(), shell.screenshot_rgba()));
        }
    }

    // Zoom phase: release middle button on the first zoom frame so view_changed stays true on every frame.
    let half_zoom = (cfg.zoom_frames / 2).max(1);
    for i in 0..cfg.zoom_frames {
        t_ms += 16;
        let dy = if i < half_zoom { 48.0 } else { -48.0 };
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        let events = if i == 0 {
            vec![
                egui::Event::PointerButton {
                    pos: last_pos,
                    button: egui::PointerButton::Middle,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
                wheel,
            ]
        } else {
            vec![wheel]
        };

        let t0 = Instant::now();
        let presented = shell.step_inputs(events, Duration::from_millis(t_ms));
        shell.wait_gpu();
        let dt_ms = t0.elapsed().as_secs_f64() * 1_000.0;

        if !presented {
            return Err(format!("zoom frame {i} did not present").into());
        }
        let stats = shell.last_canvas_stats();
        geometry_passes += stats.geometry_passes;
        composite_passes += stats.composite_passes;
        frame_times_ms.push(dt_ms);

        if cfg.capture_keyframes && i == cfg.zoom_frames / 2 {
            keyframes.push(("mid_zoom".to_owned(), shell.screenshot_rgba()));
        }
    }

    if cfg.capture_keyframes {
        keyframes.push(("end".to_owned(), shell.screenshot_rgba()));
    }

    // Cache-level-crossing zoom + settle sequence (T3.196, UIG-108):
    // Each step zooms far enough to cross a layer cache level (zoom_ratio outside 0.85..=1.18),
    // asserts 0 geometry passes on the zoom frame itself, and measures time until the settled
    // sharp image replaces the scaled preview.
    let cached_layer_count = shell.cached_layer_count();
    let mut rerender_frame_times_ms = Vec::with_capacity(cfg.rerender_steps);
    let mut rerender_times_ms = Vec::with_capacity(cfg.rerender_steps);
    let mut rerender_geometry_passes = 0u64;
    let mut max_step_geometry_passes = 0u64;

    if cfg.rerender_steps > 0 {
        // Settle any pending rerender from the pan/zoom tour before starting the probe steps.
        settle_rerender(&mut shell, &mut t_ms)
            .map_err(|e| format!("pre-sequence settle failed: {e}"))?;

        for step in 0..cfg.rerender_steps {
            t_ms += 16;
            let dy = if step % 2 == 0 { 120.0 } else { -120.0 };
            let wheel = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, dy),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            };

            let t_zoom = Instant::now();
            let presented = shell.step_inputs(vec![wheel], Duration::from_millis(t_ms));
            shell.wait_gpu();
            let zoom_dt_ms = t_zoom.elapsed().as_secs_f64() * 1_000.0;
            if !presented {
                return Err(format!("cache-crossing zoom step {step} did not present").into());
            }
            let zoom_stats = shell.last_canvas_stats();
            geometry_passes += zoom_stats.geometry_passes;
            rerender_frame_times_ms.push(zoom_dt_ms);

            let step_geom = settle_rerender(&mut shell, &mut t_ms)
                .map_err(|e| format!("step {step} settle failed: {e}"))?;
            let rerender_ms = t_zoom.elapsed().as_secs_f64() * 1_000.0;
            rerender_geometry_passes += step_geom;
            max_step_geometry_passes = max_step_geometry_passes.max(step_geom);
            rerender_times_ms.push(rerender_ms);
        }
    }

    let mut sorted = frame_times_ms.clone();
    sorted.sort_by(f64::total_cmp);
    let round3 = |v: f64| (v * 1_000.0).round() / 1_000.0;
    let round2 = |v: f64| (v * 100.0).round() / 100.0;
    let p50_ms = round3(percentile_ms(&sorted, 0.50));
    let p95_ms = round3(percentile_ms(&sorted, 0.95));
    let p99_ms = round3(percentile_ms(&sorted, 0.99));
    let max_ms = round3(sorted.last().copied().unwrap_or(0.0));
    let fps = round2(if p99_ms > 0.0 { 1_000.0 / p99_ms } else { 0.0 });

    let mut sorted_rerender = rerender_times_ms.clone();
    sorted_rerender.sort_by(f64::total_cmp);
    let rerender_p95_ms = round3(percentile_ms(&sorted_rerender, 0.95));
    let rerender_max_ms = round3(sorted_rerender.last().copied().unwrap_or(0.0));

    let mut sorted_rerender_frames = rerender_frame_times_ms.clone();
    sorted_rerender_frames.sort_by(f64::total_cmp);
    let rerender_frame_p99_ms = round3(percentile_ms(&sorted_rerender_frames, 0.99));

    let report = FpsReport {
        adapter: shell.adapter_name().to_owned(),
        kind: shell.adapter_kind().to_string(),
        frames: frame_times_ms.len(),
        components,
        tracks,
        layers,
        p50_ms,
        p95_ms,
        p99_ms,
        max_ms,
        fps,
        geometry_passes,
        composite_passes,
        rerender_samples: rerender_times_ms.len(),
        rerender_p95_ms,
        rerender_max_ms,
        rerender_bound_ms: MAX_RERENDER_MS,
        rerender_geometry_passes,
        rerender_frame_p99_ms,
    };

    Ok(FpsTourResult {
        report,
        frame_times_ms,
        rerender_frame_times_ms,
        rerender_times_ms,
        cached_layer_count,
        max_step_geometry_passes,
        keyframes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(components: usize, tracks: usize, layers: usize) -> FpsReport {
        FpsReport {
            adapter: "test".into(),
            kind: "hardware".into(),
            frames: 60,
            components,
            tracks,
            layers,
            p50_ms: 16.0,
            p95_ms: 20.0,
            p99_ms: 25.0,
            max_ms: 30.0,
            fps: 40.0,
            geometry_passes: 0,
            composite_passes: 60,
            rerender_samples: 10,
            rerender_p95_ms: 40.0,
            rerender_max_ms: 45.0,
            rerender_bound_ms: MAX_RERENDER_MS,
            rerender_geometry_passes: 500,
            rerender_frame_p99_ms: 25.0,
        }
    }

    #[test]
    fn fps_check_rejects_a_board_smaller_than_the_reference() {
        assert!(report(20_000, 200_000, 50).check_reference_size().is_ok());
        assert!(report(20_000, 200_000, 45).check_reference_size().is_err());
        assert!(report(19_999, 200_000, 50).check_reference_size().is_err());
        assert!(report(20_000, 199_999, 50).check_reference_size().is_err());
    }

    #[test]
    fn fps_check_rejects_slow_cache_crossing_zoom_frames() {
        let mut r = report(20_000, 200_000, 50);
        assert!(r.check().is_ok());
        r.rerender_frame_p99_ms = MAX_P99_FRAME_MS + 1.0;
        assert!(r.check().is_err());
    }
}
