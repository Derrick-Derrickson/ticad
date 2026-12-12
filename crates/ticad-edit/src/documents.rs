//! Shared bridge between the command registry (`board.open`, `board.close`, `board.switch`)
//! and the UI document manager (ARCH_UI_002, REQ_UI_192).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Summary of an open board document for `board.close` and `board.switch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenBoardEntry {
    pub label: String,
    pub path: Option<PathBuf>,
}

impl OpenBoardEntry {
    /// Returns `true` if `query` matches this entry's label, file name, or full path.
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return false;
        }
        if self.label == q {
            return true;
        }
        if let Some(p) = &self.path {
            if p.as_os_str() == q {
                return true;
            }
            if p.file_name().and_then(|n| n.to_str()) == Some(q) {
                return true;
            }
        }
        false
    }
}

/// View arrangement request queued by `window.tabs`, `window.tile`, `window.detach`, and `view.new`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewArrangeRequest {
    Tabs,
    Tile { horizontal: bool },
    Detach(Option<String>),
    NewView(Option<String>),
}

#[derive(Debug, Default)]
struct DocumentsBridge {
    attached: bool,
    boards: Vec<OpenBoardEntry>,
    active: Option<usize>,
    pending_opens: Vec<PathBuf>,
    pending_closes: Vec<Option<String>>,
    pending_switches: Vec<String>,
    pending_arranges: Vec<ViewArrangeRequest>,
}

/// Shared handle: the registry queues `board.close` and `board.switch` requests, and the UI
/// document manager drains and applies them on the UI thread.
#[derive(Clone, Debug, Default)]
pub struct DocumentsHandle(Arc<Mutex<DocumentsBridge>>);

impl DocumentsHandle {
    /// Update the list of open boards and the active index from the UI document manager.
    pub fn set_open_boards(&self, boards: Vec<OpenBoardEntry>, active: Option<usize>) {
        let mut guard = self.0.lock().unwrap();
        guard.attached = true;
        guard.boards = boards;
        guard.active = active;
    }

    /// Snapshot of open boards.
    pub fn open_boards(&self) -> Vec<OpenBoardEntry> {
        self.0.lock().unwrap().boards.clone()
    }

    /// Queue a `board.open` request when a UI document manager is attached.
    /// Returns `true` if queued to the UI, or `false` if no UI document manager is attached.
    pub fn request_open(&self, path: &Path) -> bool {
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return false;
        }
        guard.pending_opens.push(path.to_path_buf());
        true
    }

    /// Queue a `board.close` request when a UI document manager is attached.
    /// `target` is `None` (or empty) to close the active board, or `Some(name_or_path)`.
    pub fn request_close(&self, target: Option<&str>) -> Result<bool, String> {
        let target = target.map(str::trim).filter(|s| !s.is_empty());
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if guard.boards.is_empty() {
            return Err("board.close: no board open".into());
        }
        if let Some(t) = target
            && !guard.boards.iter().any(|b| b.matches(t))
        {
            return Err(format!("board.close: unknown board '{t}'"));
        }
        guard.pending_closes.push(target.map(ToOwned::to_owned));
        Ok(true)
    }

    /// Queue a `board.switch <board>` request when a UI document manager is attached.
    pub fn request_switch(&self, target: &str) -> Result<bool, String> {
        let target = target.trim();
        if target.is_empty() {
            return Err("board.switch: board name must not be empty".into());
        }
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if !guard.boards.iter().any(|b| b.matches(target)) {
            return Err(format!("board.switch: unknown board '{target}'"));
        }
        guard.pending_switches.push(target.to_owned());
        Ok(true)
    }

    /// Drain pending `(opens, closes, switches)` requests for the UI document manager to apply.
    pub fn take_requests(&self) -> (Vec<PathBuf>, Vec<Option<String>>, Vec<String>) {
        let mut guard = self.0.lock().unwrap();
        let opens = std::mem::take(&mut guard.pending_opens);
        let closes = std::mem::take(&mut guard.pending_closes);
        let switches = std::mem::take(&mut guard.pending_switches);
        (opens, closes, switches)
    }

    /// Queue a `window.tabs` request when a UI document manager is attached.
    pub fn request_tabs(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return false;
        }
        guard.pending_arranges.push(ViewArrangeRequest::Tabs);
        true
    }

    /// Queue a `window.tile` request when a UI document manager is attached.
    pub fn request_tile(&self, horizontal: bool) -> bool {
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return false;
        }
        guard
            .pending_arranges
            .push(ViewArrangeRequest::Tile { horizontal });
        true
    }

    /// Queue a `window.detach` request when a UI document manager is attached.
    /// `target` is `None` (or empty) to detach the active board, or `Some(name_or_path)`.
    pub fn request_detach(&self, target: Option<&str>) -> Result<bool, String> {
        let target = target.map(str::trim).filter(|s| !s.is_empty());
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if guard.boards.is_empty() {
            return Err("window.detach: no board open".into());
        }
        if let Some(t) = target
            && !guard.boards.iter().any(|b| b.matches(t))
        {
            return Err(format!("window.detach: unknown board '{t}'"));
        }
        guard
            .pending_arranges
            .push(ViewArrangeRequest::Detach(target.map(ToOwned::to_owned)));
        Ok(true)
    }

    /// Queue a `view.new` request when a UI document manager is attached.
    /// `target` is `None` (or empty) for the active board, or `Some(name_or_path)`.
    pub fn request_new_view(&self, target: Option<&str>) -> Result<bool, String> {
        let target = target.map(str::trim).filter(|s| !s.is_empty());
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if guard.boards.is_empty() {
            return Err("view.new: no board open".into());
        }
        if let Some(t) = target
            && !guard.boards.iter().any(|b| b.matches(t))
        {
            return Err(format!("view.new: unknown board '{t}'"));
        }
        guard
            .pending_arranges
            .push(ViewArrangeRequest::NewView(target.map(ToOwned::to_owned)));
        Ok(true)
    }

    /// Drain pending view arrangement requests for the UI to apply.
    pub fn take_arrange_requests(&self) -> Vec<ViewArrangeRequest> {
        let mut guard = self.0.lock().unwrap();
        std::mem::take(&mut guard.pending_arranges)
    }
}
