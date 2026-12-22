//! Undo History panel (T2.162, REQ_UI_177, ARCH_CORE_001, ARCH_UI_010).
//!
//! Displays the session's `history.list` entries newest first (with command title and author,
//! current position marker, and dimmed undone entries marked in text per UIG-133) plus named
//! checkpoints with a Restore action. History is queried off the UI thread via [`EngineHandle`]
//! whenever the snapshot revision or command log changes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::history::Entry;
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::EngineHandle;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show history` (UIG-021).
pub const PANEL_ID: &str = "history";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HistoryData {
    entries: Vec<Entry>,
    checkpoints: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DisplayRow {
    Entry { entry: Entry, is_current: bool },
    CurrentMarker,
    Checkpoint(String),
}

struct FetchRequest {
    request_gen: u64,
    handle: EngineHandle,
    ctx: egui::Context,
}

struct FetchResult {
    request_gen: u64,
    data: HistoryData,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<FetchRequest>,
    shutdown: bool,
}

struct HistoryWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<FetchResult>,
    thread: Option<JoinHandle<()>>,
}

impl HistoryWorker {
    fn new() -> Self {
        let queue = Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let q = Arc::clone(&queue);
        let gen_ref = Arc::clone(&active_gen);
        let thread = std::thread::spawn(move || {
            let (lock, cvar) = &*q;
            loop {
                let req = {
                    let mut guard = lock.lock().unwrap();
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = cvar.wait(guard).unwrap();
                    }
                    if guard.shutdown {
                        return;
                    }
                    guard.pending.take()
                };
                let Some(req) = req else {
                    continue;
                };
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let data = req
                    .handle
                    .query(|e| {
                        let Ok(s) = e.s() else {
                            return HistoryData::default();
                        };
                        HistoryData {
                            entries: s.entries(),
                            checkpoints: s.checkpoints().map(str::to_owned).collect(),
                        }
                    })
                    .unwrap_or_default();
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let _ = tx.send(FetchResult {
                    request_gen: req.request_gen,
                    data,
                });
                req.ctx.request_repaint();
            }
        });

        Self {
            queue,
            active_gen,
            rx,
            thread: Some(thread),
        }
    }

    fn request(&self, handle: EngineHandle, ctx: egui::Context) {
        let next_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        let mut guard = lock.lock().unwrap();
        guard.pending = Some(FetchRequest {
            request_gen: next_gen,
            handle,
            ctx,
        });
        cvar.notify_one();
    }

    fn poll(&self) -> Option<HistoryData> {
        let mut latest = None;
        while let Ok(res) = self.rx.try_recv() {
            if res.request_gen == self.active_gen.load(Ordering::Relaxed) {
                latest = Some(res.data);
            }
        }
        latest
    }
}

impl Drop for HistoryWorker {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.queue;
            if let Ok(mut guard) = lock.lock() {
                guard.shutdown = true;
                guard.pending = None;
                cvar.notify_all();
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Dockable Undo History panel (REQ_UI_177, UIG-019 to UIG-021, UIG-100 to UIG-103, UIG-133).
pub struct HistoryPanel {
    rows: Vec<DisplayRow>,
    worker: HistoryWorker,
    last_snapshot_rev: Option<u64>,
    last_log_len: usize,
    has_loaded_once: bool,
    pending_fetch: bool,
}

impl Default for HistoryPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryPanel {
    /// Create a new History panel.
    pub fn new() -> Self {
        Self {
            rows: Vec::new(),
            worker: HistoryWorker::new(),
            last_snapshot_rev: None,
            last_log_len: 0,
            has_loaded_once: false,
            pending_fetch: false,
        }
    }

    /// Default dock placement: bottom tab group of the default layout (UIG-020).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::docked(DockEdge::Bottom).with_tab_group(0)
    }

    /// Register the History panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Whether an asynchronous history fetch is still in flight.
    pub(crate) fn is_pending_fetch(&self) -> bool {
        self.pending_fetch
    }

    /// Whether the panel currently has any display rows loaded.
    pub fn has_entries(&self) -> bool {
        !self.rows.is_empty()
    }

    fn build_rows(data: &HistoryData) -> Vec<DisplayRow> {
        let newest_first: Vec<Entry> = data.entries.iter().rev().cloned().collect();
        let current_idx = newest_first.iter().position(|e| e.applied);
        let marker_pos = current_idx.unwrap_or(newest_first.len());

        let mut rows =
            Vec::with_capacity(newest_first.len() + usize::from(!newest_first.is_empty()) + data.checkpoints.len());
        for (idx, entry) in newest_first.into_iter().enumerate() {
            if idx == marker_pos {
                rows.push(DisplayRow::CurrentMarker);
            }
            let is_current = current_idx == Some(idx);
            rows.push(DisplayRow::Entry { entry, is_current });
        }
        if marker_pos == data.entries.len() && !data.entries.is_empty() {
            rows.push(DisplayRow::CurrentMarker);
        }
        for name in &data.checkpoints {
            rows.push(DisplayRow::Checkpoint(name.clone()));
        }
        rows
    }

    fn draw_empty_placeholder(ui: &mut egui::Ui, tokens: &Tokens, msg: &str) {
        ui.centered_and_justified(|ui| {
            let resp = ui.label(
                RichText::new(msg)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
        });
    }
}

impl Panel for HistoryPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-history-title",
            context: "Title of the Undo History panel"
        )
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snapshot) = state.snapshot.as_ref() else {
            self.rows.clear();
            self.last_snapshot_rev = None;
            self.has_loaded_once = false;
            let msg = tr!(
                "history-empty-no-board",
                context: "Placeholder when no board is open in the History panel"
            );
            Self::draw_empty_placeholder(ui, &tokens, &msg);
            return;
        };

        let rev = snapshot.rev;
        let log_len = state.log.len();
        if !self.has_loaded_once
            || self.last_snapshot_rev != Some(rev)
            || self.last_log_len != log_len
        {
            self.has_loaded_once = true;
            self.last_snapshot_rev = Some(rev);
            self.last_log_len = log_len;
            self.pending_fetch = true;
            self.worker
                .request(state.handle.clone(), ui.ctx().clone());
        }

        if let Some(data) = self.worker.poll() {
            self.rows = Self::build_rows(&data);
            self.pending_fetch = false;
        } else if self.pending_fetch {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        }

        if self.rows.is_empty() {
            let msg = tr!(
                "history-empty-no-entries",
                context: "Placeholder when the board has no undo history entries yet"
            );
            Self::draw_empty_placeholder(ui, &tokens, &msg);
            return;
        }

        let row_height = tokens.row.max(24.0);
        let mut pending_jump: Option<u64> = None;
        let mut pending_restore: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("history_panel_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, row_height, self.rows.len(), |ui, range| {
                crate::a11y::record_scroll_clip(ui);
                for idx in range {
                    let row = &self.rows[idx];
                    match row {
                        DisplayRow::CurrentMarker => {
                            let label = tr!(
                                "history-current-marker",
                                context: "Marker line showing current undo position"
                            );
                            let resp = ui.add_sized(
                                [ui.available_width(), row_height],
                                egui::Label::new(
                                    RichText::new(&label)
                                        .font(tokens.text_small.clone())
                                        .color(tokens.fg_link),
                                ),
                            );
                            crate::a11y::label_response(
                                &resp,
                                egui::accesskit::Role::Label,
                                &label,
                            );
                        }
                        DisplayRow::Entry { entry, is_current } => {
                            let user_str = entry.user.to_string();
                            let label = if !entry.applied {
                                tr!(
                                    "history-entry-undone",
                                    context: "Undone history entry label",
                                    title = &entry.title,
                                    user = &user_str
                                )
                            } else if *is_current {
                                tr!(
                                    "history-entry-current",
                                    context: "Current applied history entry label",
                                    title = &entry.title,
                                    user = &user_str
                                )
                            } else {
                                tr!(
                                    "history-entry-applied",
                                    context: "Applied history entry label",
                                    title = &entry.title,
                                    user = &user_str
                                )
                            };

                            let color = if !entry.applied {
                                tokens.fg_inactive
                            } else if *is_current {
                                tokens.sel_fg
                            } else {
                                tokens.fg_text
                            };

                            let button = egui::Button::new(
                                RichText::new(&label)
                                    .font(tokens.text_body.clone())
                                    .color(color),
                            )
                            .min_size(egui::vec2(ui.available_width(), row_height))
                            .fill(if *is_current {
                                tokens.sel_bg
                            } else if idx % 2 == 1 {
                                tokens.bg_view_alt
                            } else {
                                tokens.bg_view
                            })
                            .frame(*is_current);

                            let resp = ui.add(button);
                            crate::a11y::label_response(
                                &resp,
                                egui::accesskit::Role::Button,
                                &label,
                            );
                            if resp.clicked() {
                                pending_jump = Some(entry.id);
                            }
                        }
                        DisplayRow::Checkpoint(name) => {
                            let label = tr!(
                                "history-checkpoint-row",
                                context: "Named checkpoint row in History panel",
                                name = name
                            );
                            let restore_label = tr!(
                                "history-btn-restore",
                                context: "Button to restore a named checkpoint"
                            );
                            let restore_a11y = tr!(
                                "history-btn-restore-named",
                                context: "Accessible label for restoring a checkpoint",
                                name = name
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), row_height),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let lbl_resp = ui.label(
                                        RichText::new(&label)
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_text),
                                    );
                                    crate::a11y::label_response(
                                        &lbl_resp,
                                        egui::accesskit::Role::Label,
                                        &label,
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let btn_resp = ui.button(&restore_label);
                                            crate::a11y::label_response(
                                                &btn_resp,
                                                egui::accesskit::Role::Button,
                                                &restore_a11y,
                                            );
                                            if btn_resp.clicked() {
                                                pending_restore = Some(name.clone());
                                            }
                                        },
                                    );
                                },
                            );
                        }
                    }
                }
            });

        if let Some(entry_id) = pending_jump {
            state.send_command("history.jump", Params::new().with("entry", Value::Int(entry_id as i64)));
        }
        if let Some(name) = pending_restore {
            state.send_command("checkpoint.restore", Params::new().text("name", &name));
        }
    }
}
