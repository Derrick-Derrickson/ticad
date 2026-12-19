//! Multi-document manager for open boards (REQ_UI_192, ARCH_UI_002, UIG-016 to UIG-018, UIG-004).
//!
//! Each open board has its own commit thread (`EngineHandle`), `EditorState`, `Snapshot`, and
//! canvas cache inside its own [`ShellState`], with zero shared mutable state between documents.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ticad_edit::OpenBoardEntry;

use crate::a11y;
use crate::app::ShellState;
use crate::tokens::Tokens;

/// Stable identifier for an open board document within a session.
pub type DocumentId = u64;

/// A single open board slot. The active slot's [`ShellState`] lives in `Shell::state` while it
/// is active (`state: None` here) and is parked back here when another document becomes active.
pub struct DocumentSlot {
    pub id: DocumentId,
    pub path: Option<PathBuf>,
    pub unsaved: bool,
    pub board_group_id: crate::multi_view::BoardGroupId,
    pub view_ordinal: usize,
    pub(crate) state: Option<ShellState>,
}

impl DocumentSlot {
    /// Snapshot revision of a parked (inactive) document slot, if loaded.
    pub fn snapshot_rev(&self) -> Option<u64> {
        self.state
            .as_ref()
            .and_then(|st| st.snapshot.as_ref().map(|sn| sn.rev))
    }

    /// Read-only access to a parked (inactive) document slot's [`ShellState`], if parked.
    pub fn parked_state(&self) -> Option<&ShellState> {
        self.state.as_ref()
    }
}

/// Pending unsaved-changes confirmation dialog (UIG-004).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseConfirmation {
    pub id: DocumentId,
    pub label: String,
}

/// Action emitted by the empty-workspace placeholder (UIG-017).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceholderAction {
    OpenBoard,
    ImportNetlist,
    NewBoard,
    OpenRecent(PathBuf),
}

/// Action emitted by the board tab bar (UIG-016).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBarAction {
    Switch(DocumentId),
    Close(DocumentId),
    Reorder(usize, usize),
}

/// Action emitted by the unsaved-changes confirmation modal (UIG-004).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDialogAction {
    SaveAndClose(DocumentId),
    Discard(DocumentId),
    Cancel,
}

/// Manages the list of open board documents, tab order, recent boards, window title formatting,
/// and unsaved-changes close confirmation.
pub struct Documents {
    slots: Vec<DocumentSlot>,
    active: Option<usize>,
    next_id: DocumentId,
    recent_boards: Vec<PathBuf>,
    confirm_close: Option<CloseConfirmation>,
    dragging_tab: Option<usize>,
}

impl Default for Documents {
    fn default() -> Self {
        Self::new()
    }
}

impl Documents {
    /// Create an empty document manager with no open boards.
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            active: None,
            next_id: 1,
            recent_boards: Vec::new(),
            confirm_close: None,
            dragging_tab: None,
        }
    }

    /// Number of open board documents.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` when no board is open.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Index of the currently active document, if any.
    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    /// Identifier of the currently active document, if any.
    pub fn active_id(&self) -> Option<DocumentId> {
        self.active.and_then(|i| self.slots.get(i)).map(|s| s.id)
    }

    /// Returns `true` when the active document has unsaved changes.
    pub fn active_is_unsaved(&self) -> bool {
        self.active
            .and_then(|i| self.slots.get(i))
            .is_some_and(|s| s.unsaved)
    }

    /// UIG-016: the board tab bar is shown only when more than one board is open.
    pub fn tab_bar_visible(&self) -> bool {
        self.slots.len() > 1
    }

    /// All open document slots (read-only).
    pub fn slots(&self) -> &[DocumentSlot] {
        &self.slots
    }

    /// Mutable access to all slots (for polling inactive documents).
    pub(crate) fn slots_mut(&mut self) -> &mut [DocumentSlot] {
        &mut self.slots
    }

    /// Replace the recent boards list shown in the no-board placeholder (UIG-017).
    pub fn set_recent_boards(&mut self, boards: Vec<PathBuf>) {
        self.recent_boards = boards;
    }

    /// Recent boards list shown in the no-board placeholder.
    pub fn recent_boards(&self) -> &[PathBuf] {
        &self.recent_boards
    }

    /// Record a board path at the front of the recent boards list (deduplicated, max 10).
    pub fn record_recent(&mut self, path: &Path) {
        self.recent_boards.retain(|p| p != path);
        self.recent_boards.insert(0, path.to_path_buf());
        self.recent_boards.truncate(10);
    }

    /// Allocate a new active view slot belonging to `board_group_id`.
    pub(crate) fn push_view_slot(
        &mut self,
        path: Option<PathBuf>,
        unsaved: bool,
        board_group_id: crate::multi_view::BoardGroupId,
    ) -> DocumentId {
        let id = self.next_id;
        self.next_id += 1;
        if let Some(p) = &path {
            self.record_recent(p);
        }
        let view_ordinal = self
            .slots
            .iter()
            .filter(|s| s.board_group_id == board_group_id)
            .map(|s| s.view_ordinal)
            .max()
            .unwrap_or(0)
            + 1;
        self.slots.push(DocumentSlot {
            id,
            path,
            unsaved,
            board_group_id,
            view_ordinal,
            state: None,
        });
        self.active = Some(self.slots.len() - 1);
        id
    }

    /// Park `old_active` into the currently active slot, then add a new active view slot
    /// belonging to `board_group_id`.
    pub(crate) fn park_and_push_view_slot(
        &mut self,
        old_active: ShellState,
        path: Option<PathBuf>,
        unsaved: bool,
        board_group_id: crate::multi_view::BoardGroupId,
    ) -> DocumentId {
        if let Some(idx) = self.active
            && let Some(slot) = self.slots.get_mut(idx)
        {
            slot.path = old_active.board_path.clone();
            slot.unsaved = old_active.is_unsaved();
            slot.board_group_id = old_active.board_group_id;
            slot.state = Some(old_active);
        }
        self.push_view_slot(path, unsaved, board_group_id)
    }

    /// Number of open views sharing `board_group_id`.
    pub fn count_board_views(&self, board_group_id: crate::multi_view::BoardGroupId) -> usize {
        self.slots
            .iter()
            .filter(|s| s.board_group_id == board_group_id)
            .count()
    }

    /// Keep the active slot's metadata synchronized with `Shell::state`.
    pub(crate) fn sync_active(
        &mut self,
        path: Option<PathBuf>,
        unsaved: bool,
        has_board: bool,
        board_group_id: crate::multi_view::BoardGroupId,
    ) {
        if let Some(idx) = self.active
            && idx < self.slots.len()
        {
            let changed_path = if let Some(p) = &path
                && self.slots[idx].path.as_ref() != Some(p)
            {
                Some(p.clone())
            } else {
                None
            };
            self.slots[idx].path = path;
            self.slots[idx].unsaved = unsaved;
            if let Some(p) = changed_path {
                self.record_recent(&p);
            }
        } else if has_board {
            self.push_view_slot(path, unsaved, board_group_id);
        }
    }

    /// Returns `true` if `target_idx` is a valid inactive document that can be switched to.
    pub(crate) fn can_switch_to(&self, target_idx: usize) -> bool {
        target_idx < self.slots.len() && self.active != Some(target_idx)
    }

    /// Switch the active document to `target_idx` in place, parking `active_state` in the old
    /// active slot and moving `target_idx`'s `ShellState` into `active_state` without spawning
    /// any throwaway engine.
    pub(crate) fn swap_active_with(&mut self, target_idx: usize, active_state: &mut ShellState) {
        let next_state = self.slots[target_idx]
            .state
            .take()
            .expect("inactive document slot missing ShellState");
        let old_state = std::mem::replace(active_state, next_state);
        if let Some(old_idx) = self.active
            && let Some(old_slot) = self.slots.get_mut(old_idx)
        {
            old_slot.path = old_state.board_path.clone();
            old_slot.unsaved = old_state.is_unsaved();
            old_slot.state = Some(old_state);
        }
        self.active = Some(target_idx);
    }

    /// Remove slot `idx` from the document list. If `idx` was active, returns the replacement
    /// active `ShellState` if another board remains open, or `None` if no boards remain.
    pub(crate) fn remove_slot(
        &mut self,
        idx: usize,
    ) -> (DocumentSlot, Option<ShellState>, bool) {
        let was_active = self.active == Some(idx);
        let removed = self.slots.remove(idx);
        if self.confirm_close.as_ref().is_some_and(|c| c.id == removed.id) {
            self.confirm_close = None;
        }
        if self.slots.is_empty() {
            self.active = None;
            return (removed, None, was_active);
        }
        if was_active {
            let next_idx = idx.min(self.slots.len() - 1);
            self.active = Some(next_idx);
            let next_state = self.slots[next_idx]
                .state
                .take()
                .expect("inactive document slot missing ShellState");
            (removed, Some(next_state), true)
        } else {
            if let Some(act) = self.active
                && idx < act
            {
                self.active = Some(act - 1);
            }
            (removed, None, false)
        }
    }

    /// Find a document slot index by its `DocumentId`.
    pub fn index_of_id(&self, id: DocumentId) -> Option<usize> {
        self.slots.iter().position(|s| s.id == id)
    }

    /// Find a document slot index matching a query string (display label, file name, or full path).
    pub fn find_by_query(&self, query: &str) -> Option<usize> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        for i in 0..self.slots.len() {
            if self.display_label(i) == q {
                return Some(i);
            }
            if let Some(p) = &self.slots[i].path {
                if p.as_os_str() == q {
                    return Some(i);
                }
                if p.file_name().and_then(|n| n.to_str()) == Some(q) {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Find a document slot index matching a filesystem path.
    pub fn find_by_path(&self, path: &Path) -> Option<usize> {
        let canon = std::fs::canonicalize(path).ok();
        self.slots.iter().position(|s| {
            let Some(p) = &s.path else {
                return false;
            };
            if p == path {
                return true;
            }
            if let Some(c) = &canon
                && std::fs::canonicalize(p).ok().as_ref() == Some(c)
            {
                return true;
            }
            false
        })
    }

    /// Reorder a tab from `from` to `to`, keeping `active` pointing to the same document.
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.slots.len() || to >= self.slots.len() || from == to {
            return;
        }
        let item = self.slots.remove(from);
        self.slots.insert(to, item);
        if let Some(act) = self.active {
            self.active = Some(if act == from {
                to
            } else if from < act && act <= to {
                act - 1
            } else if to <= act && act < from {
                act + 1
            } else {
                act
            });
        }
    }

    /// Display label for document at `index` per UIG-018:
    /// file name only, except when two distinct open boards share the same file name, in which
    /// case they are disambiguated by their parent folder (`parent/filename`). Multiple views
    /// of the same board append ` [<ordinal>]`.
    pub fn display_label(&self, index: usize) -> String {
        let Some(slot) = self.slots.get(index) else {
            return crate::tr!("doc-untitled", context: "Untitled document label");
        };
        let multi_view = self.count_board_views(slot.board_group_id) > 1;
        let base = if let Some(path) = &slot.path {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| path.display().to_string());

            let mut groups_by_name: HashMap<&str, Vec<crate::multi_view::BoardGroupId>> =
                HashMap::new();
            for s in &self.slots {
                if let Some(name) = s
                    .path
                    .as_deref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                {
                    let groups = groups_by_name.entry(name).or_default();
                    if !groups.contains(&s.board_group_id) {
                        groups.push(s.board_group_id);
                    }
                }
            }
            if groups_by_name
                .get(file_name.as_str())
                .is_some_and(|g| g.len() > 1)
                && let Some(parent) = path
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.is_empty())
            {
                format!("{parent}/{file_name}")
            } else {
                file_name
            }
        } else {
            crate::tr!("doc-untitled", context: "Untitled document label")
        };

        if multi_view {
            format!("{base} [{}]", slot.view_ordinal)
        } else {
            base
        }
    }

    /// All tab labels in tab order.
    pub fn tab_titles(&self) -> Vec<String> {
        (0..self.slots.len())
            .map(|i| self.display_label(i))
            .collect()
    }

    /// Summary entries for `ticad_edit::DocumentsHandle`.
    pub fn open_entries(&self) -> Vec<OpenBoardEntry> {
        self.slots
            .iter()
            .enumerate()
            .map(|(i, s)| OpenBoardEntry {
                label: self.display_label(i),
                path: s.path.clone(),
            })
            .collect()
    }

    /// Window title following UIG-018:
    /// `<board file name>[ [modified]] — ticad`, or `ticad` when no board is open.
    pub fn window_title(&self) -> String {
        let app_title = crate::tr!("app-title", context: "Main window title");
        let Some(idx) = self.active else {
            return app_title;
        };
        if idx >= self.slots.len() {
            return app_title;
        }
        let label = self.display_label(idx);
        if self.slots[idx].unsaved {
            let mod_tag = crate::tr!(
                "doc-modified-tag",
                context: "Window title suffix when the active board has unsaved changes"
            );
            format!("{label} {mod_tag} — {app_title}")
        } else {
            format!("{label} — {app_title}")
        }
    }

    /// Active unsaved-changes close confirmation, if any.
    pub fn pending_close_confirmation(&self) -> Option<&CloseConfirmation> {
        self.confirm_close.as_ref()
    }

    /// Request closing document `index`. If modified, opens confirmation and returns `None`;
    /// otherwise returns `Some(id)` so the caller can close it immediately.
    pub fn request_close(&mut self, index: usize) -> Option<DocumentId> {
        let slot = self.slots.get(index)?;
        if slot.unsaved {
            self.confirm_close = Some(CloseConfirmation {
                id: slot.id,
                label: self.display_label(index),
            });
            None
        } else {
            Some(slot.id)
        }
    }

    /// Cancel any pending unsaved-changes close confirmation.
    pub fn cancel_close(&mut self) {
        self.confirm_close = None;
    }

    /// Set the unsaved flag on document `index` (used by tests to trigger close confirmation).
    pub fn set_unsaved(&mut self, index: usize, unsaved: bool) {
        if let Some(slot) = self.slots.get_mut(index) {
            slot.unsaved = unsaved;
        }
    }

    /// Draw the board tab bar above the canvas when more than one board is open (UIG-016).
    pub fn draw_tab_bar(&mut self, ui: &mut egui::Ui, tokens: &Tokens) -> Option<TabBarAction> {
        self.draw_tab_bar_filtered(ui, tokens, |_| true)
    }

    /// Draw the board tab bar for documents matching `include`, when more than one matches.
    pub fn draw_tab_bar_filtered(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &Tokens,
        include: impl Fn(DocumentId) -> bool,
    ) -> Option<TabBarAction> {
        let visible_count = self.slots.iter().filter(|s| include(s.id)).count();
        if visible_count <= 1 {
            return None;
        }
        let mut action = None;
        let bar_h = (26.0_f32).max(tokens.text_body.size + 10.0);
        let frame = egui::Frame::new()
            .fill(tokens.bg_window_alt)
            .inner_margin(egui::Margin::symmetric(4, 2));
        let resp = frame.show(ui, |ui| {
            ui.set_min_height(bar_h);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let mut tab_rects: Vec<(usize, egui::Rect)> = Vec::with_capacity(visible_count);
                for i in 0..self.slots.len() {
                    let id = self.slots[i].id;
                    if !include(id) {
                        continue;
                    }
                    let is_active = self.active == Some(i);
                    let label = self.display_label(i);
                    let tab_text = if self.slots[i].unsaved {
                        format!("{label} *")
                    } else {
                        label.clone()
                    };
                    let fill = if is_active {
                        tokens.bg_view
                    } else {
                        tokens.bg_window_alt
                    };
                    let fg = if is_active {
                        tokens.fg_text
                    } else {
                        tokens.fg_inactive
                    };
                    let stroke = if is_active {
                        egui::Stroke::new(1.0, tokens.accent)
                    } else {
                        egui::Stroke::new(1.0, tokens.border_subtle)
                    };
                    let tab_resp = egui::Frame::new()
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(tokens.radius)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let lbl = ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&tab_text)
                                            .font(tokens.text_body.clone())
                                            .color(fg),
                                    )
                                    .selectable(false)
                                    .sense(egui::Sense::click_and_drag()),
                                );
                                a11y::label_response(
                                    &lbl,
                                    egui::accesskit::Role::Tab,
                                    tab_text.clone(),
                                );
                                if lbl.clicked() {
                                    action = Some(TabBarAction::Switch(id));
                                }
                                if lbl.drag_started() {
                                    self.dragging_tab = Some(i);
                                }
                                let close_btn = ui.add(
                                    egui::Button::new(
                                        egui::RichText::new(crate::tr!(
                                            "doc-close-glyph",
                                            context: "Close button symbol on a board tab"
                                        ))
                                        .font(tokens.text_body.clone())
                                        .color(fg),
                                    )
                                    .frame(false),
                                );
                                let close_a11y = crate::tr!(
                                    "doc-close-tab",
                                    context: "Accessible label for closing a board tab",
                                    file = label
                                );
                                a11y::label_response(
                                    &close_btn,
                                    egui::accesskit::Role::Button,
                                    close_a11y,
                                );
                                if close_btn.clicked() {
                                    action = Some(TabBarAction::Close(id));
                                }
                            });
                        });
                    tab_rects.push((i, tab_resp.response.rect));
                }

                if let Some(from) = self.dragging_tab {
                    let pointer_down = ui.input(|i| i.pointer.primary_down());
                    if !pointer_down {
                        self.dragging_tab = None;
                    } else if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                        for &(idx, r) in &tab_rects {
                            if idx != from && r.contains(pos) {
                                action = Some(TabBarAction::Reorder(from, idx));
                                self.dragging_tab = Some(idx);
                                break;
                            }
                        }
                    }
                }
            });
        });
        a11y::label_response(
            &resp.response,
            egui::accesskit::Role::TabList,
            crate::tr!("doc-tab-bar-a11y", context: "Accessible name for the open boards tab bar"),
        );
        action
    }

    /// Draw the empty-board placeholder inside `rect` when no board is open (UIG-017).
    pub fn draw_placeholder(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        tokens: &Tokens,
    ) -> Option<PlaceholderAction> {
        let mut action = None;
        let card_w = 420.0_f32.min((rect.width() - 32.0).max(220.0));
        let card_id = egui::Id::unique("empty_workspace_placeholder_size");
        let last_h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(card_id))
            .unwrap_or(240.0)
            .min((rect.height() - 32.0).max(120.0));
        let top_pad = ((rect.height() - last_h) * 0.5).max(16.0);
        let left_pad = ((rect.width() - card_w) * 0.5).max(16.0);
        let card_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + left_pad, rect.min.y + top_pad),
            egui::vec2(card_w, (rect.height() - top_pad).max(120.0)),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(card_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        let frame_resp = egui::Frame::new()
            .fill(tokens.bg_window_alt)
            .stroke(egui::Stroke::new(1.0, tokens.border_subtle))
            .corner_radius(tokens.radius)
            .inner_margin(egui::Margin::same(24))
            .show(&mut child, |ui| {
                ui.set_max_width(card_w - 48.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "placeholder-title",
                                context: "Heading on the canvas when no board is open"
                            ))
                            .font(tokens.text_title.clone())
                            .color(tokens.fg_text),
                        );
                        ui.add_space(tokens.space_s);
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "placeholder-subtitle",
                                context: "One-sentence explanation on the canvas when no board is open"
                            ))
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                        );
                        ui.add_space(tokens.space_l);

                        ui.horizontal(|ui| {
                            let open_label = crate::tr!(
                                "placeholder-open-board",
                                context: "Primary action button on empty canvas placeholder"
                            );
                            let open_btn = ui.button(&open_label);
                            a11y::label_response(
                                &open_btn,
                                egui::accesskit::Role::Button,
                                open_label,
                            );
                            if open_btn.clicked() {
                                action = Some(PlaceholderAction::OpenBoard);
                            }

                            let netlist_label = crate::tr!(
                                "placeholder-import-netlist",
                                context: "Import netlist button on empty canvas placeholder"
                            );
                            let netlist_btn = ui.button(&netlist_label);
                            a11y::label_response(
                                &netlist_btn,
                                egui::accesskit::Role::Button,
                                netlist_label,
                            );
                            if netlist_btn.clicked() {
                                action = Some(PlaceholderAction::ImportNetlist);
                            }

                            let new_label = crate::tr!(
                                "placeholder-new-board",
                                context: "New board button on empty canvas placeholder"
                            );
                            let new_btn = ui.button(&new_label);
                            a11y::label_response(
                                &new_btn,
                                egui::accesskit::Role::Button,
                                new_label,
                            );
                            if new_btn.clicked() {
                                action = Some(PlaceholderAction::NewBoard);
                            }
                        });

                        ui.add_space(tokens.space_l);
                        ui.separator();
                        ui.add_space(tokens.space_s);
                        ui.label(
                            egui::RichText::new(crate::tr!(
                                "placeholder-recent-heading",
                                context: "Heading for the recent boards list on empty canvas placeholder"
                            ))
                            .font(tokens.text_heading.clone())
                            .color(tokens.fg_text),
                        );
                        ui.add_space(tokens.space_s);
                        if self.recent_boards.is_empty() {
                            ui.label(
                                egui::RichText::new(crate::tr!(
                                    "placeholder-no-recent",
                                    context: "Shown when there are no recent boards"
                                ))
                                .font(tokens.text_body.clone())
                                .color(tokens.fg_inactive),
                            );
                        } else {
                            for path in &self.recent_boards {
                                let name = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(ToOwned::to_owned)
                                    .unwrap_or_else(|| path.display().to_string());
                                let btn = ui.button(&name);
                                a11y::label_response(
                                    &btn,
                                    egui::accesskit::Role::Button,
                                    name,
                                );
                                if btn.clicked() {
                                    action = Some(PlaceholderAction::OpenRecent(path.clone()));
                                }
                            }
                        }
                    });
                });
        ui.ctx()
            .data_mut(|d| d.insert_temp(card_id, frame_resp.response.rect.height()));
        action
    }

    /// Draw the unsaved-changes confirmation modal if a close is pending (UIG-004).
    pub fn draw_close_confirmation(
        &self,
        ctx: &egui::Context,
        tokens: &Tokens,
    ) -> Option<CloseDialogAction> {
        let conf = self.confirm_close.as_ref()?;
        let mut action = None;
        let title = crate::tr!(
            "doc-close-confirm-title",
            context: "Title of the unsaved changes confirmation dialog"
        );
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(crate::tr!(
                        "doc-close-confirm-body",
                        context: "Body text of the unsaved changes confirmation dialog",
                        file = conf.label.clone()
                    ))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_text),
                );
                ui.add_space(tokens.space_m);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let save_lbl = crate::tr!(
                            "doc-close-save",
                            context: "Save and close button"
                        );
                        let save_btn = ui.button(&save_lbl);
                        a11y::label_response(&save_btn, egui::accesskit::Role::Button, save_lbl);
                        if save_btn.clicked() {
                            action = Some(CloseDialogAction::SaveAndClose(conf.id));
                        }

                        let discard_lbl = crate::tr!(
                            "doc-close-discard",
                            context: "Discard changes and close button"
                        );
                        let discard_btn = ui.button(&discard_lbl);
                        a11y::label_response(&discard_btn, egui::accesskit::Role::Button, discard_lbl);
                        if discard_btn.clicked() {
                            action = Some(CloseDialogAction::Discard(conf.id));
                        }

                        let cancel_lbl = crate::tr!(
                            "doc-close-cancel",
                            context: "Cancel closing button"
                        );
                        let cancel_btn = ui.button(&cancel_lbl);
                        a11y::label_response(&cancel_btn, egui::accesskit::Role::Button, cancel_lbl);
                        if cancel_btn.clicked() {
                            action = Some(CloseDialogAction::Cancel);
                        }
                    });
                });
            });
        action
    }
}
