//! Shared bridge between the command registry (`panel.show`, `workspace.reset`) and the UI
//! workspace (ARCH_UI_002, REQ_UI_189, REQ_UI_191).

use std::sync::{Arc, Mutex};

/// Summary of a registered panel for View > Panels toggles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelToggleEntry {
    pub id: String,
    pub title: String,
    pub visible: bool,
}

#[derive(Debug, Default)]
struct WorkspaceBridge {
    panels: Vec<PanelToggleEntry>,
    pending_shows: Vec<String>,
    pending_reset: bool,
}

/// Shared handle: the registry queues `panel.show` and `workspace.reset` requests, and the UI
/// workspace drains and applies them on the UI thread.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceHandle(Arc<Mutex<WorkspaceBridge>>);

impl WorkspaceHandle {
    /// Update the list of registered panels and their visibility from the UI workspace.
    pub fn set_panels(&self, panels: Vec<PanelToggleEntry>) {
        self.0.lock().unwrap().panels = panels;
    }

    /// Snapshot of registered panels for View > Panels toggles.
    pub fn panels(&self) -> Vec<PanelToggleEntry> {
        self.0.lock().unwrap().panels.clone()
    }

    /// Queue a `panel.show <id>` request. Returns an error if `id` is empty or if panels are
    /// registered and `id` is not among them.
    pub fn request_show(&self, id: &str) -> Result<(), String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("panel.show: panel id must not be empty".into());
        }
        let mut guard = self.0.lock().unwrap();
        if !guard.panels.is_empty() && !guard.panels.iter().any(|p| p.id == id) {
            return Err(format!("panel.show: unknown panel '{id}'"));
        }
        guard.pending_shows.push(id.to_owned());
        Ok(())
    }

    /// Queue a `workspace.reset` request.
    pub fn request_reset(&self) {
        self.0.lock().unwrap().pending_reset = true;
    }

    /// Drain pending show/reset requests for the UI workspace to apply.
    pub fn take_requests(&self) -> (Vec<String>, bool) {
        let mut guard = self.0.lock().unwrap();
        let shows = std::mem::take(&mut guard.pending_shows);
        let reset = std::mem::take(&mut guard.pending_reset);
        (shows, reset)
    }
}
