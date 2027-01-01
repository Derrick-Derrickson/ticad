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
    capacity: usize,
    events_in: u64,
    events_out: u64,
    report_path: Option<PathBuf>,
    overlay_visible: bool,
    max_frame_timings: FrameTimings,
}

impl ShellLatency {
    /// Create a shell latency tracker with a pre-allocated [`LatencyProbe`].
    pub fn new(capacity: usize, report_path: Option<PathBuf>) -> Self {
        Self {
            probe: LatencyProbe::new(capacity),
            capacity,
            events_in: 0,
            events_out: 0,
            report_path,
            overlay_visible: false,
            max_frame_timings: FrameTimings::default(),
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

    /// Reset the probe and event counters (e.g. between idle and loaded phases).
    pub fn reset(&mut self) {
        self.probe = LatencyProbe::new(self.capacity);
        self.events_in = 0;
        self.events_out = 0;
        self.max_frame_timings = FrameTimings::default();
    }

    /// Record per-frame timings into the shell's element-wise maximum.
    pub fn record_frame_timings(&mut self, timings: FrameTimings) {
        self.max_frame_timings = FrameTimings::max_of(self.max_frame_timings, timings);
    }

    /// Element-wise maximum frame timings recorded since startup or last reset.
    pub fn max_frame_timings(&self) -> FrameTimings {
        self.max_frame_timings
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

    /// Format the stage 1 report followed by the per-phase latency breakdown.
    pub fn report_text(&self) -> String {
        format!(
            "{}{}",
            self.probe.report().to_text(),
            self.max_frame_timings.phases.to_report_lines()
        )
    }

    /// Write the stage 1 report with per-phase breakdown to `path`.
    pub fn write_report(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.report_text())
    }

    /// Write the stage 1 report with per-phase breakdown to the configured `report_path`, if any.
    pub fn flush_report(&self) -> std::io::Result<()> {
        if let Some(path) = &self.report_path {
            std::fs::write(path, self.report_text())?;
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

/// Per-phase wall-clock durations (in nanoseconds) of one UI-thread frame (T3.195).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseTimings {
    pub event_handling_ns: u64,
    pub snapshot_access_ns: u64,
    pub overlay_build_ns: u64,
    pub scene_update_ns: u64,
    pub egui_layout_ns: u64,
    pub present_wait_ns: u64,
}

impl PhaseTimings {
    /// Named per-phase durations in frame order.
    pub fn phases(&self) -> [(&'static str, u64); 6] {
        [
            ("event_handling", self.event_handling_ns),
            ("snapshot_access", self.snapshot_access_ns),
            ("overlay_build", self.overlay_build_ns),
            ("scene_update", self.scene_update_ns),
            ("egui_layout", self.egui_layout_ns),
            ("present_wait", self.present_wait_ns),
        ]
    }

    /// Element-wise maximum of two `PhaseTimings`.
    pub fn max_of(a: Self, b: Self) -> Self {
        Self {
            event_handling_ns: a.event_handling_ns.max(b.event_handling_ns),
            snapshot_access_ns: a.snapshot_access_ns.max(b.snapshot_access_ns),
            overlay_build_ns: a.overlay_build_ns.max(b.overlay_build_ns),
            scene_update_ns: a.scene_update_ns.max(b.scene_update_ns),
            egui_layout_ns: a.egui_layout_ns.max(b.egui_layout_ns),
            present_wait_ns: a.present_wait_ns.max(b.present_wait_ns),
        }
    }

    /// Phase with the longest duration.
    pub fn max_phase(&self) -> (&'static str, u64) {
        self.phases()
            .into_iter()
            .max_by_key(|(_, ns)| *ns)
            .unwrap_or(("none", 0))
    }

    /// Format the 6 phase lines for appending to a `ticad-report 1 latency` report.
    pub fn to_report_lines(&self) -> String {
        format!(
            "phase_event_handling_ns {}\nphase_snapshot_access_ns {}\nphase_overlay_build_ns {}\nphase_scene_update_ns {}\nphase_egui_layout_ns {}\nphase_present_wait_ns {}\n",
            self.event_handling_ns,
            self.snapshot_access_ns,
            self.overlay_build_ns,
            self.scene_update_ns,
            self.egui_layout_ns,
            self.present_wait_ns,
        )
    }

    /// Parse the 6 phase lines from a latency report string.
    pub fn parse_from_report(text: &str) -> Option<Self> {
        let mut out = Self::default();
        let mut found = 0u8;
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("phase_event_handling_ns ") {
                out.event_handling_ns = v.parse().ok()?;
                found |= 1 << 0;
            } else if let Some(v) = line.strip_prefix("phase_snapshot_access_ns ") {
                out.snapshot_access_ns = v.parse().ok()?;
                found |= 1 << 1;
            } else if let Some(v) = line.strip_prefix("phase_overlay_build_ns ") {
                out.overlay_build_ns = v.parse().ok()?;
                found |= 1 << 2;
            } else if let Some(v) = line.strip_prefix("phase_scene_update_ns ") {
                out.scene_update_ns = v.parse().ok()?;
                found |= 1 << 3;
            } else if let Some(v) = line.strip_prefix("phase_egui_layout_ns ") {
                out.egui_layout_ns = v.parse().ok()?;
                found |= 1 << 4;
            } else if let Some(v) = line.strip_prefix("phase_present_wait_ns ") {
                out.present_wait_ns = v.parse().ok()?;
                found |= 1 << 5;
            }
        }
        (found == 0b11_1111).then_some(out)
    }
}

/// Wall-clock durations (in nanoseconds) of each UI-thread section in one frame (UIG-107).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTimings {
    pub poll_ns: u64,
    pub sync_ns: u64,
    pub input_ns: u64,
    pub ui_ns: u64,
    pub scene_ns: u64,
    pub canvas_ns: u64,
    pub egui_render_ns: u64,
    pub total_ns: u64,
    pub phases: PhaseTimings,
}

impl FrameTimings {
    /// Maximum allowed UI-thread section duration (1 ms, UIG-107).
    pub const UI_SECTION_BUDGET_NS: u64 = 1_000_000;

    /// Named UI-thread sections in frame order.
    pub fn sections(&self) -> [(&'static str, u64); 7] {
        [
            ("poll", self.poll_ns),
            ("sync", self.sync_ns),
            ("input", self.input_ns),
            ("ui", self.ui_ns),
            ("scene", self.scene_ns),
            ("canvas", self.canvas_ns),
            ("egui_render", self.egui_render_ns),
        ]
    }

    /// Non-egui / engine-facing UI-thread sections bounded by 1 ms (UIG-107).
    pub fn engine_sections(&self) -> [(&'static str, u64); 6] {
        [
            ("poll", self.poll_ns),
            ("sync", self.sync_ns),
            ("input", self.input_ns),
            ("scene", self.scene_ns),
            ("canvas", self.canvas_ns),
            ("egui_render", self.egui_render_ns),
        ]
    }

    /// Section with the longest duration.
    pub fn max_section(&self) -> (&'static str, u64) {
        self.sections()
            .into_iter()
            .max_by_key(|(_, ns)| *ns)
            .unwrap_or(("none", 0))
    }

    /// Element-wise maximum of two `FrameTimings`.
    pub fn max_of(a: Self, b: Self) -> Self {
        Self {
            poll_ns: a.poll_ns.max(b.poll_ns),
            sync_ns: a.sync_ns.max(b.sync_ns),
            input_ns: a.input_ns.max(b.input_ns),
            ui_ns: a.ui_ns.max(b.ui_ns),
            scene_ns: a.scene_ns.max(b.scene_ns),
            canvas_ns: a.canvas_ns.max(b.canvas_ns),
            egui_render_ns: a.egui_render_ns.max(b.egui_render_ns),
            total_ns: a.total_ns.max(b.total_ns),
            phases: PhaseTimings::max_of(a.phases, b.phases),
        }
    }
}

/// Every user input class tested by the GUI latency benchmark (T2.150, REQ_UI_281).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum InputClass {
    PointerMove,
    Click,
    Drag,
    Wheel,
    Key,
    PaletteKeystroke,
    PanelEdit,
    CommandStart,
}

/// All eight input classes in canonical order.
pub const ALL_INPUT_CLASSES: [InputClass; 8] = [
    InputClass::PointerMove,
    InputClass::Click,
    InputClass::Drag,
    InputClass::Wheel,
    InputClass::Key,
    InputClass::PaletteKeystroke,
    InputClass::PanelEdit,
    InputClass::CommandStart,
];

/// Maximum latency in ns of each input class, in [`ALL_INPUT_CLASSES`] order; `None` when no
/// event of the class was presented.
pub type ClassMaxima = [Option<u64>; ALL_INPUT_CLASSES.len()];

/// Fold into `maxima[class]` the events the probe recorded since it held `from` latencies.
fn note_class(maxima: &mut ClassMaxima, class: InputClass, probe: &LatencyProbe, from: &mut usize) {
    let new = probe.latencies().get(*from..).unwrap_or_default();
    let at = ALL_INPUT_CLASSES.iter().position(|c| *c == class).unwrap_or(0);
    maxima[at] = maxima[at].max(new.iter().copied().max());
    *from = probe.latencies().len();
}

/// Configuration for [`run_gui_latency`].
#[derive(Clone, Debug)]
pub struct GuiLatencyConfig {
    pub size: [u32; 2],
    pub prefer_adapter: Option<String>,
    pub threads: usize,
    pub rounds: usize,
}

impl Default for GuiLatencyConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        Self {
            size: [1280, 720],
            prefer_adapter: std::env::var("TICAD_GPU").ok(),
            threads: cores.saturating_sub(2).max(1),
            rounds: 3,
        }
    }
}

/// Output of [`run_gui_latency`].
#[derive(Clone, Debug)]
pub struct GuiLatencyResult {
    pub board: String,
    pub adapter: String,
    pub kind: ticad_render::gpu::DeviceKind,
    pub idle: LatencyReport,
    pub loaded: LatencyReport,
    pub combined: LatencyReport,
    pub max_frame_timings: FrameTimings,
    pub classes_covered: Vec<InputClass>,
    /// Maximum latency of each input class in the idle phase, in [`ALL_INPUT_CLASSES`] order.
    pub idle_class_max_ns: ClassMaxima,
    /// As `idle_class_max_ns`, under load.
    pub loaded_class_max_ns: ClassMaxima,
    pub load_tasks_completed: u64,
    pub load_tasks_overlapped: u64,
}

impl GuiLatencyResult {
    /// Merge two [`LatencyReport`]s into a combined report preserving the true maximum.
    pub fn merge_reports(a: &LatencyReport, b: &LatencyReport) -> LatencyReport {
        let mut histogram = a.histogram;
        for (dst, src) in histogram.iter_mut().zip(b.histogram.iter()) {
            *dst += *src;
        }
        LatencyReport {
            events: a.events + b.events,
            max_ns: a.max_ns.max(b.max_ns),
            dropped: a.dropped + b.dropped,
            histogram,
        }
    }

    /// Full report text including the stage-1 latency report and per-phase breakdown.
    pub fn to_report_text(&self) -> String {
        format!(
            "{}{}",
            self.combined.to_text(),
            self.max_frame_timings.phases.to_report_lines()
        )
    }

    /// One-line human summary for terminal output.
    pub fn summary(&self) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let (sec_name, sec_ns) = self.max_frame_timings.max_section();
        let p = &self.max_frame_timings.phases;
        format!(
            "{} ({:?}) | {} | {} events | idle max {:.2} ms | loaded max {:.2} ms | max {:.2} ms | ui-section {} {:.2} ms | phases [ev {:.2} snap {:.2} ovl {:.2} scn {:.2} egui {:.2} pres {:.2}] ms | load tasks {} (overlapped {})",
            self.adapter,
            self.kind,
            self.board,
            self.combined.events,
            ms(self.idle.max_ns),
            ms(self.loaded.max_ns),
            ms(self.combined.max_ns),
            sec_name,
            ms(sec_ns),
            ms(p.event_handling_ns),
            ms(p.snapshot_access_ns),
            ms(p.overlay_build_ns),
            ms(p.scene_update_ns),
            ms(p.egui_layout_ns),
            ms(p.present_wait_ns),
            self.load_tasks_completed,
            self.load_tasks_overlapped,
        )
    }

    /// One `class-max NAME idle_ns N loaded_ns N` line per input class (`none`: no event).
    pub fn class_lines(&self) -> String {
        let ns = |v: Option<u64>| v.map_or_else(|| "none".to_owned(), |v| v.to_string());
        ALL_INPUT_CLASSES
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "class-max {c:?} idle_ns {} loaded_ns {}\n",
                    ns(self.idle_class_max_ns[i]),
                    ns(self.loaded_class_max_ns[i]),
                )
            })
            .collect()
    }

    /// Input classes that were not covered.
    pub fn missing_classes(&self) -> Vec<InputClass> {
        ALL_INPUT_CLASSES
            .iter()
            .copied()
            .filter(|c| !self.classes_covered.contains(c))
            .collect()
    }

    /// Verify non-timing invariants: all input classes covered and background load overlapped injection.
    pub fn check_non_timing(&self) -> Result<(), String> {
        let mut fails = Vec::new();
        let missing = self.missing_classes();
        if !missing.is_empty() {
            fails.push(format!(
                "only {}/{} input classes covered (missing: {:?})",
                self.classes_covered.len(),
                ALL_INPUT_CLASSES.len(),
                missing,
            ));
        }
        if self.load_tasks_overlapped == 0 {
            fails.push("no DRC or zone fill task overlapped input injection during loaded phase".into());
        }
        if fails.is_empty() {
            Ok(())
        } else {
            Err(fails.join("; "))
        }
    }

    /// Verify (on hardware GPU) the 5 ms maximum bound (REQ_UI_281, UIG-106).
    pub fn check_timing(&self) -> Result<(), String> {
        if self.kind != ticad_render::gpu::DeviceKind::Software && self.combined.max_ns > BUDGET_NS
        {
            return Err(format!(
                "max input-to-present latency {:.3} ms (idle {:.3} ms, loaded {:.3} ms) exceeds 5.000 ms (UIG-106)",
                self.combined.max_ns as f64 / 1e6,
                self.idle.max_ns as f64 / 1e6,
                self.loaded.max_ns as f64 / 1e6,
            ));
        }
        Ok(())
    }

    /// Verify event coverage, load execution, and (on hardware GPU) the 5 ms maximum bound (REQ_UI_281).
    pub fn check(&self) -> Result<(), String> {
        let mut fails = Vec::new();
        if let Err(e) = self.check_non_timing() {
            fails.push(e);
        }
        if let Err(e) = self.check_timing() {
            fails.push(e);
        }
        if fails.is_empty() {
            Ok(())
        } else {
            Err(fails.join("; "))
        }
    }

    /// Verify (on hardware GPU) that no instrumented UI-thread section exceeded 1 ms (UIG-107).
    pub fn check_ui_thread_1ms(&self) -> Result<(), String> {
        if self.kind == ticad_render::gpu::DeviceKind::Software {
            return Ok(());
        }
        for (name, ns) in self.max_frame_timings.sections() {
            if ns > FrameTimings::UI_SECTION_BUDGET_NS {
                return Err(format!(
                    "UI-thread section `{name}` took {:.3} ms (bound 1.000 ms, UIG-107)",
                    ns as f64 / 1e6
                ));
            }
        }
        Ok(())
    }
}

struct CountingTasks<'a> {
    inner: &'a dyn ticad_geom::par::TaskCtx,
    started: &'a std::sync::atomic::AtomicU64,
    completed: &'a std::sync::atomic::AtomicU64,
    in_flight: &'a std::sync::atomic::AtomicU64,
}

impl ticad_geom::par::TaskCtx for CountingTasks<'_> {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        use std::sync::atomic::Ordering;
        struct InFlightGuard<'g>(&'g std::sync::atomic::AtomicU64);
        impl Drop for InFlightGuard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::AcqRel);
            }
        }
        self.inner.run_tasks(n, &|i| {
            self.in_flight.fetch_add(1, Ordering::AcqRel);
            self.started.fetch_add(1, Ordering::Release);
            let _guard = InFlightGuard(self.in_flight);
            f(i);
            self.completed.fetch_add(1, Ordering::Release);
        });
    }
}

fn current_selection_items(shell: &crate::app::HeadlessShell) -> Vec<String> {
    if let Some(shared) = shell.shell.state.editor.shared_selection() {
        shared.with(|s| s.items().to_vec())
    } else {
        shell.shell.state.editor.selection.items().to_vec()
    }
}

fn find_clickable_board_point(
    shell: &mut crate::app::HeadlessShell,
    canvas_rect: egui::Rect,
    before_sel_items: &[String],
    t_ms: &mut u64,
) -> (egui::Pos2, egui::Modifiers) {
    let safe_rect = if canvas_rect.width() > 16.0 && canvas_rect.height() > 16.0 {
        canvas_rect.shrink(8.0)
    } else {
        canvas_rect
    };
    let vp = ticad_edit::view::ViewportSize::new(
        canvas_rect.width() as f64,
        canvas_rect.height() as f64,
    );
    let Some(snap) = shell.shell.state.snapshot.as_ref() else {
        return (canvas_rect.center(), egui::Modifiers::NONE);
    };

    let (app, _) = shell.shell.state.appearance_and_theme();
    let filter = shell.shell.state.editor.select_filter().get();
    let radius: ticad_model::Nm = 500_000;

    let to_screen = |pt: ticad_model::Point, view: &ticad_edit::view::ViewState| -> Option<egui::Pos2> {
        let sp = view.board_to_screen(pt, vp);
        let pos = egui::pos2(
            canvas_rect.left() + sp.x as f32,
            canvas_rect.top() + sp.y as f32,
        );
        safe_rect.contains(pos).then_some(pos)
    };
    let pick_uuid = |pt: ticad_model::Point| -> Option<String> {
        ticad_edit::pick::pick(pt, radius, &filter, &app, snap)
            .into_iter()
            .find(|c| !c.uuid.is_empty())
            .map(|c| c.uuid)
    };

    let view = &shell.shell.state.editor.view;
    let candidate_points = snap
        .board
        .footprints
        .iter()
        .map(|fp| fp.pos)
        .chain(snap.board.vias.iter().map(|v| v.pos));

    // Pass 1: find an on-screen, unobscured, pickable item not already selected.
    let mut any_on_screen: Option<egui::Pos2> = None;
    let mut any_off_screen_unselected: Option<ticad_model::Point> = None;
    for pt in candidate_points {
        if let Some(pos) = to_screen(pt, view) {
            let board_pt = view.screen_to_board(
                ticad_edit::view::ScreenPoint::new(
                    (pos.x - canvas_rect.left()) as f64,
                    (pos.y - canvas_rect.top()) as f64,
                ),
                vp,
            );
            let Some(uuid) = pick_uuid(board_pt) else {
                continue;
            };
            let is_selected = before_sel_items.contains(&uuid);
            if !is_selected {
                return (pos, egui::Modifiers::NONE);
            }
            if any_on_screen.is_none() {
                any_on_screen = Some(pos);
            }
        } else {
            let Some(uuid) = pick_uuid(pt) else {
                continue;
            };
            if !before_sel_items.contains(&uuid) && any_off_screen_unselected.is_none() {
                any_off_screen_unselected = Some(pt);
            }
        }
    }

    // Pass 2: if an unselected item exists off-screen, center the view on it so it is unobscured.
    if let Some(pt) = any_off_screen_unselected {
        shell.shell.state.editor.view.center = pt;
        *t_ms += 16;
        shell.render_frame(std::time::Duration::from_millis(*t_ms));
        return (canvas_rect.center(), egui::Modifiers::NONE);
    }

    // Pass 3: if all pickable items are already selected, Shift-click one to toggle it off.
    if let Some(pos) = any_on_screen {
        return (pos, egui::Modifiers::SHIFT);
    }

    (canvas_rect.center(), egui::Modifiers::NONE)
}

fn inject_all_input_classes(
    shell: &mut crate::app::HeadlessShell,
    canvas_rect: egui::Rect,
    t_ms: &mut u64,
    maxima: &mut ClassMaxima,
) -> Vec<InputClass> {
    use std::time::Duration;

    // Every event injected below is followed by a `note_class` for the class it belongs to.
    let mut seen = shell.shell.latency.probe().latencies().len();

    let mut classes_covered = Vec::with_capacity(ALL_INPUT_CLASSES.len());
    let mut record_class = |class: InputClass| {
        if !classes_covered.contains(&class) {
            classes_covered.push(class);
        }
    };
    let center = canvas_rect.center();

    // 1. PointerMove: verify pointer hover position updated.
    let move_pos = egui::pos2(center.x + 12.0, center.y - 8.0);
    *t_ms += 16;
    if shell.step_input(egui::Event::PointerMoved(move_pos), Duration::from_millis(*t_ms))
        && shell.egui_ctx().input(|i| i.pointer.hover_pos()) == Some(move_pos)
    {
        record_class(InputClass::PointerMove);
    }
    note_class(maxima, InputClass::PointerMove, shell.shell.latency.probe(), &mut seen);

    // 2. Click: click an unobscured pickable board item and verify selection/tool changed this round.
    let before_sel_items = current_selection_items(shell);
    let before_tool = shell.shell.state.active_tool.clone();
    let (click_pos, click_mods) =
        find_clickable_board_point(shell, canvas_rect, &before_sel_items, t_ms);
    *t_ms += 16;
    let down = shell.step_input(
        egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: click_mods,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let up = shell.step_input(
        egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: click_mods,
        },
        Duration::from_millis(*t_ms),
    );
    let after_sel_items = current_selection_items(shell);
    // On dense boards the click can land on overlapping items and open the overlap chooser
    // (REQ_UI_108): that is the click's visible response. Dismiss it with Escape, as a user
    // would, so it does not swallow the wheel and key events that follow.
    let chooser_opened = shell.shell.state.pick_menu.is_open();
    let click_effect = chooser_opened
        || after_sel_items != before_sel_items
        || shell.shell.state.active_tool != before_tool;
    if down && up && click_effect {
        record_class(InputClass::Click);
    }
    note_class(maxima, InputClass::Click, shell.shell.latency.probe(), &mut seen);
    if chooser_opened {
        for pressed in [true, false] {
            *t_ms += 16;
            shell.step_input(
                egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                Duration::from_millis(*t_ms),
            );
        }
        note_class(maxima, InputClass::Key, shell.shell.latency.probe(), &mut seen);
    }

    // 3. Drag (middle-button pan): verify view center changed.
    let before_center = shell.shell.state.editor.view.center;
    *t_ms += 16;
    let d1 = shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Middle,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let d2 = shell.step_input(
        egui::Event::PointerMoved(egui::pos2(center.x + 20.0, center.y + 14.0)),
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let d3 = shell.step_input(
        egui::Event::PointerButton {
            pos: egui::pos2(center.x + 20.0, center.y + 14.0),
            button: egui::PointerButton::Middle,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    if d1 && d2 && d3 && shell.shell.state.editor.view.center != before_center {
        record_class(InputClass::Drag);
    }
    note_class(maxima, InputClass::Drag, shell.shell.latency.probe(), &mut seen);

    // 4. Wheel (zoom): verify view zoom scale changed.
    let before_zoom = shell.shell.state.editor.view.nm_per_px;
    *t_ms += 16;
    if shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
        Duration::from_millis(*t_ms),
    ) && (shell.shell.state.editor.view.nm_per_px - before_zoom).abs() > f64::EPSILON
    {
        record_class(InputClass::Wheel);
    }
    note_class(maxima, InputClass::Wheel, shell.shell.latency.probe(), &mut seen);

    // 5. Key: press Home (view.fit) and verify view state changed.
    let before_view = shell.shell.state.editor.view.clone();
    *t_ms += 16;
    let k1 = shell.step_input(
        egui::Event::Key {
            key: egui::Key::Home,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let k2 = shell.step_input(
        egui::Event::Key {
            key: egui::Key::Home,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    if k1 && k2 && shell.shell.state.editor.view != before_view {
        record_class(InputClass::Key);
    }
    note_class(maxima, InputClass::Key, shell.shell.latency.probe(), &mut seen);

    // 6. PaletteKeystroke: open palette and filter to view.zoom_in, verifying palette state & query.
    *t_ms += 16;
    let p_open = shell.step_input(
        egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let p_type = shell.step_input(
        egui::Event::Text("view.zoom_in".to_owned()),
        Duration::from_millis(*t_ms),
    );
    if p_open
        && p_type
        && shell.shell.palette.is_open()
        && shell.shell.palette.query() == "view.zoom_in"
        && !shell.shell.palette.matches().is_empty()
    {
        record_class(InputClass::PaletteKeystroke);
    }
    note_class(maxima, InputClass::PaletteKeystroke, shell.shell.latency.probe(), &mut seen);

    // 8. CommandStart: execute the filtered palette command with Enter and verify palette closed + command ran.
    let before_view = shell.shell.state.editor.view.clone();
    *t_ms += 16;
    if shell.step_input(
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    ) && !shell.shell.palette.is_open()
        && shell.shell.state.editor.view != before_view
    {
        record_class(InputClass::CommandStart);
    }
    note_class(maxima, InputClass::CommandStart, shell.shell.latency.probe(), &mut seen);

    // 7. PanelEdit: focus the Search panel filter box, type "R", then Backspace, verifying filter text changes.
    if let Some(filter_id) = shell
        .shell
        .workspace
        .panel::<crate::panels::search::SearchPanel>("search")
        .map(|p| p.filter_input_id())
    {
        shell.egui_ctx().memory_mut(|m| m.request_focus(filter_id));
    }
    *t_ms += 16;
    let pe1 = shell.step_input(
        egui::Event::Text("R".to_owned()),
        Duration::from_millis(*t_ms),
    );
    let after_type = shell
        .shell
        .workspace
        .panel::<crate::panels::search::SearchPanel>("search")
        .map(|p| p.active_filter().to_owned());
    *t_ms += 16;
    let pe2 = shell.step_input(
        egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    let after_bs = shell
        .shell
        .workspace
        .panel::<crate::panels::search::SearchPanel>("search")
        .map(|p| p.active_filter().to_owned());
    if pe1 && pe2 && after_type.as_deref() == Some("R") && after_bs.as_deref() == Some("") {
        record_class(InputClass::PanelEdit);
    }
    note_class(maxima, InputClass::PanelEdit, shell.shell.latency.probe(), &mut seen);
    classes_covered
}

/// Run the GUI input-latency benchmark on `board` (idle and under full DRC + zone fill load).
pub fn run_gui_latency(
    board: Option<&Path>,
    cfg: &GuiLatencyConfig,
) -> Result<GuiLatencyResult, String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let jobs = Arc::new(ticad_core::jobs::Jobs::new(cfg.threads.max(1)));
    let mut shell = crate::app::HeadlessShell::new_with_adapter_and_jobs(
        board.map(Path::to_path_buf),
        cfg.size,
        cfg.prefer_adapter.as_deref(),
        jobs.clone(),
    )
    .map_err(|e| e.to_string())?;

    // Open the Search panel and wait briefly for its table model to load so PanelEdit targets
    // the live filter TextEdit widget.
    let _ = shell.shell.workspace.show_panel("search");
    shell.render_initial();
    let mut t_ms = 100u64;
    for _ in 0..200 {
        if shell
            .shell
            .workspace
            .panel::<crate::panels::search::SearchPanel>("search")
            .is_some_and(|p| p.is_loaded())
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        t_ms += 16;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(1.0, 1.0)),
            Duration::from_millis(t_ms),
        );
    }
    shell.wait_gpu();
    shell.reset_max_frame_timings();
    shell.shell.latency.reset();

    let canvas_rect = shell
        .regions()
        .canvas
        .ok_or_else(|| "canvas region missing after initial render".to_owned())?;
    let mut classes_covered = ALL_INPUT_CLASSES.to_vec();

    // Idle phase.
    let mut idle_class_max_ns = ClassMaxima::default();
    for _ in 0..cfg.rounds.max(1) {
        let round_classes =
            inject_all_input_classes(&mut shell, canvas_rect, &mut t_ms, &mut idle_class_max_ns);
        classes_covered.retain(|c| round_classes.contains(c));
    }
    shell.wait_gpu();
    let idle = shell.shell.latency.report();

    // Loaded phase: saturate the app's own worker pool with full DRC and zone fill.
    let snap = shell
        .shell
        .state
        .snapshot
        .clone()
        .ok_or_else(|| "board snapshot not loaded".to_owned())?;
    let idx = snap
        .index()
        .cloned()
        .unwrap_or_else(|| Arc::new(ticad_geom::CopperIndex::build(&snap.board)));

    let jobs = shell.shell.state.jobs();
    let pool_threads = jobs.threads().max(1);
    let stop = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicU64::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let in_flight = Arc::new(AtomicU64::new(0));
    let load: Vec<_> = (0..pool_threads)
        .map(|k| {
            let (b, idx, stop, started, completed, in_flight) = (
                snap.board.clone(),
                idx.clone(),
                stop.clone(),
                started.clone(),
                completed.clone(),
                in_flight.clone(),
            );
            jobs.spawn(
                ticad_core::jobs::JobClass::Foreground,
                format!("gui-latency-load-{k}"),
                move |ctx| {
                    let tasks = ctx.tasks();
                    let counting = CountingTasks {
                        inner: &tasks,
                        started: &started,
                        completed: &completed,
                        in_flight: &in_flight,
                    };
                    while !stop.load(Ordering::Relaxed) && !ctx.cancelled() {
                        drop(ticad_drc::run_in(
                            &b,
                            &idx,
                            &ticad_drc::DrcOptions::default(),
                            &counting,
                        ));
                        drop(ticad_zone::fill_all_in(&b, &counting));
                    }
                },
            )
        })
        .collect();

    // Wait until the worker pool has started at least one task before starting input injection.
    for _ in 0..500 {
        if started.load(Ordering::Acquire) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    shell.shell.latency.reset();
    let tasks_before_inject = completed.load(Ordering::Acquire);
    let started_before_inject = started.load(Ordering::Acquire);
    let in_flight_at_start = in_flight.load(Ordering::Acquire);
    let mut loaded_class_max_ns = ClassMaxima::default();
    for _ in 0..cfg.rounds.max(1) {
        let round_classes =
            inject_all_input_classes(&mut shell, canvas_rect, &mut t_ms, &mut loaded_class_max_ns);
        classes_covered.retain(|c| round_classes.contains(c));
    }
    shell.wait_gpu();
    let tasks_after_inject = completed.load(Ordering::Acquire);
    let started_after_inject = started.load(Ordering::Acquire);
    let in_flight_at_end = in_flight.load(Ordering::Acquire);
    let loaded = shell.shell.latency.report();

    stop.store(true, Ordering::Relaxed);
    for h in load {
        let _ = h.recv();
    }

    let load_tasks_completed = tasks_after_inject.saturating_sub(tasks_before_inject);
    let started_during = started_after_inject.saturating_sub(started_before_inject);
    let load_tasks_overlapped = (in_flight_at_start + started_during)
        .max(load_tasks_completed)
        .max(in_flight_at_end);

    let combined = GuiLatencyResult::merge_reports(&idle, &loaded);
    let max_frame_timings = shell.max_frame_timings();
    let board_name = board
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "<empty>".to_owned());

    Ok(GuiLatencyResult {
        board: board_name,
        adapter: shell.adapter_name().to_owned(),
        kind: shell.adapter_kind(),
        idle,
        loaded,
        combined,
        max_frame_timings,
        classes_covered,
        idle_class_max_ns,
        loaded_class_max_ns,
        load_tasks_completed,
        load_tasks_overlapped,
    })
}

thread_local! {
    static UI_ITEMS_VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Record `n` board items visited on the UI thread during the current frame (T3.195).
///
/// The counter is opt-in: only call sites that call this are counted, so
/// `no_board_sized_work_on_ui_thread` bounds the board-sized loops that are instrumented (the
/// overlay providers' synchronous paths and the first-frame scene build and upload), not every
/// loop the UI thread could run. A new loop over board items on the UI thread must record its
/// visits here; the hardware latency run (`refboard_input_latency_within_bound`) is the
/// end-to-end check for anything the counter misses.
#[inline]
pub(crate) fn record_ui_item_visit(n: usize) {
    UI_ITEMS_VISITED.with(|c| c.set(c.get().saturating_add(n)));
}

/// Reset the per-frame UI-thread board-item visit counter.
pub fn reset_ui_item_visits() {
    UI_ITEMS_VISITED.with(|c| c.set(0));
}

/// Read the number of board items visited on the UI thread since the last reset.
pub fn ui_item_visits() -> usize {
    UI_ITEMS_VISITED.with(std::cell::Cell::get)
}

thread_local! {
    static FONT_TEXTURE_UPLOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Record one upload to egui's font texture (glyphs rasterised since the last frame).
#[inline]
pub(crate) fn record_font_texture_upload() {
    FONT_TEXTURE_UPLOADS.with(|c| c.set(c.get().saturating_add(1)));
}

/// Reset the count of font texture uploads made on this thread.
pub fn reset_font_texture_uploads() {
    FONT_TEXTURE_UPLOADS.with(|c| c.set(0));
}

/// Font texture uploads made on this thread since the last reset (T3.200).
pub fn font_texture_uploads() -> usize {
    FONT_TEXTURE_UPLOADS.with(std::cell::Cell::get)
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

    // Infrastructure test, no requirement (T3.195: UI thread must not scan board-sized lists per input).
    // It counts only the call sites that record their visits (see `record_ui_item_visit`).
    #[test]
    fn no_board_sized_work_on_ui_thread() {
        use ticad_model::{Board, LayerId, NetId, Point, Track, TrackGeom};

        let mut board = Board::new();
        board.nets = vec![String::new(), "NET1".to_owned()].into();
        for i in 0..200_000i64 {
            let x = (i % 500) * 200_000;
            let y = (i / 500) * 200_000;
            board.tracks.push(Track {
                uuid: format!("t-{i}"),
                layer: LayerId::F_CU,
                width: 150_000,
                net: NetId(1),
                locked: false,
                geom: TrackGeom::Segment {
                    a: Point::new(x, y),
                    b: Point::new(x + 100_000, y),
                },
            });
        }
        let mut engine = ticad_engine::Engine::new();
        let session = ticad_core::Session::from_board(board);
        engine.session = Some(session);

        let mut shell =
            crate::app::HeadlessShell::new_with_engine(engine, [1024, 720]).expect("shell starts");
        shell.render_initial();

        // Enable labels and Net hover mode so both LabelsProvider and HoverProvider::Net are active.
        shell.shell.state.label_settings.set(crate::overlays::LabelSettings {
            track_nets: true,
            pad_nets: true,
            via_nets: true,
            pad_numbers: true,
            via_spans: true,
        });
        shell.shell.state.hover_settings.set(crate::overlays::HoverSettings {
            enabled: true,
            mode: crate::overlays::HoverHighlightMode::Net,
            card_enabled: true,
            max_net_items: crate::overlays::hover::DEFAULT_MAX_NET_OUTLINES,
        });

        let events = [
            egui::Event::PointerMoved(egui::pos2(512.0, 360.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
            egui::Event::PointerButton {
                pos: egui::pos2(512.0, 360.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ];

        for (idx, ev) in events.into_iter().enumerate() {
            reset_ui_item_visits();
            let presented =
                shell.step_input(ev, std::time::Duration::from_millis(100 + idx as u64 * 16));
            assert!(presented);
            if idx == 0 {
                let hovered = shell
                    .shell
                    .state
                    .hover_tracker
                    .with_lock(|tr| tr.target.as_ref().map(|c| c.kind));
                assert_eq!(
                    hovered,
                    Some(ticad_model::item::ItemKind::Track),
                    "pointer at (512, 360) must hover a track so HoverProvider::Net runs"
                );
            }
            let visited = ui_item_visits();
            assert!(
                visited <= 16_384,
                "input {idx} visited {visited} board items on UI thread (must be bounded <= 16384, not 200000)"
            );
        }
    }
}
