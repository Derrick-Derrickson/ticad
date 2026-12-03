//! Shared bridge between the command registry (`panel.show`, `workspace.reset`) and the UI
//! workspace (ARCH_UI_002, REQ_UI_189, REQ_UI_191).

use std::collections::BTreeMap;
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
    attached: bool,
    panels: Vec<PanelToggleEntry>,
    pending_shows: Vec<String>,
    pending_reset: bool,
    active_layout: Option<String>,
    panel_visibility: BTreeMap<String, bool>,
}

/// Shared handle: the registry queues `panel.show` and `workspace.reset` requests, and the UI
/// workspace drains and applies them on the UI thread.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceHandle(Arc<Mutex<WorkspaceBridge>>);

impl WorkspaceHandle {
    /// Update the list of registered panels and their visibility from the UI workspace.
    pub fn set_panels(&self, panels: Vec<PanelToggleEntry>) {
        let mut guard = self.0.lock().unwrap();
        guard.attached = true;
        guard.panels = panels;
    }

    /// Snapshot of registered panels for View > Panels toggles.
    pub fn panels(&self) -> Vec<PanelToggleEntry> {
        self.0.lock().unwrap().panels.clone()
    }

    /// Queue a `panel.show <id>` request when a UI workspace is attached.
    /// Returns `Ok(true)` if queued, `Ok(false)` when no UI workspace is attached,
    /// or `Err` if `id` is empty or unknown to the attached workspace.
    pub fn request_show(&self, id: &str) -> Result<bool, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("panel.show: panel id must not be empty".into());
        }
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if !guard.panels.iter().any(|p| p.id == id) {
            return Err(format!("panel.show: unknown panel '{id}'"));
        }
        guard.pending_shows.push(id.to_owned());
        Ok(true)
    }

    /// Queue a `workspace.reset` request when a UI workspace is attached.
    /// Returns `true` if queued, or `false` when no UI workspace is attached.
    pub fn request_reset(&self) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.attached {
            guard.pending_reset = true;
            true
        } else {
            false
        }
    }

    /// Drain pending show/reset requests for the UI workspace to apply.
    pub fn take_requests(&self) -> (Vec<String>, bool) {
        let mut guard = self.0.lock().unwrap();
        let shows = std::mem::take(&mut guard.pending_shows);
        let reset = std::mem::take(&mut guard.pending_reset);
        (shows, reset)
    }

    /// Apply a named layout preset and panel visibility map (used by `profile.switch`).
    pub fn apply_layout(&self, preset: &str, visibility: &BTreeMap<String, bool>) {
        let mut guard = self.0.lock().unwrap();
        let attached = guard.attached;
        guard.active_layout = Some(preset.to_owned());
        guard.panel_visibility = visibility.clone();
        let mut to_show = Vec::new();
        for panel in &mut guard.panels {
            if let Some(&vis) = visibility.get(&panel.id) {
                panel.visible = vis;
                if vis && attached {
                    to_show.push(panel.id.clone());
                }
            }
        }
        guard.pending_shows.extend(to_show);
    }

    /// Name of the currently active layout preset, if one has been applied.
    pub fn active_layout(&self) -> Option<String> {
        self.0.lock().unwrap().active_layout.clone()
    }

    /// Current panel visibility overrides applied by the active layout profile.
    pub fn panel_visibility(&self) -> BTreeMap<String, bool> {
        self.0.lock().unwrap().panel_visibility.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unattached_workspace_does_not_queue_requests() {
        let handle = WorkspaceHandle::default();
        assert_eq!(handle.request_show("properties"), Ok(false));
        assert_eq!(handle.request_show("layers"), Ok(false));
        assert!(!handle.request_reset());
        let (shows, reset) = handle.take_requests();
        assert!(shows.is_empty());
        assert!(!reset);
    }

    #[test]
    fn attached_workspace_validates_and_queues_requests() {
        let handle = WorkspaceHandle::default();
        handle.set_panels(vec![PanelToggleEntry {
            id: "properties".into(),
            title: "Properties".into(),
            visible: true,
        }]);
        assert_eq!(handle.request_show("properties"), Ok(true));
        assert!(handle.request_show("unknown").is_err());
        assert!(handle.request_reset());
        let (shows, reset) = handle.take_requests();
        assert_eq!(shows, vec!["properties"]);
        assert!(reset);
    }
}
