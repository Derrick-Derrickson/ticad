//! Status bar and non-modal message bar API (T2.006, ARCH_UI_013, UIG-015, UIG-024,
//! UIG-110, UIG-113 to UIG-116, UIG-133).

use std::time::{Duration, Instant};

use egui::{
    Align, CornerRadius, Frame, Layout, Margin, ProgressBar, Rect, RichText, Stroke, Ui, UiBuilder,
    Vec2,
};
use ticad_core::jobs::JobInfo;
use ticad_edit::state::{EditorState, RuleMode};
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};

use crate::tokens::Tokens;
use crate::widgets::fields::format_length_readout;

/// Default duration for transient status-bar messages (UIG-113 level 2).
const TRANSIENT_MESSAGE_TTL: Duration = Duration::from_secs(5);

/// Background job progress shown in the status bar (UIG-110).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobProgress {
    pub key: String,
    pub title: String,
    pub progress: Option<(usize, usize)>,
    pub cancelled: bool,
}

impl From<&JobInfo> for JobProgress {
    fn from(info: &JobInfo) -> Self {
        Self {
            key: info.key.clone(),
            title: info.title.clone(),
            progress: info.progress,
            cancelled: info.cancelled,
        }
    }
}

/// A brief status-bar message (UIG-113 level 2).
#[derive(Clone, Debug)]
pub struct TransientMessage {
    pub text: String,
    pub expires_at: Instant,
}

/// Event emitted when the user interacts with the status bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusBarEvent {
    CancelJob { key: String },
    NextUnrouted,
}

/// Status bar fields state and renderer (ARCH_UI_013, UIG-015).
#[derive(Clone, Debug)]
pub struct StatusBarState {
    /// Cursor coordinates in display space (readout origin and Y-axis direction already applied).
    pub cursor: Option<Point>,
    /// Relative cursor delta in display space (relative origin and Y-axis direction already applied).
    pub delta: Option<Point>,
    pub grid: Option<Nm>,
    pub grid_hidden: bool,
    pub zoom_pct: Option<f64>,
    pub layer: Option<String>,
    pub units: LengthUnit,
    pub polar_coords: bool,
    pub mode: Option<String>,
    pub tool_hint: Option<String>,
    pub rule_mode: RuleMode,
    pub selection_filter: Option<String>,
    pub pending_keys: Option<String>,
    pub unrouted_count: Option<usize>,
    pub hover_info: Option<String>,
    pub live_indicator: Option<String>,
    pub journal_bytes: Option<u64>,
    pub software_renderer: bool,
    pub transient: Option<TransientMessage>,
    pub jobs: Vec<JobProgress>,
    pub show_menubar_hint: bool,
}

impl Default for StatusBarState {
    fn default() -> Self {
        Self {
            cursor: None,
            delta: None,
            grid: None,
            grid_hidden: false,
            zoom_pct: None,
            layer: None,
            units: LengthUnit::Mm,
            polar_coords: false,
            mode: None,
            tool_hint: None,
            rule_mode: RuleMode::default(),
            selection_filter: None,
            pending_keys: None,
            unrouted_count: None,
            hover_info: None,
            live_indicator: None,
            journal_bytes: None,
            software_renderer: false,
            transient: None,
            jobs: Vec::new(),
            show_menubar_hint: false,
        }
    }
}

impl StatusBarState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Update status fields from headless [`EditorState`] and current view/cursor values.
    pub fn update_from_editor(
        &mut self,
        editor: &EditorState,
        cursor: Option<Point>,
        grid: Option<Nm>,
        zoom_pct: Option<f64>,
        layer: Option<&str>,
        units: LengthUnit,
    ) {
        self.cursor = cursor;
        self.grid = grid;
        self.zoom_pct = zoom_pct;
        self.layer = layer.map(str::to_owned);
        self.units = units;
        self.mode = editor.active_tool().map(|t| crate::i18n::tool_title(t.title()));
        self.tool_hint = editor.status_hint().map(|h| crate::i18n::tool_hint(&h));
        self.rule_mode = editor.rule_mode();
        self.selection_filter =
            crate::panels::select_filter::summarize_filter(&editor.select_filter().get());
    }

    /// Replace the displayed background jobs from `ticad_core::jobs::Jobs::list`.
    pub fn sync_from_jobs(&mut self, infos: &[JobInfo]) {
        self.jobs = infos.iter().map(JobProgress::from).collect();
    }

    /// Set the displayed background jobs directly.
    pub fn set_jobs(&mut self, jobs: Vec<JobProgress>) {
        self.jobs = jobs;
    }

    /// Show a one-sentence transient status message for 5 seconds (UIG-113 level 2).
    pub fn set_transient(&mut self, text: impl Into<String>) {
        self.set_transient_for(text, TRANSIENT_MESSAGE_TTL);
    }

    /// Show a one-sentence transient status message for `ttl`.
    pub fn set_transient_for(&mut self, text: impl Into<String>, ttl: Duration) {
        self.transient = Some(TransientMessage {
            text: text.into(),
            expires_at: Instant::now() + ttl,
        });
    }

    /// Clear any expired transient message; returns `true` if one was cleared.
    pub fn expire_transient(&mut self, now: Instant) -> bool {
        if let Some(msg) = &self.transient
            && now >= msg.expires_at
        {
            self.transient = None;
            return true;
        }
        false
    }

    /// Render the status bar left-to-right with fixed-width fields (UIG-015).
    pub fn show(&mut self, ui: &mut Ui, tokens: &Tokens) -> Vec<StatusBarEvent> {
        let now = Instant::now();
        self.expire_transient(now);
        let mut events = Vec::new();

        let cursor_font = status_mono_font(tokens);
        // 1. Cursor position
        let cursor_text = crate::status_fields::format_cursor_readout(self.cursor, self.units);
        let longest_cursor = crate::status_fields::format_cursor_readout(
            Some(Point::new(-100_000_000, -100_000_000)),
            self.units,
        );
        let cursor_empty = crate::status_fields::format_cursor_readout(None, self.units);
        let cursor_width = measure_font_width(ui, tokens, &longest_cursor, &cursor_font)
            .max(measure_font_width(ui, tokens, &cursor_empty, &cursor_font))
            .max(measure_font_width(ui, tokens, &cursor_text, &cursor_font))
            .ceil();

        // 2. Relative position (dx, dy, dist or polar R, angle); reserve delta cell even when inactive (UIG-015)
        let delta_text = crate::status_fields::format_relative_readout(
            self.delta,
            self.units,
            self.polar_coords,
        );
        let longest_delta = crate::status_fields::format_relative_readout(
            Some(Point::new(-100_000_000, -100_000_000)),
            self.units,
            self.polar_coords,
        );
        let delta_width = measure_font_width(ui, tokens, &longest_delta, &cursor_font)
            .max(measure_font_width(ui, tokens, &delta_text, &cursor_font))
            .ceil();

        // 3. Active grid
        let grid_off = crate::tr!(
            "status-grid-off",
            context: "Status bar label when snap grid is disabled"
        );
        let grid_text = match (self.grid, self.grid_hidden) {
            (Some(g), true) => crate::tr!(
                "status-grid-hidden",
                context: "Active snap grid spacing in the status bar when grid is hidden",
                grid = format_length_readout(g, self.units)
            ),
            (Some(g), false) => crate::tr!(
                "status-grid",
                context: "Active snap grid spacing in the status bar",
                grid = format_length_readout(g, self.units)
            ),
            (None, _) => grid_off.clone(),
        };
        let longest_grid = if self.grid_hidden {
            crate::tr!(
                "status-grid-hidden",
                context: "Active snap grid spacing in the status bar when grid is hidden",
                grid = format_length_readout(25_400_000, self.units)
            )
        } else {
            crate::tr!(
                "status-grid",
                context: "Active snap grid spacing in the status bar",
                grid = format_length_readout(25_400_000, self.units)
            )
        };
        let grid_width = measure_font_width(ui, tokens, &longest_grid, &cursor_font)
            .max(measure_font_width(ui, tokens, &grid_off, &cursor_font))
            .max(measure_font_width(ui, tokens, &grid_text, &cursor_font))
            .ceil();

        // 4. Zoom
        let zoom_text = match self.zoom_pct {
            Some(z) => format!("{z:.0} %"),
            None => String::new(),
        };
        let zoom_width = measure_font_width(ui, tokens, "10000 %", &cursor_font)
            .max(measure_font_width(ui, tokens, &zoom_text, &cursor_font))
            .ceil();

        // 5. Active layer (size from all standard layer display names in the current locale)
        let layer_text = self.layer.as_deref().unwrap_or("--").to_owned();
        let mut layer_max = measure_small_width(ui, tokens, "--")
            .max(measure_small_width(ui, tokens, &layer_text));
        for id in (0..=38).map(LayerId).chain([LayerId::inner(30), LayerId::user(45)]) {
            let name = crate::panels::layers::layer_display_name_for_id(id);
            layer_max = layer_max.max(measure_small_width(ui, tokens, &name));
        }
        let layer_width = layer_max.ceil();

        // 6. Unit system (size from all unit suffixes)
        let units_text = self.units.suffix().to_owned();
        let units_max = [
            LengthUnit::Mm,
            LengthUnit::Mil,
            LengthUnit::In,
            LengthUnit::Um,
        ]
        .iter()
        .map(|u| measure_small_width(ui, tokens, u.suffix()))
        .fold(0.0_f32, f32::max);
        let units_width = units_max.ceil();

        // 7. Active tool / mode (size from all Tool::title() values in ticad-edit plus default)
        let mode_select = crate::tr!(
            "status-mode-select",
            context: "Default active tool or mode label in the status bar when no tool is active"
        );
        let mode_text = match &self.mode {
            Some(m) => m.clone(),
            None => mode_select.clone(),
        };
        let mode_max = ticad_edit::tools::ALL_TOOL_TITLES
            .iter()
            .map(|t| crate::i18n::tool_title(t))
            .chain(std::iter::once(mode_select.clone()))
            .map(|t| measure_small_width(ui, tokens, &t))
            .fold(0.0_f32, f32::max)
            .max(measure_small_width(ui, tokens, &mode_text));
        let mode_width = mode_max.ceil();

        // Online DRC mode indicator (REQ_RUL_172)
        let drc_block = crate::tr!(
            "status-drc-block",
            context: "Online DRC mode indicator in the status bar when violations block the edit"
        );
        let drc_highlight = crate::tr!(
            "status-drc-highlight",
            context: "Online DRC mode indicator in the status bar when violations are highlighted"
        );
        let drc_ignore = crate::tr!(
            "status-drc-ignore",
            context: "Online DRC mode indicator in the status bar when violations are ignored"
        );
        let drc_width = measure_small_width(ui, tokens, &drc_block)
            .max(measure_small_width(ui, tokens, &drc_highlight))
            .max(measure_small_width(ui, tokens, &drc_ignore))
            .ceil();
        let drc_text = match self.rule_mode {
            RuleMode::Block => drc_block,
            RuleMode::Highlight => drc_highlight,
            RuleMode::Ignore => drc_ignore,
        };

        enum CellFont {
            Small,
            SmallMono,
        }

        enum LeftItem {
            Fixed {
                width: f32,
                text: String,
                font: CellFont,
                drop_priority: u8,
            },
            SelectionFilter { width: f32, text: String },
            PendingKeys { width: f32, text: String },
            Unrouted { width: f32, count: usize },
        }

        impl LeftItem {
            fn width(&self) -> f32 {
                match self {
                    Self::Fixed { width, .. }
                    | Self::SelectionFilter { width, .. }
                    | Self::PendingKeys { width, .. }
                    | Self::Unrouted { width, .. } => *width,
                }
            }

            /// Drop priority when horizontal space runs out (lowest dropped first).
            fn drop_priority(&self) -> u8 {
                match self {
                    Self::Unrouted { .. } => 0,
                    Self::SelectionFilter { .. } => 1,
                    Self::PendingKeys { .. } => 2,
                    Self::Fixed { drop_priority, .. } => *drop_priority,
                }
            }
        }

        let delta_drop_priority = if delta_text.is_empty() { 1 } else { 7 };
        let mut left_items = vec![
            LeftItem::Fixed { width: cursor_width, text: cursor_text, font: CellFont::SmallMono, drop_priority: 10 },
            LeftItem::Fixed { width: delta_width, text: delta_text, font: CellFont::SmallMono, drop_priority: delta_drop_priority },
            LeftItem::Fixed { width: grid_width, text: grid_text, font: CellFont::SmallMono, drop_priority: 3 },
            LeftItem::Fixed { width: zoom_width, text: zoom_text, font: CellFont::SmallMono, drop_priority: 8 },
            LeftItem::Fixed { width: layer_width, text: layer_text, font: CellFont::Small, drop_priority: 6 },
            LeftItem::Fixed { width: units_width, text: units_text, font: CellFont::Small, drop_priority: 9 },
            LeftItem::Fixed { width: mode_width, text: mode_text, font: CellFont::Small, drop_priority: 5 },
            LeftItem::Fixed { width: drc_width, text: drc_text, font: CellFont::Small, drop_priority: 4 },
        ];

        if let Some(summary) = &self.selection_filter {
            let w = measure_small_width(ui, tokens, summary).ceil() + 2.0;
            left_items.push(LeftItem::SelectionFilter {
                width: w,
                text: summary.clone(),
            });
        }
        if let Some(keys) = &self.pending_keys {
            let w = measure_mono_width(ui, tokens, keys).ceil() + 2.0;
            left_items.push(LeftItem::PendingKeys {
                width: w,
                text: keys.clone(),
            });
        }
        if let Some(unrouted) = self.unrouted_count {
            let unrouted_text = crate::tr!(
                "status-unrouted",
                context: "Number of unrouted nets shown in the status bar",
                count = unrouted
            );
            let w = measure_small_width(ui, tokens, &unrouted_text).ceil() + 2.0;
            left_items.push(LeftItem::Unrouted {
                width: w,
                count: unrouted,
            });
        }

        let spacing = tokens.space_s;
        let cell_spacing = tokens.space_s;
        let mut journal_text = self.journal_bytes.map(format_journal_size);
        let mut sw_text = if self.software_renderer {
            Some(crate::tr!(
                "status-software-renderer",
                context: "Status bar indicator when running with a software GPU renderer"
            ))
        } else {
            None
        };
        let cancel_label = if self.jobs.iter().any(|j| !j.cancelled) {
            Some(crate::tr!(
                "status-job-cancel",
                context: "Button in the status bar to cancel a running background job"
            ))
        } else {
            None
        };

        let total_width = ui.available_width().max(1.0);
        let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_width, tokens.row), egui::Sense::hover());

        // If an active tool hint's whole text does not fit, drop non-fixed right-side diagnostic
        // indicators (Software renderer, Journal size) and non-fixed Unrouted before eliding
        // trailing hint parts, while keeping all fixed cells intact.
        let whole_hint_needed = if self.transient.is_none() {
            self.tool_hint
                .as_deref()
                .filter(|h| !h.is_empty())
                .map(|h| measure_small_width(ui, tokens, h).ceil() + cell_spacing)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let left_needed = |items: &[LeftItem]| -> f32 {
            items.iter().map(LeftItem::width).sum::<f32>()
                + cell_spacing * items.len().saturating_sub(1) as f32
        };
        if whole_hint_needed > 0.0 && self.live_indicator.is_none() && self.jobs.is_empty() {
            let left_without_unrouted: f32 = left_items
                .iter()
                .filter(|item| item.drop_priority() > 0)
                .map(LeftItem::width)
                .sum::<f32>()
                + cell_spacing
                    * left_items
                        .iter()
                        .filter(|item| item.drop_priority() > 0)
                        .count()
                        .saturating_sub(1) as f32;
            let right_diag_width = |sw: &Option<String>, journal: &Option<String>| -> f32 {
                let mut parts = Vec::new();
                if let Some(t) = sw {
                    parts.push(measure_small_width(ui, tokens, t).ceil());
                }
                if let Some(t) = journal {
                    parts.push(measure_small_width(ui, tokens, t).ceil());
                }
                if parts.is_empty() {
                    0.0
                } else {
                    parts.iter().sum::<f32>() + spacing * parts.len() as f32
                }
            };
            if left_without_unrouted + whole_hint_needed + right_diag_width(&sw_text, &journal_text)
                > total_width + 0.5
            {
                sw_text = None;
            }
            if left_without_unrouted + whole_hint_needed + right_diag_width(&sw_text, &journal_text)
                > total_width + 0.5
            {
                journal_text = None;
            }
        }

        let has_right = journal_text.is_some()
            || sw_text.is_some()
            || self.live_indicator.is_some()
            || !self.jobs.is_empty();

        // Right-aligned indicators and background job progress (UIG-024, UIG-110).
        // Lay these out first so the middle hint receives the exact remaining space without
        // hand-estimating widget widths.
        let right_min_x = if has_right {
            let right_resp = ui.scope_builder(
                UiBuilder::new()
                    .max_rect(row_rect)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = spacing;
                    if let Some(t) = &journal_text {
                        ui.label(
                            RichText::new(t)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_inactive),
                        );
                    }
                    if let Some(t) = &sw_text {
                        ui.label(
                            RichText::new(t)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_neutral),
                        );
                    }
                    if let Some(live) = &self.live_indicator {
                        ui.label(
                            RichText::new(live)
                                .font(tokens.text_small.clone())
                                .color(tokens.accent),
                        );
                    }
                    for job in &self.jobs {
                        if !job.cancelled
                            && let Some(cl) = &cancel_label
                            && ui.small_button(cl).clicked()
                        {
                            events.push(StatusBarEvent::CancelJob {
                                key: job.key.clone(),
                            });
                        }
                        let frac = match job.progress {
                            Some((done, total)) if total > 0 => {
                                (done as f32 / total as f32).clamp(0.0, 1.0)
                            }
                            _ => 0.0,
                        };
                        let mut bar = ProgressBar::new(frac).desired_width(80.0);
                        if let Some((done, total)) = job.progress {
                            bar = bar.text(format!("{done}/{total}"));
                        }
                        ui.add(bar);
                        ui.label(
                            RichText::new(&job.title)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_text),
                        );
                    }
                    ui.min_rect().min.x
                },
            );
            (right_resp.inner - spacing).max(row_rect.min.x)
        } else {
            row_rect.max.x
        };

        // Single-row left cells + elided middle message/hint in the remaining space (UIG-015, UIG-058).
        let left_rect = Rect::from_min_max(row_rect.min, egui::pos2(right_min_x, row_rect.max.y));
        // Drop lowest-priority items first when space runs out (an empty delta reservation is dropped before Grid).
        while !left_items.is_empty() && left_needed(&left_items) > left_rect.width() + 0.5 {
            let drop_idx = left_items
                .iter()
                .enumerate()
                .min_by_key(|(_, item)| item.drop_priority())
                .map(|(idx, _)| idx)
                .unwrap();
            left_items.remove(drop_idx);
        }
        // 1. If a tool hint's whole text does not fit, drop non-fixed Unrouted (priority 0) first.
        while whole_hint_needed > 0.0
            && left_needed(&left_items) + whole_hint_needed > left_rect.width() + 0.5
        {
            let Some((drop_idx, _)) = left_items
                .iter()
                .enumerate()
                .find(|(_, item)| item.drop_priority() == 0)
            else {
                break;
            };
            left_items.remove(drop_idx);
        }

        // 2. If a transient status message (e.g. "Cancelling…") or an active tool hint's first part
        // still does not fit, drop lower-priority cells (up to priority 2 for transient messages so
        // Grid stays visible, up to priority 3 for active tool hints), preserving DRC, mode, layer,
        // active delta, zoom, units, and cursor.
        let (middle_min_needed, max_drop_priority) = if let Some(msg) = &self.transient {
            (measure_small_width(ui, tokens, &msg.text).ceil() + cell_spacing, 2)
        } else if let Some(h) = self.tool_hint.as_deref().filter(|h| !h.is_empty()) {
            let first = split_hint_parts(h).into_iter().next().unwrap_or(h);
            (measure_small_width(ui, tokens, first).ceil() + cell_spacing, 3)
        } else {
            (0.0, 0)
        };
        while middle_min_needed > 0.0
            && left_needed(&left_items) + middle_min_needed > left_rect.width() + 0.5
        {
            let Some((drop_idx, _)) = left_items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.drop_priority() <= max_drop_priority)
                .min_by_key(|(_, item)| item.drop_priority())
            else {
                break;
            };
            left_items.remove(drop_idx);
        }
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = cell_spacing;
                ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));

                for item in left_items {
                    match item {
                        LeftItem::Fixed { width, text, font, .. } => {
                            let resolved = match font {
                                CellFont::Small => &tokens.text_small,
                                CellFont::SmallMono => &cursor_font,
                            };
                            fixed_cell(ui, width, &text, tokens, resolved, false);
                        }
                        LeftItem::SelectionFilter { text, .. } => {
                            let resp = ui.label(
                                RichText::new(&text)
                                    .font(tokens.text_small.clone())
                                    .color(tokens.accent),
                            );
                            crate::a11y::label_response(
                                &resp,
                                egui::accesskit::Role::Label,
                                &text,
                            );
                        }
                        LeftItem::PendingKeys { text, .. } => {
                            ui.label(
                                RichText::new(&text)
                                    .font(tokens.text_mono.clone())
                                    .color(tokens.accent),
                            );
                        }
                        LeftItem::Unrouted { count, .. } => {
                            if crate::status_unrouted::show_unrouted_cell(ui, tokens, count) {
                                events.push(StatusBarEvent::NextUnrouted);
                            }
                        }
                    }
                }

                let middle_width = ui.available_width().max(0.0);
                if middle_width >= 16.0 {
                    // Transient message (UIG-113 level 2) or active tool hint line (UIG-058)
                    if let Some(msg) = &self.transient {
                        let remaining = msg.expires_at.saturating_duration_since(now);
                        if !remaining.is_zero() {
                            ui.ctx().request_repaint_after(remaining);
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(&msg.text)
                                    .font(tokens.text_small.clone())
                                    .color(tokens.fg_text),
                            )
                            .truncate(),
                        );
                    } else if let Some(hint) = &self.tool_hint
                        && !hint.is_empty()
                    {
                        let (display_hint, truncate) =
                            fit_tool_hint(ui, tokens, hint, middle_width);
                        let mut label = egui::Label::new(
                            RichText::new(&display_hint)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_text),
                        );
                        if truncate {
                            label = label.truncate();
                        }
                        let resp = ui.add(label);
                        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, hint);
                    } else if let Some(hover) = &self.hover_info
                        && !hover.is_empty()
                    {
                        // Hovered object readout (UIG-053)
                        let resp = ui.add(
                            egui::Label::new(
                                RichText::new(hover)
                                    .font(tokens.text_small.clone())
                                    .color(tokens.fg_text),
                            )
                            .truncate(),
                        );
                        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, hover);
                    } else if self.show_menubar_hint {
                        // Menubar restore hint (UIG-010: shown while menubar is hidden until restored once)
                        let hint = crate::tr!(
                            "status-show-menubar-hint",
                            context: "Status bar hint shown when the menu bar is hidden"
                        );
                        let resp = ui.add(
                            egui::Label::new(
                                RichText::new(&hint)
                                    .font(tokens.text_small.clone())
                                    .color(tokens.fg_text),
                            )
                            .truncate(),
                        );
                        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &hint);
                    }
                }
            },
        );

        events
    }
}

fn measure_small_width(ui: &Ui, tokens: &Tokens, text: &str) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), tokens.text_small.clone(), tokens.fg_text)
            .size()
            .x
    })
}

/// Split a tool hint on `" · "` outside `[...]` brackets so pseudo-localised padding
/// (`[... ···]`) is never split.
fn split_hint_parts(hint: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let bytes = hint.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ if depth == 0 && hint[i..].starts_with(" · ") => {
                let part = hint[start..i].trim();
                if !part.is_empty() {
                    parts.push(part);
                }
                i += " · ".len();
                start = i;
            }
            _ => {
                i += hint[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    let tail = hint[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Fit a tool hint into `max_width`:
/// 1. Keep the whole hint if it fits.
/// 2. Otherwise drop trailing `·`-separated parts while keeping leading parts whole.
/// 3. Only if the first part alone does not fit, return `(first_part, true)` so the caller
///    applies ellipsis truncation.
fn fit_tool_hint(ui: &Ui, tokens: &Tokens, hint: &str, max_width: f32) -> (String, bool) {
    if measure_small_width(ui, tokens, hint) <= max_width {
        return (hint.to_owned(), false);
    }
    let parts = split_hint_parts(hint);
    if parts.len() <= 1 {
        return (hint.to_owned(), true);
    }
    for count in (1..parts.len()).rev() {
        let candidate = parts[..count].join(" · ");
        if measure_small_width(ui, tokens, &candidate) <= max_width {
            return (candidate, false);
        }
    }
    (parts[0].to_owned(), true)
}

fn format_journal_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        crate::tr!(
            "status-journal-mb",
            context: "Active recovery journal size in megabytes in the status bar",
            size = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
        )
    } else if bytes >= 1024 {
        crate::tr!(
            "status-journal-kb",
            context: "Active recovery journal size in kilobytes in the status bar",
            size = format!("{:.1}", bytes as f64 / 1024.0)
        )
    } else {
        crate::tr!(
            "status-journal-b",
            context: "Active recovery journal size in bytes in the status bar",
            size = bytes
        )
    }
}

fn status_mono_font(tokens: &Tokens) -> egui::FontId {
    egui::FontId::new(tokens.text_small.size, egui::FontFamily::Monospace)
}

fn measure_font_width(ui: &Ui, tokens: &Tokens, text: &str, font: &egui::FontId) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), tokens.fg_text)
            .size()
            .x
    })
}

fn measure_mono_width(ui: &Ui, tokens: &Tokens, text: &str) -> f32 {
    measure_font_width(ui, tokens, text, &tokens.text_mono)
}

fn fixed_cell(
    ui: &mut Ui,
    width: f32,
    text: &str,
    tokens: &Tokens,
    font: &egui::FontId,
    muted: bool,
) {
    let color = if muted {
        tokens.fg_inactive
    } else {
        tokens.fg_text
    };
    ui.allocate_ui_with_layout(
        Vec2::new(width, tokens.row),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            let resp = ui.add(
                egui::Label::new(RichText::new(text).font(font.clone()).color(color)).truncate(),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, text);
        },
    );
}

/// Severity of an inline message bar (ARCH_UI_013, UIG-113).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageSeverity {
    Info,
    Warning,
    Error,
}

/// An action button offered on a message bar (UIG-114, UIG-119).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageAction {
    pub id: String,
    pub label: String,
}

/// A non-modal inline message bar entry (ARCH_UI_013, UIG-113 level 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: u64,
    pub key: Option<String>,
    pub severity: MessageSeverity,
    pub text: String,
    pub actions: Vec<MessageAction>,
    pub dismissible: bool,
}

impl Message {
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(MessageSeverity::Info, text)
    }

    pub fn warning(text: impl Into<String>) -> Self {
        Self::new(MessageSeverity::Warning, text)
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self::new(MessageSeverity::Error, text)
    }

    pub fn new(severity: MessageSeverity, text: impl Into<String>) -> Self {
        Self {
            id: 0,
            key: None,
            severity,
            text: text.into(),
            actions: Vec::new(),
            dismissible: true,
        }
    }

    /// Deduplication key: notifying with the same key updates the existing bar in place.
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Attach an action button (imperative verb label per UIG-119).
    pub fn with_action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.actions.push(MessageAction {
            id: id.into(),
            label: label.into(),
        });
        self
    }

    /// Control whether the user can dismiss this bar directly.
    pub fn dismissible(mut self, dismissible: bool) -> Self {
        self.dismissible = dismissible;
        self
    }
}

/// Event emitted when the user clicks an action or dismisses a message bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageBarEvent {
    Action { id: u64, action_id: String },
    Dismissed { id: u64 },
}

/// Non-modal inline message bar stack shown above the canvas or panel (ARCH_UI_013).
#[derive(Clone, Debug, Default)]
pub struct MessageBar {
    messages: Vec<Message>,
    next_id: u64,
}

impl MessageBar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Post a message bar (ARCH_UI_013 `notify(Message)`).
    /// If `msg.key` matches an existing message, it is updated in place and its id is returned.
    pub fn notify(&mut self, mut msg: Message) -> u64 {
        if let Some(key) = &msg.key
            && let Some(existing) = self
                .messages
                .iter_mut()
                .find(|m| m.key.as_deref() == Some(key.as_str()))
        {
            msg.id = existing.id;
            *existing = msg;
            return existing.id;
        }
        self.next_id += 1;
        msg.id = self.next_id;
        let id = msg.id;
        self.messages.push(msg);
        id
    }

    /// Dismiss a message by its assigned id. Returns `true` if a message was removed.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != id);
        self.messages.len() != before
    }

    /// Dismiss any message matching `key`. Returns `true` if a message was removed.
    pub fn dismiss_key(&mut self, key: &str) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.key.as_deref() != Some(key));
        self.messages.len() != before
    }

    pub fn clear(&mut self) {
        self.messages.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    pub fn len(&self) -> usize {
        self.messages.len()
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    /// Render all active message bars non-modally and return user interactions.
    pub fn show(&mut self, ui: &mut Ui, tokens: &Tokens) -> Vec<MessageBarEvent> {
        let mut events = Vec::new();
        let mut to_dismiss = Vec::new();

        for msg in &self.messages {
            let (badge, accent) = match msg.severity {
                MessageSeverity::Info => (
                    crate::tr!(
                        "msg-badge-info",
                        context: "Severity badge for an informational message bar"
                    ),
                    tokens.accent,
                ),
                MessageSeverity::Warning => (
                    crate::tr!(
                        "msg-badge-warning",
                        context: "Severity badge for a warning message bar"
                    ),
                    tokens.fg_neutral,
                ),
                MessageSeverity::Error => (
                    crate::tr!(
                        "msg-badge-error",
                        context: "Severity badge for an error message bar"
                    ),
                    tokens.fg_negative,
                ),
            };
            let frame = Frame::new()
                .fill(tokens.bg_window_alt)
                .stroke(Stroke::new(1.0, accent))
                .corner_radius(CornerRadius::same(tokens.radius.round() as u8))
                .inner_margin(Margin::symmetric(
                    tokens.space_m.round() as i8,
                    tokens.space_s.round() as i8,
                ));

            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = tokens.space_m;
                    ui.label(
                        RichText::new(badge)
                            .font(tokens.text_body.clone())
                            .color(accent)
                            .strong(),
                    );
                    ui.label(
                        RichText::new(&msg.text)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dismiss_label = crate::tr!(
                            "msg-dismiss",
                            context: "Button to dismiss a non-modal message bar"
                        );
                        if msg.dismissible && ui.button(dismiss_label).clicked() {
                            to_dismiss.push(msg.id);
                            events.push(MessageBarEvent::Dismissed { id: msg.id });
                        }
                        for action in msg.actions.iter().rev() {
                            if ui.button(&action.label).clicked() {
                                events.push(MessageBarEvent::Action {
                                    id: msg.id,
                                    action_id: action.id.clone(),
                                });
                            }
                        }
                    });
                });
            });
        }

        for id in to_dismiss {
            self.dismiss(id);
        }

        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_tool_hint_drops_trailing_parts_before_ellipsis() {
        let ctx = egui::Context::default();
        let tokens = Tokens::dark();
        let hint = "Click to add a corner · V via · / posture · Esc cancel";
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let full_w = measure_small_width(ui, &tokens, hint);
            let two_w = measure_small_width(ui, &tokens, "Click to add a corner · V via");
            let first_w = measure_small_width(ui, &tokens, "Click to add a corner");

            assert_eq!(
                fit_tool_hint(ui, &tokens, hint, full_w + 5.0),
                (hint.to_owned(), false)
            );
            assert_eq!(
                fit_tool_hint(ui, &tokens, hint, two_w + 1.0),
                ("Click to add a corner · V via".to_owned(), false)
            );
            assert_eq!(
                fit_tool_hint(ui, &tokens, hint, first_w + 1.0),
                ("Click to add a corner".to_owned(), false)
            );
            assert_eq!(
                fit_tool_hint(ui, &tokens, hint, first_w - 10.0),
                ("Click to add a corner".to_owned(), true)
            );

            // Pseudo-localised parts with `···` padding inside `[...]` must stay intact.
            let qps_first = "[Čŀīčķ ŧø åđđ å čøřñēř ···········]";
            let qps_hint = format!("{qps_first} · [V vīå ···]");
            let qps_first_w = measure_small_width(ui, &tokens, qps_first);
            assert_eq!(
                fit_tool_hint(ui, &tokens, &qps_hint, qps_first_w + 1.0),
                (qps_first.to_owned(), false)
            );
            assert_eq!(
                fit_tool_hint(ui, &tokens, &qps_hint, qps_first_w - 10.0),
                (qps_first.to_owned(), true)
            );
        });
        out.textures_delta.clear();
    }
}
