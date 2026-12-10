//! Status bar and non-modal message bar API (T2.006, ARCH_UI_013, UIG-015, UIG-024,
//! UIG-110, UIG-113 to UIG-116, UIG-133).

use std::time::{Duration, Instant};

use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui, Vec2};
use ticad_core::jobs::JobInfo;
use ticad_edit::state::{EditorState, RuleMode};
use ticad_model::numeric::{format_length, LengthUnit};
use ticad_model::units::{Nm, Point};

use crate::tokens::Tokens;

/// Default duration for transient status-bar messages (UIG-113 level 2).
const TRANSIENT_MESSAGE_TTL: Duration = Duration::from_secs(5);

/// Fixed widths (in logical pixels) for status-bar cells so values do not shift (UIG-015).
const W_CURSOR: f32 = 170.0;
const W_DELTA: f32 = 280.0;
const W_GRID: f32 = 96.0;
const W_ZOOM: f32 = 56.0;
const W_LAYER: f32 = 76.0;
const W_UNITS: f32 = 40.0;
const W_MODE: f32 = 90.0;
const W_DRC_MODE: f32 = 120.0;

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
}

/// Status bar fields state and renderer (ARCH_UI_013, UIG-015).
#[derive(Clone, Debug)]
pub struct StatusBarState {
    pub cursor: Option<Point>,
    pub delta: Option<Point>,
    pub grid: Option<Nm>,
    pub grid_hidden: bool,
    pub zoom_pct: Option<f64>,
    pub layer: Option<String>,
    pub units: LengthUnit,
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
            zoom_pct: Some(100.0),
            layer: None,
            units: LengthUnit::Mm,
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
        self.mode = editor.active_tool().map(|t| t.title().to_owned());
        self.tool_hint = editor.status_hint();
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
        let precision = unit_precision(self.units);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tokens.space_s;

            // 1. Cursor position
            let cursor_text = match self.cursor {
                Some(p) => crate::tr!(
                    "status-cursor",
                    context: "Cursor coordinates in the status bar",
                    x = format_length(p.x, self.units, precision),
                    y = format_length(p.y, self.units, precision)
                ),
                None => crate::tr!(
                    "status-cursor-empty",
                    context: "Cursor coordinates placeholder in the status bar when cursor is outside the canvas"
                ),
            };
            fixed_cell(ui, W_CURSOR, &cursor_text, tokens, false);

            // 2. Relative position (dx, dy, dist); reserve W_DELTA even when inactive (UIG-015)
            let delta_text = match self.delta {
                Some(d) => {
                    let dist = ((d.x as f64).hypot(d.y as f64)).round() as Nm;
                    crate::tr!(
                        "status-delta",
                        context: "Relative cursor delta and distance in the status bar",
                        dx = format_length(d.x, self.units, precision),
                        dy = format_length(d.y, self.units, precision),
                        dist = format_length(dist, self.units, precision)
                    )
                }
                None => String::new(),
            };
            fixed_cell(ui, W_DELTA, &delta_text, tokens, false);

            // 3. Active grid
            let grid_text = match (self.grid, self.grid_hidden) {
                (Some(g), true) => crate::tr!(
                    "status-grid-hidden",
                    context: "Active snap grid spacing in the status bar when grid is hidden",
                    grid = format_length(g, self.units, precision)
                ),
                (Some(g), false) => crate::tr!(
                    "status-grid",
                    context: "Active snap grid spacing in the status bar",
                    grid = format_length(g, self.units, precision)
                ),
                (None, _) => crate::tr!(
                    "status-grid-off",
                    context: "Status bar label when snap grid is disabled"
                ),
            };
            fixed_cell(ui, W_GRID, &grid_text, tokens, false);

            // 4. Zoom
            let zoom_text = match self.zoom_pct {
                Some(z) => format!("{z:.0}%"),
                None => "--%".to_owned(),
            };
            fixed_cell(ui, W_ZOOM, &zoom_text, tokens, false);

            // 5. Active layer
            let layer_text = self.layer.as_deref().unwrap_or("--");
            fixed_cell(ui, W_LAYER, layer_text, tokens, false);

            // 6. Unit system
            fixed_cell(ui, W_UNITS, self.units.suffix(), tokens, false);

            // 7. Active tool / mode
            let mode_text = match &self.mode {
                Some(m) => m.clone(),
                None => crate::tr!(
                    "status-mode-select",
                    context: "Default active tool or mode label in the status bar when no tool is active"
                ),
            };
            fixed_cell(ui, W_MODE, &mode_text, tokens, false);

            // Online DRC mode indicator (REQ_RUL_172)
            let drc_text = match self.rule_mode {
                RuleMode::Block => crate::tr!(
                    "status-drc-block",
                    context: "Online DRC mode indicator in the status bar when violations block the edit"
                ),
                RuleMode::Highlight => crate::tr!(
                    "status-drc-highlight",
                    context: "Online DRC mode indicator in the status bar when violations are highlighted"
                ),
                RuleMode::Ignore => crate::tr!(
                    "status-drc-ignore",
                    context: "Online DRC mode indicator in the status bar when violations are ignored"
                ),
            };
            fixed_cell(ui, W_DRC_MODE, &drc_text, tokens, false);

            // Active selection filter summary when non-default (REQ_UI_114)
            if let Some(summary) = &self.selection_filter {
                let resp = ui.label(
                    RichText::new(summary)
                        .font(tokens.text_small.clone())
                        .color(tokens.accent),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, summary);
            }

            // 8. Pending key sequence (UIG-015)
            if let Some(keys) = &self.pending_keys {
                ui.label(
                    RichText::new(keys)
                        .font(tokens.text_mono.clone())
                        .color(tokens.accent),
                );
            }

            // Unrouted count (ARCH_UI_013)
            if let Some(unrouted) = self.unrouted_count {
                let unrouted_text = crate::tr!(
                    "status-unrouted",
                    context: "Number of unrouted nets shown in the status bar",
                    count = unrouted
                );
                ui.label(
                    RichText::new(unrouted_text)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_inactive),
                );
            }

            // Transient message (UIG-113 level 2) or active tool hint line (UIG-058)
            if let Some(msg) = &self.transient {
                let remaining = msg.expires_at.saturating_duration_since(now);
                if !remaining.is_zero() {
                    ui.ctx().request_repaint_after(remaining);
                }
                ui.label(
                    RichText::new(&msg.text)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_text),
                );
            } else if let Some(hint) = &self.tool_hint
                && !hint.is_empty()
            {
                let resp = ui.label(
                    RichText::new(hint)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_text),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, hint);
            }

            // Hovered object readout (UIG-053)
            if self.transient.is_none()
                && let Some(hover) = &self.hover_info
                && !hover.is_empty()
            {
                let resp = ui.label(
                    RichText::new(hover)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_text),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, hover);
            }

            // Menubar restore hint (UIG-010: shown while menubar is hidden until restored once)
            if self.show_menubar_hint {
                let hint = crate::tr!(
                    "status-show-menubar-hint",
                    context: "Status bar hint shown when the menu bar is hidden"
                );
                let resp = ui.label(
                    RichText::new(&hint)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_text),
                );
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &hint);
            }

            // Right-aligned indicators and background job progress (UIG-024, UIG-110)
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(bytes) = self.journal_bytes {
                    ui.label(
                        RichText::new(format_journal_size(bytes))
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                    );
                }
                if self.software_renderer {
                    let sw_text = crate::tr!(
                        "status-software-renderer",
                        context: "Status bar indicator when running with a software GPU renderer"
                    );
                    ui.label(
                        RichText::new(sw_text)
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
                    let cancel_label = crate::tr!(
                        "status-job-cancel",
                        context: "Button in the status bar to cancel a running background job"
                    );
                    if !job.cancelled && ui.small_button(cancel_label).clicked() {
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
            });
        });

        events
    }
}

fn unit_precision(unit: LengthUnit) -> u32 {
    match unit {
        LengthUnit::Mm | LengthUnit::In => 2,
        LengthUnit::Mil | LengthUnit::Um => 1,
    }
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

fn fixed_cell(ui: &mut Ui, width: f32, text: &str, tokens: &Tokens, muted: bool) {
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
                egui::Label::new(
                    RichText::new(text)
                        .font(tokens.text_mono.clone())
                        .color(color),
                )
                .truncate(),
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
                        if msg.dismissible && ui.small_button(dismiss_label).clicked() {
                            to_dismiss.push(msg.id);
                            events.push(MessageBarEvent::Dismissed { id: msg.id });
                        }
                        for action in msg.actions.iter().rev() {
                            if ui.small_button(&action.label).clicked() {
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
