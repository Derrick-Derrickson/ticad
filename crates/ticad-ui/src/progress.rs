//! Long-operation progress and cancellation UI (T2.120, REQ_UI_255, REQ_UI_256,
//! ARCH_UI_013, ARCH_CORE_004, UIG-110, UIG-111, UIG-115).
//!
//! Note: Board load (`board.open`) does not yet run as a scheduler job (parsing as a job is
//! scheduled for T4.067). `LongOpKind::BoardLoad` and [`show_canvas_load_progress`] provide the
//! canvas-area progress overlay ready for when `board.load` / `file.open` jobs are emitted.

use std::collections::{BTreeMap, BTreeSet};

use egui::{CornerRadius, Frame, Margin, ProgressBar, RichText, Stroke, Ui, Vec2};
use ticad_core::jobs::JobInfo;

use crate::status::{JobProgress, StatusBarState};
use crate::tokens::Tokens;

/// Class of a long-running operation shown in the progress UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LongOpKind {
    ZoneFill,
    Drc,
    BoardLoad,
    Connectivity,
    Other,
}

impl LongOpKind {
    /// Classify a scheduler job key into a long-operation kind.
    pub fn from_key(key: &str) -> Self {
        if key == "board.load"
            || key.starts_with("board.load.")
            || key == "file.open"
            || key.starts_with("file.open.")
        {
            Self::BoardLoad
        } else if key.starts_with("zone.fill") {
            Self::ZoneFill
        } else if key == "check.drc"
            || key.starts_with("check.drc.")
            || key == "drc.baseline"
            || key.ends_with(":online-drc")
        {
            Self::Drc
        } else if key.ends_with(":conn") || key == "conn.update" || key.starts_with("conn.") {
            Self::Connectivity
        } else {
            Self::Other
        }
    }

    /// True if this operation blocks further editing and shows progress on the canvas area (UIG-111).
    pub fn is_board_load(self) -> bool {
        matches!(self, Self::BoardLoad)
    }
}

/// Map a UI command ID that spawns a foreground job to its `(job_key, title)` so a pending
/// progress row can appear in the same frame as the input that started the command (ARCH_UI_013).
pub fn pending_job_for_command(cmd_id: &str) -> Option<(&'static str, &'static str)> {
    match cmd_id {
        "zone.fill_all" => Some(("zone.fill_all", "Fill all zones")),
        "zone.fill" => Some(("zone.fill", "Fill selected zones")),
        "check.drc" => Some(("check.drc", "Running DRC")),
        "check.library" => Some(("check.library", "check.library")),
        "import.board" => Some(("import.board", "Importing board")),
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct TrackedJob {
    key: String,
    title: String,
    cancelled: bool,
}

#[derive(Clone, Debug)]
struct PendingJob {
    key: String,
    title: String,
    cancelled: bool,
}

/// Tracks scheduler jobs and pending UI-dispatched commands across frames to surface same-frame
/// progress rows and accurate cancellation status messages (UIG-110, UIG-115).
#[derive(Clone, Debug, Default)]
pub struct ProgressTracker {
    tracked: Vec<TrackedJob>,
    pending: Vec<PendingJob>,
    command_jobs: BTreeSet<String>,
    cancel_requested: BTreeMap<String, String>,
}

impl ProgressTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// True if there are any live tracked jobs or pending command placeholders.
    pub fn has_active(&self) -> bool {
        !self.pending.is_empty() || !self.tracked.is_empty()
    }

    /// Add a pending placeholder when a long-running command is sent to the commit thread so
    /// progress is visible in the very frame of the input that started it.
    pub fn note_pending_command(&mut self, cmd_id: &str) {
        let Some((key, title)) = pending_job_for_command(cmd_id) else {
            return;
        };
        self.command_jobs.insert(key.to_owned());
        self.cancel_requested.remove(key);
        if !self.pending.iter().any(|p| p.key == key) {
            self.pending.push(PendingJob {
                key: key.to_owned(),
                title: title.to_owned(),
                cancelled: false,
            });
        }
    }

    /// Reconcile a command reply when the commit thread finishes `cmd_id`.
    ///
    /// If the user clicked Cancel, the final status message reflects how the command actually
    /// ended: `Cancelled: <title>` when cancelled, or clearing `Cancelling…` if it completed
    /// past its last cancel check.
    pub fn finish_pending_command(
        &mut self,
        cmd_id: &str,
        reply_is_error: bool,
        reply_text: &str,
        status: &mut StatusBarState,
    ) {
        let Some((key, default_title)) = pending_job_for_command(cmd_id) else {
            return;
        };
        self.pending.retain(|p| p.key != key);
        self.command_jobs.remove(key);
        if let Some(title) = self.cancel_requested.remove(key) {
            let label = if title.is_empty() {
                default_title.to_owned()
            } else {
                title
            };
            if reply_is_error && reply_text.to_ascii_lowercase().contains("cancelled") {
                status.set_transient(crate::tr!(
                    "status-job-cancelled",
                    context: "Status bar message when a long operation is cancelled",
                    title = label
                ));
            } else if !reply_is_error {
                let cancelling = crate::tr!(
                    "progress-cancelling",
                    context: "Label shown after Cancel is clicked while a job is stopping"
                );
                if status
                    .transient
                    .as_ref()
                    .is_some_and(|m| m.text == cancelling)
                {
                    status.transient = None;
                }
            }
        }
    }

    /// Synchronize `status.jobs` with `live_jobs` and pending placeholders, and return any job
    /// keys that were cancelled while pending and have now appeared on the scheduler.
    pub fn sync(&mut self, live_jobs: &[JobInfo], status: &mut StatusBarState) -> Vec<String> {
        status.sync_from_jobs(live_jobs);
        for job in &mut status.jobs {
            if self.cancel_requested.contains_key(&job.key) {
                job.cancelled = true;
            }
        }

        let mut to_cancel = Vec::new();
        for pending in &self.pending {
            if live_jobs.iter().any(|j| j.key == pending.key) {
                if pending.cancelled {
                    to_cancel.push(pending.key.clone());
                }
            } else {
                status.jobs.push(JobProgress {
                    key: pending.key.clone(),
                    title: pending.title.clone(),
                    progress: None,
                    cancelled: pending.cancelled,
                });
            }
        }

        for prev in &self.tracked {
            let still_live = live_jobs.iter().any(|j| j.key == prev.key);
            if still_live {
                continue;
            }
            if !self.command_jobs.contains(&prev.key)
                && (prev.cancelled || self.cancel_requested.contains_key(&prev.key))
            {
                let label = self
                    .cancel_requested
                    .remove(&prev.key)
                    .unwrap_or_else(|| prev.title.clone());
                status.set_transient(crate::tr!(
                    "status-job-cancelled",
                    context: "Status bar message when a long operation is cancelled",
                    title = label
                ));
            }
        }

        self.tracked = live_jobs
            .iter()
            .map(|j| TrackedJob {
                key: j.key.clone(),
                title: j.title.clone(),
                cancelled: j.cancelled || self.cancel_requested.contains_key(&j.key),
            })
            .collect();

        to_cancel
    }

    /// Record that the user requested cancellation of `key` and show `Cancelling…` until the job
    /// actually finishes (UIG-115).
    pub fn mark_cancelled(&mut self, key: &str, status: &mut StatusBarState) {
        let mut title = None;
        for job in &mut status.jobs {
            if job.key == key {
                job.cancelled = true;
                if title.is_none() {
                    title = Some(job.title.clone());
                }
            }
        }
        for job in &mut self.pending {
            if job.key == key {
                job.cancelled = true;
                if title.is_none() {
                    title = Some(job.title.clone());
                }
            }
        }
        for job in &mut self.tracked {
            if job.key == key {
                job.cancelled = true;
                if title.is_none() {
                    title = Some(job.title.clone());
                }
            }
        }
        let label = title.unwrap_or_else(|| key.to_owned());
        self.cancel_requested.insert(key.to_owned(), label);
        status.set_transient(crate::tr!(
            "progress-cancelling",
            context: "Label shown after Cancel is clicked while a job is stopping"
        ));
    }

    /// Return the active board-load job, if any, for canvas-area progress display (UIG-111).
    pub fn active_board_load(jobs: &[JobProgress]) -> Option<&JobProgress> {
        jobs.iter()
            .find(|j| LongOpKind::from_key(&j.key).is_board_load())
    }
}

/// Draw non-modal board-load progress on the canvas area itself (UIG-111).
///
/// Returns `Some(job_key)` if the user clicked Cancel on the canvas overlay.
pub fn show_canvas_load_progress(
    ui: &mut Ui,
    canvas_rect: egui::Rect,
    jobs: &[JobProgress],
    tokens: &Tokens,
) -> Option<String> {
    let job = ProgressTracker::active_board_load(jobs)?;

    let card_w = 280.0_f32.min((canvas_rect.width() - tokens.space_l * 2.0).max(160.0));
    let card_h = 84.0_f32.min((canvas_rect.height() - tokens.space_l * 2.0).max(60.0));
    let card_rect = egui::Rect::from_center_size(canvas_rect.center(), Vec2::new(card_w, card_h));

    let mut cancelled_key = None;
    let frame = Frame::new()
        .fill(tokens.bg_window_alt)
        .stroke(Stroke::new(1.0, tokens.border_control))
        .corner_radius(CornerRadius::same(tokens.radius.round() as u8))
        .inner_margin(Margin::same(tokens.space_m.round() as i8));

    ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect), |ui| {
        frame.show(ui, |ui| {
            ui.set_min_width(card_w - tokens.space_m * 2.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(&job.title)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_text),
                );
                ui.add_space(tokens.space_s);
                let frac = match job.progress {
                    Some((done, total)) if total > 0 => {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    }
                    _ => 0.0,
                };
                let bar_text = match job.progress {
                    Some((done, total)) => format!("{done}/{total}"),
                    None => crate::tr!(
                        "progress-loading",
                        context: "Indeterminate progress label shown on the canvas during board load"
                    ),
                };
                let bar = ProgressBar::new(frac)
                    .desired_width((card_w - tokens.space_m * 2.0).max(120.0))
                    .text(bar_text);
                ui.add(bar);
                ui.add_space(tokens.space_s);
                if job.cancelled {
                    let label = crate::tr!(
                        "progress-cancelling",
                        context: "Label shown after Cancel is clicked while a job is stopping"
                    );
                    ui.label(
                        RichText::new(label)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                    );
                } else {
                    let cancel_label = crate::tr!(
                        "status-job-cancel",
                        context: "Button in the status bar to cancel a running background job"
                    );
                    if ui.button(cancel_label).clicked() {
                        cancelled_key = Some(job.key.clone());
                    }
                }
            });
        });
    });

    cancelled_key
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_core::jobs::JobClass;

    #[test]
    fn classifies_all_four_long_operation_classes() {
        assert_eq!(LongOpKind::from_key("zone.fill_all"), LongOpKind::ZoneFill);
        assert_eq!(LongOpKind::from_key("zone.fill"), LongOpKind::ZoneFill);
        assert_eq!(LongOpKind::from_key("check.drc"), LongOpKind::Drc);
        assert_eq!(
            LongOpKind::from_key("pipeline:1:online-drc"),
            LongOpKind::Drc
        );
        assert_eq!(LongOpKind::from_key("board.load"), LongOpKind::BoardLoad);
        assert_eq!(LongOpKind::from_key("file.open"), LongOpKind::BoardLoad);
        assert_eq!(
            LongOpKind::from_key("pipeline:1:conn"),
            LongOpKind::Connectivity
        );
        assert_eq!(LongOpKind::from_key("conn.update"), LongOpKind::Connectivity);
        assert_eq!(LongOpKind::from_key("other.job"), LongOpKind::Other);
    }

    #[test]
    fn pending_placeholder_appears_immediately_and_reports_outcome() {
        let mut tracker = ProgressTracker::new();
        let mut status = StatusBarState::new();

        // Same-frame placeholder before scheduler lists the job.
        tracker.note_pending_command("zone.fill_all");
        let to_cancel = tracker.sync(&[], &mut status);
        assert!(to_cancel.is_empty());
        assert_eq!(status.jobs.len(), 1);
        assert_eq!(status.jobs[0].key, "zone.fill_all");
        assert_eq!(status.jobs[0].title, "Fill all zones");

        // Cancel clicked: shows "Cancelling…" until the command reply arrives.
        tracker.mark_cancelled("zone.fill_all", &mut status);
        assert!(status
            .transient
            .as_ref()
            .is_some_and(|m| m.text.contains("Cancelling")));

        // Once the live job appears, sync asks the caller to cancel it on the scheduler.
        let live = JobInfo {
            class: JobClass::Foreground,
            key: "zone.fill_all".to_owned(),
            title: "Fill all zones".to_owned(),
            progress: Some((1, 4)),
            cancelled: false,
        };
        let to_cancel = tracker.sync(&[live], &mut status);
        assert_eq!(to_cancel, vec!["zone.fill_all"]);

        // If the command actually ended cancelled, status shows "Cancelled: <title>".
        tracker.finish_pending_command("zone.fill_all", true, "zone.fill_all was cancelled", &mut status);
        assert!(status
            .transient
            .as_ref()
            .is_some_and(|m| m.text.contains("Cancelled")));

        // If a job was past its last cancel check and completed normally, it must not claim Cancelled.
        tracker.note_pending_command("check.drc");
        tracker.sync(&[], &mut status);
        tracker.mark_cancelled("check.drc", &mut status);
        tracker.finish_pending_command("check.drc", false, "0 violations", &mut status);
        assert!(status
            .transient
            .as_ref()
            .is_none_or(|m| !m.text.contains("Cancelled")));
    }
}
