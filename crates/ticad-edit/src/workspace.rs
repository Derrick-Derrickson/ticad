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
    pending_saves: Vec<String>,
    pending_switches: Vec<String>,
    pending_board_setup: Vec<Option<String>>,
    workspaces: Vec<String>,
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

    /// Update the known workspace names (presets + user-saved) and active workspace from the UI.
    pub fn set_workspaces(&self, names: Vec<String>, active: Option<String>) {
        let mut guard = self.0.lock().unwrap();
        guard.attached = true;
        guard.workspaces = names;
        if active.is_some() {
            guard.active_layout = active;
        }
    }

    /// Queue a `workspace.save <name>` request when a UI workspace is attached.
    pub fn request_save(&self, name: &str) -> Result<bool, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("workspace.save: workspace name must not be empty".into());
        }
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        guard.pending_saves.push(name.to_owned());
        if !guard.workspaces.iter().any(|w| w.eq_ignore_ascii_case(name)) {
            guard.workspaces.push(name.to_owned());
        }
        Ok(true)
    }

    /// Queue a `workspace.switch <name>` request when a UI workspace is attached.
    pub fn request_switch(&self, name: &str) -> Result<bool, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("workspace.switch: workspace name must not be empty".into());
        }
        let mut guard = self.0.lock().unwrap();
        if !guard.attached {
            return Ok(false);
        }
        if !guard.workspaces.is_empty()
            && !guard.workspaces.iter().any(|w| w.eq_ignore_ascii_case(name))
        {
            return Err(format!("workspace.switch: unknown workspace '{name}'"));
        }
        guard.pending_switches.push(name.to_owned());
        Ok(true)
    }

    /// Drain pending `(saves, switches)` workspace requests for the UI to apply.
    pub fn take_workspace_requests(&self) -> (Vec<String>, Vec<String>) {
        let mut guard = self.0.lock().unwrap();
        let saves = std::mem::take(&mut guard.pending_saves);
        let switches = std::mem::take(&mut guard.pending_switches);
        (saves, switches)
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

    /// Queue a `board.setup [PAGE]` request when a UI workspace is attached.
    /// Returns `true` if queued, or `false` when no UI workspace is attached.
    pub fn request_board_setup(&self, page: Option<&str>) -> bool {
        let mut guard = self.0.lock().unwrap();
        if guard.attached {
            let trimmed = page
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            guard.pending_board_setup.push(trimmed);
            true
        } else {
            false
        }
    }

    /// Drain pending `board.setup` requests for the UI shell to apply.
    pub fn take_board_setup_requests(&self) -> Vec<Option<String>> {
        std::mem::take(&mut self.0.lock().unwrap().pending_board_setup)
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
