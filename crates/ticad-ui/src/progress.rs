//! Long-operation progress and cancellation UI (T2.120, REQ_UI_255, REQ_UI_256,
//! ARCH_UI_013, ARCH_CORE_004, UIG-110 to UIG-112, UIG-115).

use egui::{CornerRadius, Frame, Margin, ProgressBar, RichText, Stroke, Ui, Vec2};
use ticad_core::jobs::{JobClass, JobInfo};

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

/// Desktop notification emitted when a user-started long operation finishes while unfocused (UIG-112).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNotification {
    pub key: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug)]
struct TrackedJob {
    key: String,
    title: String,
    class: JobClass,
    cancelled: bool,
    cancel_reported: bool,
}

/// Tracks scheduler jobs across frames to surface status cancellation messages and
/// unfocused-window completion notifications (UIG-110, UIG-112, UIG-115).
#[derive(Clone, Debug, Default)]
pub struct ProgressTracker {
    tracked: Vec<TrackedJob>,
    notifications: Vec<DesktopNotification>,
}

impl ProgressTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronize `status.jobs` with `live_jobs` and handle completed or cancelled jobs.
    pub fn sync(
        &mut self,
        live_jobs: &[JobInfo],
        window_focused: bool,
        status: &mut StatusBarState,
    ) {
        status.sync_from_jobs(live_jobs);

        for prev in &self.tracked {
            let still_live = live_jobs.iter().any(|j| j.key == prev.key);
            if still_live {
                continue;
            }
            if prev.cancelled {
                if !prev.cancel_reported {
                    status.set_transient(crate::tr!(
                        "status-job-cancelled",
                        context: "Status bar message when a long operation is cancelled",
                        title = prev.title.clone()
                    ));
                }
            } else if prev.class == JobClass::Foreground && !window_focused {
                self.notifications.push(DesktopNotification {
                    key: prev.key.clone(),
                    title: prev.title.clone(),
                    body: crate::tr!(
                        "notification-job-finished",
                        context: "Desktop notification body when a background operation completes while unfocused",
                        title = prev.title.clone()
                    ),
                });
            }
        }

        self.tracked = live_jobs
            .iter()
            .map(|j| {
                let was_reported = self
                    .tracked
                    .iter()
                    .find(|p| p.key == j.key)
                    .is_some_and(|p| p.cancel_reported);
                TrackedJob {
                    key: j.key.clone(),
                    title: j.title.clone(),
                    class: j.class,
                    cancelled: j.cancelled,
                    cancel_reported: was_reported,
                }
            })
            .collect();
    }

    /// Record that the user cancelled `key` and immediately surface the status message (UIG-115).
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
        for job in &mut self.tracked {
            if job.key == key {
                job.cancelled = true;
                job.cancel_reported = true;
                if title.is_none() {
                    title = Some(job.title.clone());
                }
            }
        }
        let label = title.unwrap_or_else(|| key.to_owned());
        status.set_transient(crate::tr!(
            "status-job-cancelled",
            context: "Status bar message when a long operation is cancelled",
            title = label
        ));
    }

    /// Drain pending desktop notifications emitted when foreground jobs finished while unfocused.
    pub fn drain_notifications(&mut self) -> Vec<DesktopNotification> {
        std::mem::take(&mut self.notifications)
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
    fn tracker_reports_cancellation_and_unfocused_notifications() {
        let mut tracker = ProgressTracker::new();
        let mut status = StatusBarState::new();

        let job = JobInfo {
            class: JobClass::Foreground,
            key: "zone.fill_all".to_owned(),
            title: "Fill all zones".to_owned(),
            progress: Some((1, 4)),
            cancelled: false,
        };
        tracker.sync(&[job], false, &mut status);
        assert_eq!(status.jobs.len(), 1);
        assert!(tracker.drain_notifications().is_empty());

        // Finishing while unfocused emits one desktop notification.
        tracker.sync(&[], false, &mut status);
        assert!(status.jobs.is_empty());
        let notes = tracker.drain_notifications();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].key, "zone.fill_all");

        // Cancelling sets transient status message and suppresses completion notification.
        let drc = JobInfo {
            class: JobClass::Foreground,
            key: "check.drc".to_owned(),
            title: "Running DRC".to_owned(),
            progress: Some((2, 5)),
            cancelled: false,
        };
        tracker.sync(&[drc], false, &mut status);
        tracker.mark_cancelled("check.drc", &mut status);
        assert!(status
            .transient
            .as_ref()
            .is_some_and(|m| m.text.contains("Cancelled")));
        tracker.sync(&[], false, &mut status);
        assert!(tracker.drain_notifications().is_empty());
    }
}
