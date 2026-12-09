//! Crash recovery UI integration and active-session board tracking (T2.553, REQ_UI_181,
//! ARCH_IO_006, UIG-113, UIG-114).

use std::path::{Path, PathBuf};

use ticad_edit::prefs::{PrefValue, Schema, SettingDef};
use ticad_engine::RecoveryStatus;
use ticad_project::Journal;

use crate::app::ShellState;
use crate::status::{Message, MessageBarEvent};

/// Preference key for reopening the previous session's boards on normal startup.
/// After an abnormal exit, boards with recovery journals are always reopened regardless of
/// this setting (REQ_UI_181).
pub const PREF_REOPEN_PREVIOUS_SESSION: &str = "editor.reopen_previous_session";

pub const KEY_RECOVERY_RESTORED: &str = "recovery.restored";
pub const KEY_RECOVERY_FAILED: &str = "recovery.failed";
pub const KEY_RECOVERY_COMPARE: &str = "recovery.compare";

pub const ACTION_COMPARE_SAVED: &str = "recovery.compare_saved";
pub const ACTION_DISCARD_RECOVERED: &str = "recovery.discard_recovered";

/// Register the `reopen-previous-session` preference in the schema.
pub fn register_recovery_prefs(schema: &mut Schema) {
    if schema.get(PREF_REOPEN_PREVIOUS_SESSION).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_REOPEN_PREVIOUS_SESSION,
            "Session",
            "Reopen previous session",
            "Reopen boards from the previous session on startup.",
            PrefValue::Bool(true),
        ));
    }
}

fn default_state_dir() -> Option<PathBuf> {
    ticad_platform::data_dir().map(|d| d.join("ticad"))
}

fn active_boards_file(state_dir: Option<&Path>) -> Option<PathBuf> {
    state_dir
        .map(PathBuf::from)
        .or_else(default_state_dir)
        .map(|d| d.join("active_boards.txt"))
}

fn read_board_list(file: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

fn write_board_list(file: &Path, boards: &[PathBuf]) {
    if boards.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text: String = boards
        .iter()
        .map(|p| format!("{}\n", p.display()))
        .collect();
    let _ = std::fs::write(file, text);
}

/// Record `board_path` as currently open in `state_dir` (or the default platform data dir).
/// On a clean exit [`clear_open_board_in`] removes it; after an abnormal exit it remains so
/// the next start can reopen any board that has a recovery journal.
pub fn record_open_board_in(state_dir: &Path, board_path: &Path) {
    let Some(file) = active_boards_file(Some(state_dir)) else {
        return;
    };
    let mut list = read_board_list(&file);
    let pb = board_path.to_path_buf();
    if !list.contains(&pb) {
        list.push(pb);
        write_board_list(&file, &list);
    }
}

/// Record `board_path` in the active-boards list (using `state_dir` if provided, else platform
/// data dir).
pub fn record_open_board(state_dir: Option<&Path>, board_path: &Path) {
    let Some(file) = active_boards_file(state_dir) else {
        return;
    };
    let mut list = read_board_list(&file);
    let pb = board_path.to_path_buf();
    if !list.contains(&pb) {
        list.push(pb);
        write_board_list(&file, &list);
    }
}

/// Remove `board_path` from the active-boards list on a clean close/exit.
pub fn clear_open_board(state_dir: Option<&Path>, board_path: &Path) {
    let Some(file) = active_boards_file(state_dir) else {
        return;
    };
    let mut list = read_board_list(&file);
    let before = list.len();
    list.retain(|p| p != board_path);
    if list.len() != before {
        write_board_list(&file, &list);
    }
}

/// Return all boards from the previous session that still have a recovery journal on disk,
/// regardless of the `reopen-previous-session` setting (REQ_UI_181).
pub fn boards_to_reopen(state_dir: Option<&Path>) -> Vec<PathBuf> {
    let Some(file) = active_boards_file(state_dir) else {
        return Vec::new();
    };
    read_board_list(&file)
        .into_iter()
        .filter(|p| p.exists() && Journal::has_recoverable_records(p))
        .collect()
}

/// Format Unix epoch milliseconds as `YYYY-MM-DD HH:MM:SS UTC` for the recovery message bar.
pub fn format_record_time(timestamp_ms: u64) -> String {
    let secs = (timestamp_ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}:{sec:02} UTC")
}

/// Post the non-modal inline message bar for `status` above the canvas (UIG-113, UIG-114).
pub fn post_recovery_message(state: &mut ShellState, status: &RecoveryStatus) {
    match status {
        RecoveryStatus::Recovered {
            commits_replayed,
            last_record_ms,
            ..
        } => {
            let text = if let Some(ms) = last_record_ms {
                let time = format_record_time(*ms);
                crate::tr!(
                    "recovery-restored-msg",
                    context: "Inline message bar shown when unsaved work is restored from a recovery journal",
                    time = time,
                    count = *commits_replayed
                )
            } else {
                crate::tr!(
                    "recovery-restored-msg-notime",
                    context: "Inline message bar shown when unsaved work is restored without a record timestamp",
                    count = *commits_replayed
                )
            };
            let compare_label = crate::tr!(
                "recovery-action-compare",
                context: "Action button on the recovery message bar to compare with the saved board"
            );
            let discard_label = crate::tr!(
                "recovery-action-discard",
                context: "Action button on the recovery message bar to discard recovered changes"
            );
            let msg = Message::info(text)
                .with_key(KEY_RECOVERY_RESTORED)
                .with_action(ACTION_COMPARE_SAVED, compare_label)
                .with_action(ACTION_DISCARD_RECOVERED, discard_label)
                .dismissible(true);
            state.notify(msg);
        }
        RecoveryStatus::Failed {
            journal_path,
            reason,
        } => {
            let path_str = journal_path.display().to_string();
            let text = crate::tr!(
                "recovery-failed-msg",
                context: "Inline error bar when a recovery journal cannot be applied",
                path = path_str,
                reason = reason.as_str()
            );
            state.notify(Message::error(text).with_key(KEY_RECOVERY_FAILED).dismissible(true));
        }
    }
}

/// Handle a [`MessageBarEvent`] if it belongs to the recovery message bar.
pub fn handle_message_event(state: &mut ShellState, event: &MessageBarEvent) -> bool {
    match event {
        MessageBarEvent::Action { action_id, .. } => handle_recovery_action(state, action_id),
        MessageBarEvent::Dismissed { .. } => false,
    }
}

/// Execute a recovery action (`ACTION_COMPARE_SAVED` or `ACTION_DISCARD_RECOVERED`).
pub fn handle_recovery_action(state: &mut ShellState, action_id: &str) -> bool {
    match action_id {
        ACTION_COMPARE_SAVED => {
            match state.handle.compare_with_saved() {
                Ok(diff) => {
                    let text = crate::tr!(
                        "recovery-compare-msg",
                        context: "Inline message bar showing differences between recovered work and the saved board",
                        diff = diff
                    );
                    state.notify(Message::info(text).with_key(KEY_RECOVERY_COMPARE).dismissible(true));
                }
                Err(reason) => {
                    let text = crate::tr!(
                        "recovery-compare-failed",
                        context: "Inline error bar when comparing recovered board against saved board fails",
                        reason = reason
                    );
                    state.notify(Message::error(text).with_key(KEY_RECOVERY_COMPARE).dismissible(true));
                }
            }
            true
        }
        ACTION_DISCARD_RECOVERED => {
            match state.handle.discard_recovered() {
                Ok(_) => {
                    state.messages.dismiss_key(KEY_RECOVERY_RESTORED);
                    state.messages.dismiss_key(KEY_RECOVERY_COMPARE);
                    state.snapshot = state.handle.latest();
                    state.journal_size = state.handle.journal_size();
                    state.status.journal_bytes = state.journal_size;
                    state.scene_cache = None;
                }
                Err(reason) => {
                    let text = crate::tr!(
                        "recovery-discard-failed",
                        context: "Inline error bar when discarding recovered changes fails",
                        reason = reason
                    );
                    state.notify(Message::error(text).with_key(KEY_RECOVERY_FAILED).dismissible(true));
                }
            }
            true
        }
        _ => false,
    }
}
