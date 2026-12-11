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
    pub load_tasks_completed: u64,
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

    /// One-line human summary for terminal output.
    pub fn summary(&self) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let (sec_name, sec_ns) = self.max_frame_timings.max_section();
        format!(
            "{} ({:?}) | {} | {} events | idle max {:.2} ms | loaded max {:.2} ms | max {:.2} ms | ui-section {} {:.2} ms | load tasks {}",
            self.adapter,
            self.kind,
            self.board,
            self.combined.events,
            ms(self.idle.max_ns),
            ms(self.loaded.max_ns),
            ms(self.combined.max_ns),
            sec_name,
            ms(sec_ns),
            self.load_tasks_completed,
        )
    }

    /// Verify event coverage, load execution, and (on hardware GPU) the 5 ms maximum bound (REQ_UI_281).
    pub fn check(&self) -> Result<(), String> {
        let mut fails = Vec::new();
        if self.classes_covered.len() != ALL_INPUT_CLASSES.len() {
            fails.push(format!(
                "only {}/{} input classes covered",
                self.classes_covered.len(),
                ALL_INPUT_CLASSES.len()
            ));
        }
        if self.load_tasks_completed == 0 {
            fails.push("no DRC or zone fill task finished during loaded phase".into());
        }
        if self.kind != ticad_render::gpu::DeviceKind::Software && self.combined.max_ns > BUDGET_NS
        {
            fails.push(format!(
                "max input-to-present latency {:.3} ms (idle {:.3} ms, loaded {:.3} ms) exceeds 5.000 ms (UIG-106)",
                self.combined.max_ns as f64 / 1e6,
                self.idle.max_ns as f64 / 1e6,
                self.loaded.max_ns as f64 / 1e6,
            ));
        }
        if fails.is_empty() {
            Ok(())
        } else {
            Err(fails.join("; "))
        }
    }

    /// Verify (on hardware GPU) that no instrumented engine-facing UI-thread section exceeded 1 ms (UIG-107)
    /// and that `ui` layout stayed within the 5 ms frame budget.
    pub fn check_ui_thread_1ms(&self) -> Result<(), String> {
        if self.kind == ticad_render::gpu::DeviceKind::Software {
            return Ok(());
        }
        for (name, ns) in self.max_frame_timings.engine_sections() {
            if ns > FrameTimings::UI_SECTION_BUDGET_NS {
                return Err(format!(
                    "UI-thread section `{name}` took {:.3} ms (bound 1.000 ms, UIG-107)",
                    ns as f64 / 1e6
                ));
            }
        }
        if self.max_frame_timings.ui_ns > BUDGET_NS {
            return Err(format!(
                "UI-thread section `ui` took {:.3} ms (bound 5.000 ms, UIG-106)",
                self.max_frame_timings.ui_ns as f64 / 1e6
            ));
        }
        Ok(())
    }
}

struct CountingTasks<'a> {
    inner: &'a dyn ticad_geom::par::TaskCtx,
    completed: &'a std::sync::atomic::AtomicU64,
}

impl ticad_geom::par::TaskCtx for CountingTasks<'_> {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        self.inner.run_tasks(n, &|i| {
            f(i);
            self.completed
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
    }
}

fn inject_all_input_classes(
    shell: &mut crate::app::HeadlessShell,
    canvas_rect: egui::Rect,
    t_ms: &mut u64,
    classes_covered: &mut Vec<InputClass>,
) {
    use std::time::Duration;

    let mut record_class = |class: InputClass, _shell: &crate::app::HeadlessShell| {
        if !classes_covered.contains(&class) {
            classes_covered.push(class);
        }
    };
    let center = canvas_rect.center();

    // 1. PointerMove
    *t_ms += 16;
    if shell.step_input(
        egui::Event::PointerMoved(egui::pos2(center.x + 12.0, center.y - 8.0)),
        Duration::from_millis(*t_ms),
    ) {
        record_class(InputClass::PointerMove, shell);
    }

    // 2. Click
    *t_ms += 16;
    let down = shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    *t_ms += 16;
    let up = shell.step_input(
        egui::Event::PointerButton {
            pos: center,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    if down && up {
        record_class(InputClass::Click, shell);
    }

    // 3. Drag (middle-button pan)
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
    if d1 && d2 && d3 {
        record_class(InputClass::Drag, shell);
    }

    // 4. Wheel (zoom)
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
    ) {
        record_class(InputClass::Wheel, shell);
    }

    // 5. Key
    *t_ms += 16;
    let k1 = shell.step_input(
        egui::Event::Key {
            key: egui::Key::Escape,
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
            key: egui::Key::Escape,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(*t_ms),
    );
    if k1 && k2 {
        record_class(InputClass::Key, shell);
    }

    // 6. PaletteKeystroke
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
        egui::Event::Text("view.fit".to_owned()),
        Duration::from_millis(*t_ms),
    );
    if p_open && p_type {
        record_class(InputClass::PaletteKeystroke, shell);
    }

    // 8. CommandStart (execute the filtered palette command with Enter)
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
    ) {
        record_class(InputClass::CommandStart, shell);
    }

    // 7. PanelEdit (type into the visible Search panel filter box, then backspace)
    *t_ms += 16;
    let pe1 = shell.step_input(
        egui::Event::Text("R".to_owned()),
        Duration::from_millis(*t_ms),
    );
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
    if pe1 && pe2 {
        record_class(InputClass::PanelEdit, shell);
    }
}

/// Run the GUI input-latency benchmark on `board` (idle and under full DRC + zone fill load).
pub fn run_gui_latency(
    board: Option<&Path>,
    cfg: &GuiLatencyConfig,
) -> Result<GuiLatencyResult, String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let mut shell = crate::app::HeadlessShell::new_with_adapter(
        board.map(Path::to_path_buf),
        cfg.size,
        cfg.prefer_adapter.as_deref(),
    )
    .map_err(|e| e.to_string())?;

    // Open the Search panel so PanelEdit targets a live docked panel widget.
    let _ = shell.shell.workspace.show_panel("search");
    shell.render_initial();
    shell.wait_gpu();
    shell.reset_max_frame_timings();
    shell.shell.latency.reset();

    let canvas_rect = shell
        .regions()
        .canvas
        .ok_or_else(|| "canvas region missing after initial render".to_owned())?;
    let mut t_ms = 100u64;
    let mut classes_covered = Vec::with_capacity(ALL_INPUT_CLASSES.len());

    // Idle phase.
    for _ in 0..cfg.rounds.max(1) {
        inject_all_input_classes(&mut shell, canvas_rect, &mut t_ms, &mut classes_covered);
    }
    shell.wait_gpu();
    let idle = shell.shell.latency.report();

    // Loaded phase: saturate worker pool with full DRC and zone fill.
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

    let threads = cfg.threads.max(1);
    let jobs = ticad_core::jobs::Jobs::new(threads);
    let stop = Arc::new(AtomicBool::new(false));
    let completed = Arc::new(AtomicU64::new(0));
    let load: Vec<_> = (0..threads)
        .map(|k| {
            let (b, idx, stop, completed) = (
                snap.board.clone(),
                idx.clone(),
                stop.clone(),
                completed.clone(),
            );
            jobs.spawn(
                ticad_core::jobs::JobClass::Foreground,
                format!("gui-latency-load-{k}"),
                move |ctx| {
                    let tasks = ctx.tasks();
                    let counting = CountingTasks {
                        inner: &tasks,
                        completed: &completed,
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

    // Give the worker pool a moment to spin up DRC/zone tasks before injecting inputs.
    std::thread::sleep(Duration::from_millis(5));
    shell.shell.latency.reset();
    for _ in 0..cfg.rounds.max(1) {
        inject_all_input_classes(&mut shell, canvas_rect, &mut t_ms, &mut classes_covered);
    }
    shell.wait_gpu();
    let loaded = shell.shell.latency.report();

    stop.store(true, Ordering::Relaxed);
    for h in load {
        let _ = h.recv();
    }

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
        load_tasks_completed: completed.load(Ordering::Relaxed),
    })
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
