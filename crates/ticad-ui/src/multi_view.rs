//! Synchronised views of one board (`view.new`, T2.138, REQ_UI_194, ARCH_UI_002, ARCH_CORE_008).
//!
//! Multiple views of the same board share the commit thread (`EngineHandle`), persistent board
//! snapshots (`Arc<Snapshot>`), selection (`SelectionHandle`), and hover highlight
//! (`HoverTrackerHandle`), while keeping independent `ViewHandle`, `AppearanceHandle`,
//! `AppearanceMapper`, and per-view `CanvasRenderer` layer caches.

use std::sync::atomic::{AtomicU64, Ordering};

use ticad_edit::Registry;

use crate::app::{Shell, ShellState};
use crate::documents::DocumentId;

/// Identifier grouping all views that share one open board (`EngineHandle` / commit thread).
pub type BoardGroupId = u64;

static NEXT_BOARD_GROUP_ID: AtomicU64 = AtomicU64::new(1);

/// Allocate a fresh [`BoardGroupId`] for a newly opened board.
pub fn next_board_group_id() -> BoardGroupId {
    NEXT_BOARD_GROUP_ID.fetch_add(1, Ordering::Relaxed)
}

/// Detach an outgoing active view's `ViewHandle` and `AppearanceHandle` into private per-view
/// instances before parking it in [`crate::documents::Documents`], so another view of the same
/// board can use the shared `Registry` handles without overwriting this view's zoom or layers.
pub(crate) fn detach_active_view_handles(state: &mut ShellState) {
    if let Some(vh) = &state.view_handle {
        let cloned = vh.clone_independent();
        state.last_view_rev = cloned.rev();
        state.view_handle = Some(cloned);
    }
    if let Some(ah) = &state.appearance_handle {
        let cloned = ah.clone_independent();
        state.last_appearance_rev = cloned.revision();
        state.appearance_handle = Some(cloned);
    }
}

/// Attach an incoming view's `ViewHandle` and `AppearanceHandle` to the board's `Registry`
/// handles when it becomes the active view in `Shell::state`.
pub(crate) fn attach_active_view_handles(state: &mut ShellState) {
    let Some((reg_vh, reg_ah)) = state.handle.dispatcher().and_then(|d| {
        d.as_any()
            .downcast_ref::<Registry>()
            .map(|reg| (reg.view(), reg.appearance()))
    }) else {
        return;
    };

    if let Some(local_vh) = &state.view_handle {
        reg_vh.copy_from(local_vh);
    }
    state.editor.view = reg_vh.state();
    state.last_view_rev = reg_vh.rev();
    state.view_handle = Some(reg_vh);

    if let Some(local_ah) = &state.appearance_handle {
        reg_ah.set(local_ah.get());
    }
    state.last_appearance_rev = reg_ah.revision();
    state.appearance_handle = Some(reg_ah);
}

/// Keep `state.editor.selection` and `state.selection_count` synchronised with the board's
/// shared [`ticad_edit::SelectionHandle`]. Returns `true` if the selection changed.
pub(crate) fn sync_shared_selection(state: &mut ShellState) -> bool {
    let Some(shared) = state.editor.shared_selection() else {
        return false;
    };
    let (items, shared_len) = shared.with(|s| (s.items().to_vec(), s.len()));
    let mut changed = false;
    if state.editor.selection.items() != items.as_slice() {
        state.editor.selection.replace(items);
        changed = true;
    }
    if state.selection_count != shared_len {
        state.selection_count = shared_len;
        changed = true;
    }
    changed
}

/// Spawn a new synchronised view of the board in slot `target_idx`, sharing its commit thread,
/// snapshot, selection, and hover highlight, with independent `View` and `Appearance`.
pub(crate) fn spawn_synchronized_view(shell: &mut Shell, target_idx: usize) -> Option<DocumentId> {
    let active_idx = shell.documents.active_index()?;
    let (group_id, path, unsaved, new_state) = if target_idx == active_idx {
        let group_id = shell.state.board_group_id;
        let path = shell.state.board_path.clone();
        let unsaved = shell.state.is_unsaved();
        let new_state = shell.state.clone_synchronized_view();
        (group_id, path, unsaved, new_state)
    } else {
        let slot_state = shell.documents.slots().get(target_idx)?.state.as_ref()?;
        let group_id = slot_state.board_group_id;
        let path = slot_state.board_path.clone();
        let unsaved = slot_state.is_unsaved();
        let new_state = slot_state.clone_synchronized_view();
        (group_id, path, unsaved, new_state)
    };

    detach_active_view_handles(&mut shell.state);
    let mut old_active = std::mem::replace(&mut shell.state, new_state);
    // Ensure the outgoing active slot also has its own private handles already detached.
    let _ = &mut old_active;
    let new_id = shell
        .documents
        .park_and_push_view_slot(old_active, path, unsaved, group_id);
    attach_active_view_handles(&mut shell.state);
    shell.reattach_active_handles();
    shell.sync_document_handles();
    Some(new_id)
}
