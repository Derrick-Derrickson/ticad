//! Persistent workspace layout, window geometry, floating windows, and workspace presets
//! (REQ_UI_190, ARCH_UI_002, UIG-005, UIG-025, UIG-026).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// The five workspace presets shipped with ticad (UIG-025).
pub const SHIPPED_WORKSPACE_PRESETS: [&str; 5] =
    ["Layout", "Placement", "Routing", "Review", "Agent"];

pub const DEFAULT_WORKSPACE_NAME: &str = "Layout";
const STORE_VERSION: u32 = 1;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Return the canonical shipped preset name if `name` matches one (case-insensitive).
pub fn shipped_preset_name(name: &str) -> Option<&'static str> {
    SHIPPED_WORKSPACE_PRESETS
        .iter()
        .copied()
        .find(|preset| preset.eq_ignore_ascii_case(name.trim()))
}

/// Persisted main window geometry (logical pixels and screen position).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: 1500,
            height: 950,
            maximized: false,
        }
    }
}

/// Serializable dock-tree node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StoredNode {
    Canvas,
    Panel(String),
    Tabs {
        children: Vec<StoredNode>,
        active: Option<String>,
    },
    Linear {
        horizontal: bool,
        children: Vec<StoredNode>,
        #[serde(default)]
        shares: Vec<f32>,
    },
}

/// Serializable floating viewport state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredFloatingPanel {
    pub id: String,
    pub position: Option<[f32; 2]>,
    pub size: [f32; 2],
}

/// Serializable dock edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoredDockEdge {
    Leading,
    Trailing,
    Top,
    Bottom,
    Center,
}

/// Serializable last-known panel location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoredLocation {
    Docked(StoredDockEdge),
    Floating,
}

/// Serializable snapshot of a workspace's panel layout.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredLayout {
    pub main_tree: Option<StoredNode>,
    pub bottom_tree: Option<StoredNode>,
    #[serde(default)]
    pub floating: Vec<StoredFloatingPanel>,
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(default)]
    pub last_location: BTreeMap<String, StoredLocation>,
    #[serde(default)]
    pub last_floating_pos: BTreeMap<String, [f32; 2]>,
}

/// Root JSON document persisted to `workspace.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceStoreData {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_workspace_name")]
    pub active_workspace: String,
    #[serde(default)]
    pub window_geometry: Option<WindowGeometry>,
    #[serde(default)]
    pub current_layout: Option<StoredLayout>,
    #[serde(default)]
    pub saved_workspaces: BTreeMap<String, StoredLayout>,
}

fn default_version() -> u32 {
    STORE_VERSION
}

fn default_workspace_name() -> String {
    DEFAULT_WORKSPACE_NAME.to_owned()
}

impl Default for WorkspaceStoreData {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            active_workspace: DEFAULT_WORKSPACE_NAME.to_owned(),
            window_geometry: None,
            current_layout: None,
            saved_workspaces: BTreeMap::new(),
        }
    }
}

/// Persistent store for panel layout, window geometry, and named workspaces.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceStore {
    path: Option<PathBuf>,
    data: WorkspaceStoreData,
    dirty: bool,
}

impl WorkspaceStore {
    /// Default per-user configuration directory (`<config_dir>/ticad`).
    pub fn default_config_dir() -> Option<PathBuf> {
        ticad_platform::config_dir().map(|d| d.join("ticad"))
    }

    /// Load workspace store from `state_dir/workspace.json` if `state_dir` is `Some`.
    /// Missing or malformed files fall back to the default store without error.
    pub fn load(state_dir: Option<&Path>) -> Self {
        let Some(dir) = state_dir else {
            return Self::default();
        };
        let path = dir.join("workspace.json");
        let data = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<WorkspaceStoreData>(&text).unwrap_or_default(),
            Err(_) => WorkspaceStoreData::default(),
        };
        Self {
            path: Some(path),
            data,
            dirty: false,
        }
    }

    /// Path to the backing `workspace.json` file, if persistence is enabled.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Saved window geometry, if any.
    pub fn window_geometry(&self) -> Option<WindowGeometry> {
        self.data.window_geometry
    }

    /// Update saved window geometry and mark dirty if changed.
    pub fn set_window_geometry(&mut self, geom: WindowGeometry) {
        if self.data.window_geometry != Some(geom) {
            self.data.window_geometry = Some(geom);
            self.dirty = true;
        }
    }

    /// Saved active panel layout, if any.
    pub fn current_layout(&self) -> Option<&StoredLayout> {
        self.data.current_layout.as_ref()
    }

    /// Update the active panel layout and mark dirty if changed.
    pub fn set_current_layout(&mut self, layout: StoredLayout) {
        if self.data.current_layout.as_ref() != Some(&layout) {
            self.data.current_layout = Some(layout);
            self.dirty = true;
        }
    }

    /// Name of the active workspace (shipped preset or user-saved).
    pub fn active_workspace(&self) -> &str {
        &self.data.active_workspace
    }

    /// Set the active workspace name and mark dirty if changed.
    pub fn set_active_workspace(&mut self, name: &str) {
        if self.data.active_workspace != name {
            self.data.active_workspace = name.to_owned();
            self.dirty = true;
        }
    }

    /// Look up a user-saved workspace by name (exact first, then case-insensitive).
    pub fn saved_workspace(&self, name: &str) -> Option<(&str, &StoredLayout)> {
        if let Some((k, v)) = self.data.saved_workspaces.get_key_value(name) {
            return Some((k.as_str(), v));
        }
        self.data
            .saved_workspaces
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(k, v)| (k.as_str(), v))
    }

    /// Save a named workspace layout (creating or overwriting) and mark it active.
    pub fn save_workspace(&mut self, name: &str, layout: StoredLayout) {
        let canonical = shipped_preset_name(name).unwrap_or(name).to_owned();
        self.data.saved_workspaces.insert(canonical.clone(), layout.clone());
        self.data.current_layout = Some(layout);
        self.data.active_workspace = canonical;
        self.dirty = true;
    }

    /// Remove any user-saved override for `name` (used by `workspace.reset` on shipped presets).
    pub fn remove_saved_workspace(&mut self, name: &str) {
        let key = self
            .data
            .saved_workspaces
            .keys()
            .find(|k| k.eq_ignore_ascii_case(name))
            .cloned();
        if let Some(k) = key {
            self.data.saved_workspaces.remove(&k);
            self.dirty = true;
        }
    }

    /// All available workspace names: the five shipped presets followed by user-saved names.
    pub fn available_workspaces(&self) -> Vec<String> {
        let mut names: Vec<String> = SHIPPED_WORKSPACE_PRESETS
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        for name in self.data.saved_workspaces.keys() {
            if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                names.push(name.clone());
            }
        }
        names
    }

    /// Persist to disk atomically if there are unsaved changes and a store path is configured.
    pub fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(path) = &self.path else {
            self.dirty = false;
            return;
        };
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let Ok(json) = serde_json::to_string_pretty(&self.data) else {
            return;
        };
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!("workspace.json.tmp.{}.{seq}", std::process::id()));
        if std::fs::write(&tmp, json).is_ok() {
            if std::fs::rename(&tmp, path).is_ok() {
                self.dirty = false;
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}
