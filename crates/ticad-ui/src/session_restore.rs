//! Persist and restore open boards, views, layer appearance, and named views across sessions
//! (T2.146, REQ_UI_221, REQ_UI_222, ARCH_UI_012, ARCH_UI_002, UIG-005).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ticad_edit::appearance::Appearance;
use ticad_edit::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::view::ViewState;
use ticad_model::units::Point;

use crate::app::{Shell, ShellState};
use crate::multi_view::BoardGroupId;
use crate::status::Message;

/// Preference key controlling whether open boards from the previous session are reopened.
pub const PREF_REOPEN_FILES: &str = "session.reopen_files";
/// Preference key controlling whether view and layer appearance state is restored on reopen.
pub const PREF_RESTORE_VIEW: &str = "session.restore_view";
/// Message bar key prefix for missing files during session restore.
pub const KEY_SESSION_MISSING_FILE: &str = "session.missing_file";

const STORE_VERSION: u32 = 1;
const SESSION_SAVE_DEBOUNCE: Duration = Duration::from_secs(1);
static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn write_atomic(path: &Path, json: &str) {
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!("session.json.tmp.{}.{seq}", std::process::id()));
    if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

enum WriteJob {
    Save(String),
    Flush(Sender<()>),
}

#[derive(Debug)]
struct SessionWriter {
    tx: Sender<WriteJob>,
    _thread: JoinHandle<()>,
}

fn spawn_writer(path: PathBuf) -> SessionWriter {
    let (tx, rx) = mpsc::channel::<WriteJob>();
    let thread = std::thread::spawn(move || {
        while let Ok(job) = rx.recv() {
            match job {
                WriteJob::Save(mut latest) => {
                    // Coalesce bursty writes into a single disk write.
                    let mut pending_flush: Option<Sender<()>> = None;
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            WriteJob::Save(s) => latest = s,
                            WriteJob::Flush(ack) => {
                                pending_flush = Some(ack);
                                break;
                            }
                        }
                    }
                    write_atomic(&path, &latest);
                    if let Some(ack) = pending_flush {
                        let _ = ack.send(());
                    }
                }
                WriteJob::Flush(ack) => {
                    let _ = ack.send(());
                }
            }
        }
    });
    SessionWriter {
        tx,
        _thread: thread,
    }
}

fn default_version() -> u32 {
    STORE_VERSION
}

fn default_true() -> bool {
    true
}

/// Register session restore preferences in `schema` (ARCH_UI_012).
pub fn register_session_prefs(schema: &mut Schema) {
    let settings = [
        SettingDef::new(
            PREF_REOPEN_FILES,
            "Session",
            "Reopen previous session files",
            "Reopen the boards that were open when the previous session ended.",
            PrefValue::Bool(true),
        ),
        SettingDef::new(
            PREF_RESTORE_VIEW,
            "Session",
            "Restore view and layer state",
            "Restore each reopened board's view, layer appearance, and named views.",
            PrefValue::Bool(true),
        ),
    ];
    for def in settings {
        if schema.get(&def.path).is_none() {
            let _ = schema.register(def);
        }
    }
}

/// Return whether reopening previous session files is enabled (defaults to `true`).
pub fn reopen_files_enabled(prefs: Option<&PrefsHandle>) -> bool {
    prefs
        .and_then(|p| p.get(PREF_REOPEN_FILES))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// Return whether restoring view and layer state is enabled (defaults to `true`).
pub fn restore_view_enabled(prefs: Option<&PrefsHandle>) -> bool {
    prefs
        .and_then(|p| p.get(PREF_RESTORE_VIEW))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// Serializable representation of [`ViewState`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredViewState {
    pub center_x: i64,
    pub center_y: i64,
    pub nm_per_px: f64,
    pub rotation_deg: f64,
    pub mirrored: bool,
}

impl From<&ViewState> for StoredViewState {
    fn from(v: &ViewState) -> Self {
        Self {
            center_x: v.center.x,
            center_y: v.center.y,
            nm_per_px: v.nm_per_px,
            rotation_deg: v.rotation_deg,
            mirrored: v.mirrored,
        }
    }
}

impl From<&StoredViewState> for ViewState {
    fn from(v: &StoredViewState) -> Self {
        Self {
            center: Point::new(v.center_x, v.center_y),
            nm_per_px: v.nm_per_px,
            rotation_deg: v.rotation_deg,
            mirrored: v.mirrored,
        }
    }
}

/// Serializable per-view state (camera + layer appearance + view toggles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredBoardView {
    pub view: StoredViewState,
    pub appearance: Appearance,
    #[serde(default)]
    pub scrollbars: bool,
    #[serde(default)]
    pub rulers: bool,
    #[serde(default)]
    pub sheet: bool,
    #[serde(default = "default_true")]
    pub grid: bool,
}

/// Serializable state for one open board and all of its views.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredBoardSession {
    pub path: PathBuf,
    pub views: Vec<StoredBoardView>,
    #[serde(default)]
    pub named_views: BTreeMap<String, StoredViewState>,
}

/// Root JSON document persisted to `session.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionData {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub boards: Vec<StoredBoardSession>,
    #[serde(default)]
    pub active_board: Option<PathBuf>,
    #[serde(default)]
    pub active_view_index: usize,
}

impl Default for SessionData {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            boards: Vec::new(),
            active_board: None,
            active_view_index: 0,
        }
    }
}

/// Persistent store for the previous session's open boards and per-board view/layer state.
#[derive(Debug, Default)]
pub struct SessionStore {
    path: Option<PathBuf>,
    data: SessionData,
    dirty: bool,
    last_change_at: Option<Instant>,
    writer: Option<SessionWriter>,
}

impl SessionStore {
    /// Load session store from `state_dir/session.json` if `state_dir` is `Some`.
    /// Missing or malformed files fall back to the default store without error.
    pub fn load(state_dir: Option<&Path>) -> Self {
        let Some(dir) = state_dir else {
            return Self::default();
        };
        let path = dir.join("session.json");
        let data = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<SessionData>(&text).unwrap_or_default(),
            Err(_) => SessionData::default(),
        };
        Self {
            path: Some(path),
            data,
            dirty: false,
            last_change_at: None,
            writer: None,
        }
    }

    /// Path to the backing `session.json` file, if persistence is enabled.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Current session data.
    pub fn data(&self) -> &SessionData {
        &self.data
    }

    /// Replace session data, marking the store dirty if it changed.
    pub fn set_data(&mut self, data: SessionData) {
        if self.data != data {
            self.data = data;
            self.dirty = true;
            self.last_change_at = Some(Instant::now());
        }
    }

    /// Earliest instant at which a pending throttled write becomes due.
    pub fn next_save_at(&self) -> Option<Instant> {
        if !self.dirty || self.path.is_none() {
            return None;
        }
        self.last_change_at.map(|t| t + SESSION_SAVE_DEBOUNCE)
    }

    fn queue_write(&mut self) -> bool {
        let Some(path) = self.path.clone() else {
            self.dirty = false;
            return false;
        };
        let Ok(json) = serde_json::to_string_pretty(&self.data) else {
            return false;
        };
        let writer = self.writer.get_or_insert_with(|| spawn_writer(path));
        if writer.tx.send(WriteJob::Save(json)).is_ok() {
            self.dirty = false;
            true
        } else {
            false
        }
    }

    /// Queue a background write if dirty and the state has been unchanged for the debounce window.
    pub fn save_if_due(&mut self) {
        if !self.dirty {
            return;
        }
        if self.path.is_none() {
            self.dirty = false;
            return;
        }
        if self
            .last_change_at
            .is_some_and(|t| t.elapsed() < SESSION_SAVE_DEBOUNCE)
        {
            return;
        }
        self.queue_write();
    }

    /// Flush changes to disk synchronously if dirty and persistence is enabled.
    pub fn save_if_dirty(&mut self) {
        if self.path.is_none() {
            self.dirty = false;
            return;
        }
        if self.dirty {
            let _ = self.queue_write();
        }
        if let Some(writer) = &self.writer {
            let (ack_tx, ack_rx) = mpsc::channel();
            if writer.tx.send(WriteJob::Flush(ack_tx)).is_ok() {
                let _ = ack_rx.recv();
            }
        }
    }
}

fn capture_view_from_state(
    state: &ShellState,
) -> (StoredBoardView, BTreeMap<String, StoredViewState>) {
    let mut named_views = BTreeMap::new();
    let (view, scrollbars, rulers, sheet, grid) = if let Some(vh) = &state.view_handle {
        for name in vh.named_view_names() {
            if let Some(nv) = vh.named_view(&name) {
                named_views.insert(name, StoredViewState::from(&nv));
            }
        }
        (
            StoredViewState::from(&vh.state()),
            vh.scrollbars(),
            vh.rulers(),
            vh.sheet(),
            vh.grid(),
        )
    } else {
        (
            StoredViewState::from(&state.editor.view),
            false,
            false,
            false,
            true,
        )
    };
    let appearance = state
        .appearance_handle
        .as_ref()
        .map(|ah| ah.get())
        .unwrap_or_default();
    (
        StoredBoardView {
            view,
            appearance,
            scrollbars,
            rulers,
            sheet,
            grid,
        },
        named_views,
    )
}

/// Capture the current open boards, views, appearance, and named views from `shell`.
pub fn capture_session_data(shell: &Shell) -> SessionData {
    let active_idx = shell.documents.active_index();
    let mut boards: Vec<StoredBoardSession> = Vec::new();
    let mut group_to_board_idx: BTreeMap<BoardGroupId, usize> = BTreeMap::new();
    let mut active_board = None;
    let mut active_view_index = 0;

    for (idx, slot) in shell.documents.slots().iter().enumerate() {
        let Some(state) = (if Some(idx) == active_idx {
            Some(&shell.state)
        } else {
            slot.state.as_ref()
        }) else {
            continue;
        };
        let Some(path) = state.board_path.clone().or_else(|| slot.path.clone()) else {
            continue;
        };
        let (stored_view, named) = capture_view_from_state(state);

        let b_idx = if let Some(&existing) = group_to_board_idx.get(&slot.board_group_id) {
            existing
        } else {
            let next = boards.len();
            group_to_board_idx.insert(slot.board_group_id, next);
            boards.push(StoredBoardSession {
                path: path.clone(),
                views: Vec::new(),
                named_views: BTreeMap::new(),
            });
            next
        };

        let board = &mut boards[b_idx];
        let view_idx = board.views.len();
        board.views.push(stored_view);
        for (k, v) in named {
            board.named_views.entry(k).or_insert(v);
        }
        if Some(idx) == active_idx {
            active_board = Some(path);
            active_view_index = view_idx;
        }
    }

    SessionData {
        version: STORE_VERSION,
        boards,
        active_board,
        active_view_index,
    }
}

fn apply_view_to_state(
    state: &mut ShellState,
    stored: &StoredBoardView,
    named_views: &BTreeMap<String, StoredViewState>,
) {
    if let Some(vh) = &state.view_handle {
        for (name, nv) in named_views {
            vh.set_state(ViewState::from(nv));
            let _ = vh.save_named_view(name);
        }
        let vs = ViewState::from(&stored.view);
        vh.set_state(vs.clone());
        vh.set_scrollbars(stored.scrollbars);
        vh.set_rulers(stored.rulers);
        vh.set_sheet(stored.sheet);
        vh.set_grid(stored.grid);
        state.editor.view = vs;
        state.fitted = true;
        state.last_view_rev = vh.rev();
    }
    if let Some(ah) = &state.appearance_handle {
        ah.set(stored.appearance.clone());
        state.last_appearance_rev = ah.revision();
    }
}

/// Reopen the previous session's boards (and optionally restore view/layer state) if enabled
/// and no command-line or recovery board was already opened.
pub fn restore_session(shell: &mut Shell, cli_or_recovery_open: bool) {
    if cli_or_recovery_open {
        return;
    }
    if !reopen_files_enabled(shell.state.prefs_handle()) {
        return;
    }
    let data = shell.session_store.data().clone();
    if data.boards.is_empty() {
        return;
    }
    let restore_view = restore_view_enabled(shell.state.prefs_handle());
    let mut target_active_slot: Option<usize> = None;

    for board in &data.boards {
        if !board.path.exists() {
            let path_str = board.path.display().to_string();
            let text = crate::tr!(
                "session-missing-file",
                context: "Message bar warning when a file from the previous session cannot be found",
                path = path_str
            );
            shell.state.notify(
                Message::warning(text)
                    .with_key(format!(
                        "{KEY_SESSION_MISSING_FILE}:{}",
                        board.path.display()
                    ))
                    .dismissible(true),
            );
            continue;
        }

        shell.open_board(board.path.clone());
        let is_active_board = data.active_board.as_ref() == Some(&board.path);

        if restore_view && let Some(first_view) = board.views.first() {
            apply_view_to_state(&mut shell.state, first_view, &board.named_views);
            if is_active_board && data.active_view_index == 0 {
                target_active_slot = shell.documents.active_index();
            }
            for (v_idx, extra_view) in board.views.iter().enumerate().skip(1) {
                if let Some(active_idx) = shell.documents.active_index()
                    && crate::multi_view::spawn_synchronized_view(shell, active_idx).is_some()
                {
                    apply_view_to_state(&mut shell.state, extra_view, &board.named_views);
                    if is_active_board && data.active_view_index == v_idx {
                        target_active_slot = shell.documents.active_index();
                    }
                }
            }
        } else if is_active_board {
            target_active_slot = shell.documents.active_index();
        }
    }

    if let Some(idx) = target_active_slot {
        shell.switch_document_index(idx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "ticad-session-unit-{name}-{}-{seq}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn session_store_throttles_periodic_writes_and_flushes_on_demand() {
        let tmp = TempDir::new("throttle");
        let mut store = SessionStore::load(Some(&tmp.0));
        let json_path = tmp.0.join("session.json");

        let data = SessionData {
            active_board: Some(PathBuf::from("/tmp/example.kicad_pcb")),
            ..Default::default()
        };
        store.set_data(data);

        // Immediately after a change, save_if_due must not write to disk.
        store.save_if_due();
        assert!(!json_path.exists());
        assert!(store.next_save_at().is_some());

        // save_if_dirty (exit flush) writes synchronously right away.
        store.save_if_dirty();
        assert!(json_path.exists());
        assert!(store.next_save_at().is_none());

        let reloaded = SessionStore::load(Some(&tmp.0));
        assert_eq!(
            reloaded.data().active_board.as_deref(),
            Some(Path::new("/tmp/example.kicad_pcb"))
        );
    }
}
