//! Dockable workspace over `egui_tiles` and egui viewports (ARCH_UI_002, REQ_UI_189, REQ_UI_191).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ticad_edit::{PanelToggleEntry, WorkspaceHandle};

use crate::app::ShellState;
use crate::panels::{DefaultPlacement, DockEdge, Panel, PanelToggle, MAX_PANELS_PER_TAB_GROUP};
use crate::workspace_store::{
    StoredDockEdge, StoredFloatingPanel, StoredLayout, StoredLocation, StoredNode,
};

/// A leaf pane inside the `egui_tiles` dock tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pane {
    Canvas,
    Panel(String),
}

/// State of a panel floating in its own egui viewport (native window, movable across monitors).
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingPanel {
    pub id: String,
    pub title: String,
    pub viewport_id: egui::ViewportId,
    pub position: Option<egui::Pos2>,
    pub size: egui::Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelLocation {
    Docked(DockEdge),
    Floating,
}

/// Structural representation of a dock tree for deterministic layout comparison (`workspace.reset`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutNode {
    Canvas,
    Panel(String),
    Tabs {
        children: Vec<LayoutNode>,
        active: Option<String>,
    },
    Linear {
        horizontal: bool,
        children: Vec<LayoutNode>,
    },
}

/// Deterministic snapshot of the entire workspace layout (trees, floating windows, hidden panels).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutSnapshot {
    pub main_tree: Option<LayoutNode>,
    pub bottom_tree: Option<LayoutNode>,
    pub floating: Vec<String>,
    pub hidden: BTreeSet<String>,
}

#[derive(Clone, Debug)]
struct DockSlots {
    leading: Vec<egui_tiles::TileId>,
    top: Vec<egui_tiles::TileId>,
    center: egui_tiles::TileId,
    below_center: Vec<egui_tiles::TileId>,
    trailing: Vec<egui_tiles::TileId>,
}

/// Manages all registered [`Panel`]s, their dock trees, floating viewports, and default layout reset.
pub struct Workspace {
    pub tree: egui_tiles::Tree<Pane>,
    pub bottom_tree: Option<egui_tiles::Tree<Pane>>,
    panels: HashMap<String, Box<dyn Panel>>,
    panel_order: Vec<String>,
    defaults: HashMap<String, DefaultPlacement>,
    floating: BTreeMap<String, FloatingPanel>,
    hidden: BTreeSet<String>,
    last_location: HashMap<String, PanelLocation>,
    last_floating_pos: HashMap<String, egui::Pos2>,
    focus_panel: Option<String>,
    pending_focus: Option<String>,
    handle: Option<WorkspaceHandle>,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    /// Create an empty workspace with just the central board canvas.
    pub fn new() -> Self {
        let mut tiles = egui_tiles::Tiles::default();
        let canvas = tiles.insert_pane(Pane::Canvas);
        let tree = egui_tiles::Tree::new(egui::Id::unique("ticad_dock"), canvas, tiles);
        Self {
            tree,
            bottom_tree: None,
            panels: HashMap::new(),
            panel_order: Vec::new(),
            defaults: HashMap::new(),
            floating: BTreeMap::new(),
            hidden: BTreeSet::new(),
            last_location: HashMap::new(),
            last_floating_pos: HashMap::new(),
            focus_panel: None,
            pending_focus: None,
            handle: None,
        }
    }

    /// Attach a [`WorkspaceHandle`] so `panel.show` and `workspace.reset` commands sync with the UI.
    pub fn attach_handle(&mut self, handle: WorkspaceHandle) {
        self.handle = Some(handle);
        self.sync_handle_panels();
    }

    /// Return the attached [`WorkspaceHandle`], if any.
    pub fn handle(&self) -> Option<&WorkspaceHandle> {
        self.handle.as_ref()
    }

    fn sync_handle_panels(&self) {
        let Some(handle) = &self.handle else { return };
        let entries = self
            .panel_toggles()
            .into_iter()
            .map(|t| PanelToggleEntry {
                id: t.id,
                title: t.title,
                visible: t.visible,
            })
            .collect();
        handle.set_panels(entries);
    }

    /// Drain and apply any `panel.show` or `workspace.reset` requests from the command registry.
    /// Returns `true` if the workspace changed and needs a redraw.
    pub fn poll_requests(&mut self) -> bool {
        let Some(handle) = self.handle.clone() else {
            return false;
        };
        let (shows, reset) = handle.take_requests();
        let mut changed = false;
        if reset {
            self.reset();
            changed = true;
        }
        for id in shows {
            if self.show_panel(&id) {
                changed = true;
            }
        }
        changed
    }

    /// Register a panel docked and visible on `edge`.
    pub fn add_panel(&mut self, panel: Box<dyn Panel>, edge: DockEdge) {
        self.add_panel_with_default(panel, DefaultPlacement::docked(edge));
    }

    /// Register a panel with an explicit [`DefaultPlacement`] for `workspace.reset`.
    pub fn add_panel_with_default(&mut self, panel: Box<dyn Panel>, default: DefaultPlacement) {
        let id = panel.id().to_owned();
        let replacing = self.panels.contains_key(&id);
        if !replacing {
            self.panel_order.push(id.clone());
        }
        self.panels.insert(id.clone(), panel);
        self.defaults.insert(id.clone(), default);
        if replacing {
            // Rebuild from `panel_order` so replacing an existing panel ID in place keeps both
            // the live layout and `workspace.reset` consistent with the original registration order.
            self.reset();
        } else {
            self.apply_default_placement(&id, default);
            self.sync_handle_panels();
        }
    }

    fn apply_default_placement(&mut self, id: &str, default: DefaultPlacement) {
        if !default.visible {
            self.hidden.insert(id.to_owned());
            self.last_location
                .insert(id.to_owned(), PanelLocation::Docked(default.edge));
            return;
        }
        if let Some(group) = default.tab_group {
            // Find an existing visible partner in the same (edge, group) whose tab container
            // still has room under UIG-020 (at most MAX_PANELS_PER_TAB_GROUP panels per tab group).
            let partner = self
                .panel_order
                .iter()
                .rev()
                .find(|other| {
                    other.as_str() != id
                        && !self.hidden.contains(other.as_str())
                        && self.is_panel_placed(other.as_str())
                        && self.defaults.get(other.as_str()).is_some_and(|d| {
                            d.visible && d.edge == default.edge && d.tab_group == Some(group)
                        })
                        && self.panel_tab_group_size(other.as_str()) < MAX_PANELS_PER_TAB_GROUP
                })
                .cloned();
            if let Some(partner) = partner
                && self.tab_panel(id, &partner)
            {
                return;
            }
        }
        self.dock_panel_in_new_slot(id, default.edge);
    }

    fn panel_tab_group_size(&self, id: &str) -> usize {
        let count_in = |tiles: &egui_tiles::Tiles<Pane>| -> Option<usize> {
            let tile_id = find_panel_tile(tiles, id)?;
            for (_, tile) in tiles.iter() {
                if let egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) = tile
                    && tabs.children.contains(&tile_id)
                {
                    return Some(tabs.children.len());
                }
            }
            Some(1)
        };
        count_in(&self.tree.tiles)
            .or_else(|| {
                self.bottom_tree
                    .as_ref()
                    .and_then(|t| count_in(&t.tiles))
            })
            .unwrap_or(0)
    }

    /// Registered panel IDs in registration order.
    pub fn registered_panel_ids(&self) -> &[String] {
        &self.panel_order
    }

    /// View > Panels toggle entries for every registered panel (UIG-021).
    pub fn panel_toggles(&self) -> Vec<PanelToggle> {
        self.panel_order
            .iter()
            .filter_map(|id| {
                self.panels.get(id).map(|p| PanelToggle {
                    id: id.clone(),
                    title: p.title(),
                    visible: self.is_panel_visible(id),
                })
            })
            .collect()
    }

    /// Draw View > Panels toggle items into a menu `Ui`.
    pub fn view_panels_menu_ui(&mut self, ui: &mut egui::Ui) {
        for toggle in self.panel_toggles() {
            let mut checked = toggle.visible;
            if ui.checkbox(&mut checked, &toggle.title).clicked() {
                if checked {
                    self.show_panel(&toggle.id);
                } else {
                    self.hide_panel(&toggle.id);
                }
                ui.close();
            }
        }
    }

    /// Most recently focused panel ID (set by `show_panel` / `panel.show`).
    pub fn active_focus_panel(&self) -> Option<&str> {
        self.focus_panel.as_deref()
    }

    /// Whether `id` is currently visible (either docked or floating).
    pub fn is_panel_visible(&self, id: &str) -> bool {
        self.panels.contains_key(id) && !self.hidden.contains(id)
    }

    /// Whether `id` is currently floating in its own viewport.
    pub fn is_panel_floating(&self, id: &str) -> bool {
        self.floating.contains_key(id)
    }

    /// Snapshot of currently floating panels.
    pub fn floating_panels(&self) -> Vec<&FloatingPanel> {
        self.floating.values().collect()
    }

    /// Set the screen position of a floating panel (e.g. moving it to another monitor).
    pub fn set_floating_position(&mut self, id: &str, pos: egui::Pos2) -> bool {
        if let Some(fp) = self.floating.get_mut(id) {
            fp.position = Some(pos);
            self.last_floating_pos.insert(id.to_owned(), pos);
            true
        } else {
            false
        }
    }

    /// Which dock edge `id` currently occupies, or `None` if floating or hidden.
    pub fn panel_dock_edge(&self, id: &str) -> Option<DockEdge> {
        if self.hidden.contains(id) || self.floating.contains_key(id) {
            return None;
        }
        if self
            .bottom_tree
            .as_ref()
            .is_some_and(|t| find_panel_tile(&t.tiles, id).is_some())
        {
            return Some(DockEdge::Bottom);
        }
        let tile = find_panel_tile(&self.tree.tiles, id)?;
        let slots = self.resolve_slots()?;
        if slots
            .leading
            .iter()
            .any(|&root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Leading)
        } else if slots
            .trailing
            .iter()
            .any(|&root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Trailing)
        } else if slots
            .top
            .iter()
            .any(|&root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Top)
        } else if subtree_contains(&self.tree.tiles, slots.center, tile)
            || slots
                .below_center
                .iter()
                .any(|&root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Center)
        } else {
            None
        }
    }

    /// Returns `true` if panels `a` and `b` share the same `Tabs` container.
    pub fn are_panels_tabbed(&self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        let in_same = |tiles: &egui_tiles::Tiles<Pane>| -> bool {
            let (Some(ta), Some(tb)) = (find_panel_tile(tiles, a), find_panel_tile(tiles, b))
            else {
                return false;
            };
            tiles.iter().any(|(_, tile)| {
                matches!(
                    tile,
                    egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))
                        if tabs.children.contains(&ta) && tabs.children.contains(&tb)
                )
            })
        };
        in_same(&self.tree.tiles)
            || self
                .bottom_tree
                .as_ref()
                .is_some_and(|t| in_same(&t.tiles))
    }

    /// Dock panel `id` onto `edge`.
    pub fn dock_panel(&mut self, id: &str, edge: DockEdge) -> bool {
        self.dock_panel_inner(id, edge, false)
    }

    /// Dock panel `id` onto `edge` in its own slot rather than merging into an existing tab group.
    fn dock_panel_in_new_slot(&mut self, id: &str, edge: DockEdge) -> bool {
        self.dock_panel_inner(id, edge, true)
    }

    fn dock_panel_inner(&mut self, id: &str, edge: DockEdge, new_slot: bool) -> bool {
        if !self.panels.contains_key(id) {
            return false;
        }
        self.remove_panel_everywhere(id);
        self.hidden.remove(id);
        self.last_location
            .insert(id.to_owned(), PanelLocation::Docked(edge));

        match edge {
            DockEdge::Center => {
                let mut slots = self.resolve_slots_mut();
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                slots.center = push_to_tabs_in(&mut self.tree.tiles, slots.center, pane_id);
                self.rebuild_dock_layout_with(slots);
            }
            DockEdge::Leading => {
                let mut slots = self.resolve_slots_mut();
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                push_into_edge_slots(
                    &mut self.tree.tiles,
                    &mut slots.leading,
                    pane_id,
                    egui_tiles::LinearDir::Vertical,
                    new_slot,
                );
                self.rebuild_dock_layout_with(slots);
            }
            DockEdge::Trailing => {
                let mut slots = self.resolve_slots_mut();
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                push_into_edge_slots(
                    &mut self.tree.tiles,
                    &mut slots.trailing,
                    pane_id,
                    egui_tiles::LinearDir::Vertical,
                    new_slot,
                );
                self.rebuild_dock_layout_with(slots);
            }
            DockEdge::Top => {
                let mut slots = self.resolve_slots_mut();
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                push_into_edge_slots(
                    &mut self.tree.tiles,
                    &mut slots.top,
                    pane_id,
                    egui_tiles::LinearDir::Horizontal,
                    new_slot,
                );
                self.rebuild_dock_layout_with(slots);
            }
            DockEdge::Bottom => {
                if let Some(bottom_tree) = &mut self.bottom_tree {
                    let pane_id = bottom_tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                    if let Some(root) = bottom_tree.root {
                        bottom_tree.root = Some(if new_slot {
                            push_to_linear_slot(
                                &mut bottom_tree.tiles,
                                root,
                                pane_id,
                                egui_tiles::LinearDir::Horizontal,
                            )
                        } else {
                            push_to_edge_slot(
                                &mut bottom_tree.tiles,
                                root,
                                pane_id,
                                egui_tiles::LinearDir::Horizontal,
                            )
                        });
                    } else {
                        bottom_tree.root = Some(bottom_tree.tiles.insert_tab_tile(vec![pane_id]));
                    }
                } else {
                    let mut tiles = egui_tiles::Tiles::default();
                    let pane_id = tiles.insert_pane(Pane::Panel(id.to_owned()));
                    let tabs = tiles.insert_tab_tile(vec![pane_id]);
                    self.bottom_tree = Some(egui_tiles::Tree::new(
                        egui::Id::unique("ticad_bottom_dock"),
                        tabs,
                        tiles,
                    ));
                }
            }
        }
        self.sync_handle_panels();
        true
    }

    /// Tab panel `id` together with `target_id`.
    pub fn tab_panel(&mut self, id: &str, target_id: &str) -> bool {
        if id == target_id
            || !self.panels.contains_key(id)
            || !self.panels.contains_key(target_id)
        {
            return false;
        }
        // Ensure target is docked somewhere so we have a container to tab into.
        if self.panel_dock_edge(target_id).is_none() {
            let fallback = self
                .defaults
                .get(target_id)
                .map(|d| d.edge)
                .unwrap_or(DockEdge::Trailing);
            self.dock_panel(target_id, fallback);
        }

        self.remove_panel_everywhere(id);
        self.hidden.remove(id);

        if let Some(target_tile) = find_panel_tile(&self.tree.tiles, target_id) {
            let mut slots = self.resolve_slots_mut();
            let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
            let container = insert_into_tab_with(&mut self.tree, target_tile, pane_id);
            update_slot_after_tab_wrap(&mut slots, target_tile, container);
            self.rebuild_dock_layout_with(slots);
            if let Some(edge) = self.panel_dock_edge(target_id) {
                self.last_location
                    .insert(id.to_owned(), PanelLocation::Docked(edge));
            }
            self.sync_handle_panels();
            return true;
        }

        if let Some(bottom_tree) = &mut self.bottom_tree
            && let Some(target_tile) = find_panel_tile(&bottom_tree.tiles, target_id)
        {
            let pane_id = bottom_tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
            let container = insert_into_tab_with(bottom_tree, target_tile, pane_id);
            if bottom_tree.root == Some(target_tile) {
                bottom_tree.root = Some(container);
            }
            self.last_location
                .insert(id.to_owned(), PanelLocation::Docked(DockEdge::Bottom));
            self.sync_handle_panels();
            return true;
        }

        false
    }

    /// Float panel `id` as an independent egui viewport (native window).
    pub fn float_panel(&mut self, id: &str) -> bool {
        let Some(panel) = self.panels.get(id) else {
            return false;
        };
        let title = panel.title();
        let prev_pos = self
            .floating
            .get(id)
            .and_then(|f| f.position)
            .or_else(|| self.last_floating_pos.get(id).copied());
        self.remove_panel_everywhere(id);
        self.hidden.remove(id);
        self.last_location
            .insert(id.to_owned(), PanelLocation::Floating);
        self.floating.insert(
            id.to_owned(),
            FloatingPanel {
                id: id.to_owned(),
                title,
                viewport_id: egui::ViewportId::from_hash_of(("ticad_panel_viewport", id)),
                position: prev_pos,
                size: egui::vec2(320.0, 420.0),
            },
        );
        self.sync_handle_panels();
        true
    }

    /// Hide panel `id` while preserving its last dock/float location.
    pub fn hide_panel(&mut self, id: &str) -> bool {
        if !self.panels.contains_key(id) {
            return false;
        }
        if let Some(edge) = self.panel_dock_edge(id) {
            self.last_location
                .insert(id.to_owned(), PanelLocation::Docked(edge));
        } else if self.is_panel_floating(id) {
            self.last_location
                .insert(id.to_owned(), PanelLocation::Floating);
        }
        self.remove_panel_everywhere(id);
        self.hidden.insert(id.to_owned());
        if self.focus_panel.as_deref() == Some(id) {
            self.focus_panel = None;
        }
        if self.pending_focus.as_deref() == Some(id) {
            self.pending_focus = None;
        }
        self.sync_handle_panels();
        true
    }

    /// Look up a registered panel by ID and downcast to `P`.
    pub fn panel<P: Panel + 'static>(&self, id: &str) -> Option<&P> {
        self.panels
            .get(id)
            .and_then(|p| p.as_any())
            .and_then(|a| a.downcast_ref::<P>())
    }

    /// Look up a registered panel's optional minimum height when docked at the bottom.
    pub fn panel_min_bottom_dock_height(&self, id: &str) -> Option<f32> {
        self.panels
            .get(id)
            .and_then(|p| p.min_bottom_dock_height())
    }

    /// Look up a registered panel by ID and mutably downcast to `P`.
    pub fn panel_mut<P: Panel + 'static>(&mut self, id: &str) -> Option<&mut P> {
        self.panels
            .get_mut(id)
            .and_then(|p| p.as_any_mut())
            .and_then(|a| a.downcast_mut::<P>())
    }

    /// Show and focus panel `id`, restoring its last dock/float location (or default edge).
    pub fn show_panel(&mut self, id: &str) -> bool {
        if !self.panels.contains_key(id) {
            return false;
        }
        if self.hidden.remove(id) || !self.is_panel_placed(id) {
            let loc = self.last_location.get(id).copied().unwrap_or_else(|| {
                let edge = self
                    .defaults
                    .get(id)
                    .map(|d| d.edge)
                    .unwrap_or(DockEdge::Trailing);
                PanelLocation::Docked(edge)
            });
            match loc {
                PanelLocation::Docked(edge) => {
                    self.dock_panel(id, edge);
                }
                PanelLocation::Floating => {
                    self.float_panel(id);
                }
            }
        }
        self.activate_panel_tab(id);
        self.focus_panel = Some(id.to_owned());
        self.pending_focus = Some(id.to_owned());
        self.sync_handle_panels();
        true
    }

    /// Toggle visibility of panel `id`.
    pub fn toggle_panel(&mut self, id: &str) -> bool {
        if self.is_panel_visible(id) {
            self.hide_panel(id)
        } else {
            self.show_panel(id)
        }
    }

    /// Restore the default layout of all registered panels (REQ_UI_191).
    pub fn reset(&mut self) {
        let mut tiles = egui_tiles::Tiles::default();
        let canvas = tiles.insert_pane(Pane::Canvas);
        self.tree = egui_tiles::Tree::new(egui::Id::unique("ticad_dock"), canvas, tiles);
        self.bottom_tree = None;
        self.floating.clear();
        self.hidden.clear();
        self.last_location.clear();
        self.last_floating_pos.clear();
        self.focus_panel = None;
        self.pending_focus = None;

        let order = self.panel_order.clone();
        for id in order {
            if let Some(&default) = self.defaults.get(&id) {
                self.apply_default_placement(&id, default);
            }
        }
        self.sync_handle_panels();
    }

    /// Capture a deterministic structural snapshot of the current workspace layout.
    pub fn layout_snapshot(&self) -> LayoutSnapshot {
        LayoutSnapshot {
            main_tree: self
                .tree
                .root
                .and_then(|r| snapshot_tree(&self.tree.tiles, r)),
            bottom_tree: self
                .bottom_tree
                .as_ref()
                .and_then(|t| t.root.and_then(|r| snapshot_tree(&t.tiles, r))),
            floating: self.floating.keys().cloned().collect(),
            hidden: self.hidden.clone(),
        }
    }

    /// Export the full workspace layout (trees, shares, floating windows, hidden panels) for persistence.
    pub fn export_layout(&self) -> StoredLayout {
        let main_tree = self
            .tree
            .root
            .and_then(|r| export_tree(&self.tree.tiles, r));
        let bottom_tree = self
            .bottom_tree
            .as_ref()
            .and_then(|t| t.root.and_then(|r| export_tree(&t.tiles, r)));
        let floating = self
            .floating
            .values()
            .map(|fp| StoredFloatingPanel {
                id: fp.id.clone(),
                position: fp.position.map(|p| [p.x, p.y]),
                size: [fp.size.x, fp.size.y],
            })
            .collect();
        let hidden = self.hidden.iter().cloned().collect();
        let last_location = self
            .last_location
            .iter()
            .map(|(k, v)| (k.clone(), to_stored_location(*v)))
            .collect();
        let last_floating_pos = self
            .last_floating_pos
            .iter()
            .map(|(k, p)| (k.clone(), [p.x, p.y]))
            .collect();
        StoredLayout {
            main_tree,
            bottom_tree,
            floating,
            hidden,
            last_location,
            last_floating_pos,
        }
    }

    /// Restore a previously exported [`StoredLayout`]. Unknown panel IDs are ignored gracefully,
    /// and any newly registered panels not present in `layout` receive their default placement.
    pub fn apply_stored_layout(&mut self, layout: &StoredLayout) {
        let mut main_tiles = egui_tiles::Tiles::default();
        let main_root = layout
            .main_tree
            .as_ref()
            .and_then(|n| import_tree(&mut main_tiles, n, &self.panels))
            .filter(|_| tree_has_canvas(&main_tiles))
            .unwrap_or_else(|| {
                main_tiles = egui_tiles::Tiles::default();
                main_tiles.insert_pane(Pane::Canvas)
            });
        self.tree = egui_tiles::Tree::new(egui::Id::unique("ticad_dock"), main_root, main_tiles);

        self.bottom_tree = layout.bottom_tree.as_ref().and_then(|n| {
            let mut tiles = egui_tiles::Tiles::default();
            let root = import_tree(&mut tiles, n, &self.panels)?;
            Some(egui_tiles::Tree::new(
                egui::Id::unique("ticad_bottom_dock"),
                root,
                tiles,
            ))
        });

        self.floating.clear();
        for fp in &layout.floating {
            let Some(panel) = self.panels.get(&fp.id) else {
                continue;
            };
            self.floating.insert(
                fp.id.clone(),
                FloatingPanel {
                    id: fp.id.clone(),
                    title: panel.title(),
                    viewport_id: egui::ViewportId::from_hash_of(("ticad_floating_panel", &fp.id)),
                    position: fp.position.map(|[x, y]| egui::pos2(x, y)),
                    size: egui::vec2(fp.size[0].max(160.0), fp.size[1].max(120.0)),
                },
            );
        }

        self.hidden = layout
            .hidden
            .iter()
            .filter(|id| self.panels.contains_key(id.as_str()))
            .cloned()
            .collect();

        self.last_location = layout
            .last_location
            .iter()
            .filter(|(id, _)| self.panels.contains_key(id.as_str()))
            .map(|(id, loc)| (id.clone(), from_stored_location(*loc)))
            .collect();

        self.last_floating_pos = layout
            .last_floating_pos
            .iter()
            .filter(|(id, _)| self.panels.contains_key(id.as_str()))
            .map(|(id, [x, y])| (id.clone(), egui::pos2(*x, *y)))
            .collect();

        self.focus_panel = None;
        self.pending_focus = None;

        // Ensure any registered panel absent from the saved layout still gets its default placement.
        let order = self.panel_order.clone();
        for id in order {
            if !self.is_panel_placed(&id)
                && !self.hidden.contains(&id)
                && let Some(&default) = self.defaults.get(&id)
            {
                self.apply_default_placement(&id, default);
            }
        }
        self.sync_handle_panels();
    }

    /// Apply one of the five shipped workspace presets (UIG-025).
    ///
    /// TODO(UIG-025): `unplaced` and `comments` panels are not implemented yet and are
    /// skipped if unregistered; Placement toolbox ordering, Routing tool-options mode,
    /// and Review hiding of editing toolbars will be wired when those regions support
    /// preset overrides.
    pub fn apply_shipped_preset(&mut self, preset: &str) {
        self.reset();
        match preset {
            "Placement" => {
                self.hide_panel("nets");
                self.dock_panel("objects", DockEdge::Trailing);
                self.dock_panel("unplaced", DockEdge::Trailing);
            }
            "Routing" => {
                self.dock_panel("nets", DockEdge::Trailing);
                self.show_panel("nets");
                self.dock_panel("violations", DockEdge::Bottom);
                self.show_panel("violations");
            }
            "Review" => {
                self.dock_panel("violations", DockEdge::Trailing);
                self.show_panel("violations");
                self.dock_panel("comments", DockEdge::Trailing);
                self.show_panel("comments");
                self.dock_panel("overview", DockEdge::Trailing);
                self.show_panel("overview");
            }
            "Agent" => {
                self.dock_panel("agent", DockEdge::Trailing);
                self.show_panel("agent");
                self.dock_panel("console", DockEdge::Trailing);
                self.show_panel("console");
                self.hide_panel("properties");
            }
            _ => {}
        }
        self.focus_panel = None;
        self.pending_focus = None;
        self.sync_handle_panels();
    }

    /// Sync available workspace names and active workspace to the [`WorkspaceHandle`].
    pub fn sync_handle_workspaces(&self, names: Vec<String>, active: &str) {
        if let Some(handle) = &self.handle {
            handle.set_workspaces(names, Some(active.to_owned()));
        }
    }

    /// Render any floating panels as egui viewports (native windows).
    pub fn draw_floating_viewports(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        let ids: Vec<String> = self.floating.keys().cloned().collect();
        let mut to_hide = Vec::new();

        for id in ids {
            let Some(fp) = self.floating.get(&id).cloned() else {
                continue;
            };
            let focus = if self.pending_focus.as_deref() == Some(id.as_str()) {
                self.pending_focus = None;
                true
            } else {
                false
            };
            let panels = &mut self.panels;
            let live_title = panels
                .get(&id)
                .map(|p| p.title())
                .unwrap_or_else(|| fp.title.clone());
            let mut observed_pos: Option<egui::Pos2> = None;
            if ctx.embed_viewports() {
                let mut open = true;
                let mut win = egui::Window::new(&live_title)
                    .id(egui::Id::unique(("ticad_floating_panel", &id)))
                    .collapsible(false)
                    .default_size(fp.size)
                    .open(&mut open);
                if let Some(pos) = fp.position
                    && ctx.viewport_rect().contains(pos)
                {
                    win = win.default_pos(pos);
                }
                let resp = win.show(ctx, |ui| {
                    if let Some(panel) = panels.get_mut(&id) {
                        panel.ui(ui, state);
                    }
                });
                if let Some(inner) = resp {
                    observed_pos = Some(inner.response.rect.min);
                }
                if !open {
                    to_hide.push(id.clone());
                }
            } else {
                let mut builder = egui::ViewportBuilder::default()
                    .with_title(live_title)
                    .with_inner_size(fp.size);
                if let Some(pos) = fp.position {
                    builder = builder.with_position(pos);
                }
                ctx.show_viewport_immediate(fp.viewport_id, builder, |ui, _class| {
                    if focus {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    if let Some(rect) = ui.ctx().input(|i| i.viewport().outer_rect) {
                        observed_pos = Some(rect.min);
                    }
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        to_hide.push(id.clone());
                        return;
                    }
                    if let Some(panel) = panels.get_mut(&id) {
                        panel.ui(ui, state);
                    }
                });
            }
            if let Some(pos) = observed_pos {
                if let Some(entry) = self.floating.get_mut(&id) {
                    entry.position = Some(pos);
                }
                self.last_floating_pos.insert(id, pos);
            }
        }

        if !to_hide.is_empty() {
            for id in to_hide {
                self.hide_panel(&id);
            }
            ctx.request_repaint();
        }
    }

    /// Borrow mutable panel map for `DockBehavior` rendering.
    pub(crate) fn panels_mut(&mut self) -> &mut HashMap<String, Box<dyn Panel>> {
        &mut self.panels
    }

    fn is_panel_placed(&self, id: &str) -> bool {
        self.floating.contains_key(id)
            || find_panel_tile(&self.tree.tiles, id).is_some()
            || self
                .bottom_tree
                .as_ref()
                .is_some_and(|t| find_panel_tile(&t.tiles, id).is_some())
    }

    fn activate_panel_tab(&mut self, id: &str) {
        if let Some(tile_id) = find_panel_tile(&self.tree.tiles, id) {
            activate_tab_containing(&mut self.tree.tiles, tile_id);
        }
        if let Some(bottom_tree) = &mut self.bottom_tree
            && let Some(tile_id) = find_panel_tile(&bottom_tree.tiles, id)
        {
            activate_tab_containing(&mut bottom_tree.tiles, tile_id);
        }
    }

    fn remove_panel_everywhere(&mut self, id: &str) {
        self.floating.remove(id);

        if let Some(tile_id) = find_panel_tile(&self.tree.tiles, id) {
            remove_tile_from(&mut self.tree.tiles, tile_id);
            let slots = self.resolve_slots_mut();
            self.rebuild_dock_layout_with(slots);
        }

        if let Some(bottom_tree) = &mut self.bottom_tree
            && let Some(tile_id) = find_panel_tile(&bottom_tree.tiles, id)
        {
            remove_tile_from(&mut bottom_tree.tiles, tile_id);
            let empty = bottom_tree
                .root
                .is_none_or(|r| is_empty_container(&bottom_tree.tiles, r));
            if empty {
                self.bottom_tree = None;
            }
        }
    }

    fn resolve_slots(&self) -> Option<DockSlots> {
        let canvas_tile = find_canvas_tile(&self.tree.tiles)?;
        let root = self.tree.root?;

        let (leading, center_col, trailing) = match self.tree.tiles.get(root) {
            Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin)))
                if lin.dir == egui_tiles::LinearDir::Horizontal =>
            {
                if let Some(idx) = lin
                    .children
                    .iter()
                    .position(|&c| subtree_contains(&self.tree.tiles, c, canvas_tile))
                {
                    let leading = lin.children[..idx]
                        .iter()
                        .copied()
                        .filter(|&c| !is_empty_container(&self.tree.tiles, c))
                        .collect();
                    let trailing = lin.children[idx + 1..]
                        .iter()
                        .copied()
                        .filter(|&c| !is_empty_container(&self.tree.tiles, c))
                        .collect();
                    (leading, lin.children[idx], trailing)
                } else {
                    (Vec::new(), root, Vec::new())
                }
            }
            _ => (Vec::new(), root, Vec::new()),
        };

        let (top, center, below_center) = match self.tree.tiles.get(center_col) {
            Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin)))
                if lin.dir == egui_tiles::LinearDir::Vertical =>
            {
                if let Some(idx) = lin
                    .children
                    .iter()
                    .position(|&c| subtree_contains(&self.tree.tiles, c, canvas_tile))
                {
                    let top = lin.children[..idx]
                        .iter()
                        .copied()
                        .filter(|&c| !is_empty_container(&self.tree.tiles, c))
                        .collect();
                    let below_center = lin.children[idx + 1..]
                        .iter()
                        .copied()
                        .filter(|&c| !is_empty_container(&self.tree.tiles, c))
                        .collect();
                    (top, lin.children[idx], below_center)
                } else {
                    (Vec::new(), center_col, Vec::new())
                }
            }
            _ => (Vec::new(), center_col, Vec::new()),
        };

        Some(DockSlots {
            leading,
            top,
            center,
            below_center,
            trailing,
        })
    }

    fn resolve_slots_mut(&mut self) -> DockSlots {
        if let Some(slots) = self.resolve_slots() {
            slots
        } else {
            let canvas = find_canvas_tile(&self.tree.tiles)
                .unwrap_or_else(|| self.tree.tiles.insert_pane(Pane::Canvas));
            DockSlots {
                leading: Vec::new(),
                top: Vec::new(),
                center: canvas,
                below_center: Vec::new(),
                trailing: Vec::new(),
            }
        }
    }

    fn rebuild_dock_layout_with(&mut self, slots: DockSlots) {
        let center_col = if slots.top.is_empty() && slots.below_center.is_empty() {
            slots.center
        } else {
            let mut col_children =
                Vec::with_capacity(slots.top.len() + 1 + slots.below_center.len());
            for id in slots.top {
                col_children.push((id, 1.0));
            }
            col_children.push((slots.center, 5.0));
            for id in slots.below_center {
                col_children.push((id, 1.0));
            }
            let ids: Vec<egui_tiles::TileId> = col_children.iter().map(|(id, _)| *id).collect();
            let mut lin = egui_tiles::Linear::new(egui_tiles::LinearDir::Vertical, ids);
            for (id, share) in col_children {
                lin.shares.set_share(id, share);
            }
            self.tree.tiles.insert_container(lin)
        };

        let mut row_children = Vec::with_capacity(slots.leading.len() + 1 + slots.trailing.len());
        for id in slots.leading {
            row_children.push((id, 1.0));
        }
        row_children.push((center_col, 6.0));
        for id in slots.trailing {
            row_children.push((id, 1.0));
        }

        if row_children.len() == 1 {
            self.tree.root = Some(center_col);
        } else {
            let ids: Vec<egui_tiles::TileId> = row_children.iter().map(|(id, _)| *id).collect();
            let mut lin = egui_tiles::Linear::new(egui_tiles::LinearDir::Horizontal, ids);
            for (id, share) in row_children {
                lin.shares.set_share(id, share);
            }
            self.tree.root = Some(self.tree.tiles.insert_container(lin));
        }
    }
}

fn push_into_edge_slots(
    tiles: &mut egui_tiles::Tiles<Pane>,
    edge_slots: &mut Vec<egui_tiles::TileId>,
    pane_id: egui_tiles::TileId,
    split_dir: egui_tiles::LinearDir,
    new_slot: bool,
) {
    if let Some(target) = edge_slots.last_mut() {
        *target = if new_slot {
            push_to_linear_slot(tiles, *target, pane_id, split_dir)
        } else {
            push_to_edge_slot(tiles, *target, pane_id, split_dir)
        };
    } else {
        edge_slots.push(tiles.insert_tab_tile(vec![pane_id]));
    }
}

fn update_slot_after_tab_wrap(
    slots: &mut DockSlots,
    old_tile: egui_tiles::TileId,
    new_tile: egui_tiles::TileId,
) {
    if old_tile == new_tile {
        return;
    }
    if slots.center == old_tile {
        slots.center = new_tile;
    }
    for slot in slots
        .leading
        .iter_mut()
        .chain(slots.trailing.iter_mut())
        .chain(slots.top.iter_mut())
        .chain(slots.below_center.iter_mut())
    {
        if *slot == old_tile {
            *slot = new_tile;
        }
    }
}

fn push_to_tabs_in(
    tiles: &mut egui_tiles::Tiles<Pane>,
    target: egui_tiles::TileId,
    pane_id: egui_tiles::TileId,
) -> egui_tiles::TileId {
    if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
        tiles.get_mut(target)
    {
        tabs.add_child(pane_id);
        target
    } else {
        tiles.insert_tab_tile(vec![target, pane_id])
    }
}

fn push_to_linear_slot(
    tiles: &mut egui_tiles::Tiles<Pane>,
    target: egui_tiles::TileId,
    pane_id: egui_tiles::TileId,
    dir: egui_tiles::LinearDir,
) -> egui_tiles::TileId {
    if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin))) =
        tiles.get_mut(target)
        && lin.dir == dir
    {
        lin.add_child(pane_id);
        target
    } else {
        tiles.insert_container(egui_tiles::Linear::new(dir, vec![target, pane_id]))
    }
}

fn push_to_edge_slot(
    tiles: &mut egui_tiles::Tiles<Pane>,
    target: egui_tiles::TileId,
    pane_id: egui_tiles::TileId,
    split_dir: egui_tiles::LinearDir,
) -> egui_tiles::TileId {
    match tiles.get(target) {
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) => {
            if tabs.children.len() < MAX_PANELS_PER_TAB_GROUP {
                push_to_tabs_in(tiles, target, pane_id)
            } else {
                push_to_linear_slot(tiles, target, pane_id, split_dir)
            }
        }
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin)))
            if lin.dir == split_dir =>
        {
            if let Some(&last) = lin.children.last() {
                let replacement = push_to_edge_slot(tiles, last, pane_id, split_dir);
                if replacement == last {
                    return target;
                }
                if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin_mut))) =
                    tiles.get_mut(target)
                    && let Some(slot) = lin_mut.children.last_mut()
                {
                    *slot = replacement;
                }
                target
            } else {
                push_to_linear_slot(tiles, target, pane_id, split_dir)
            }
        }
        _ => tiles.insert_tab_tile(vec![target, pane_id]),
    }
}

fn find_canvas_tile(tiles: &egui_tiles::Tiles<Pane>) -> Option<egui_tiles::TileId> {
    tiles.iter().find_map(|(tile_id, tile)| match tile {
        egui_tiles::Tile::Pane(Pane::Canvas) => Some(*tile_id),
        _ => None,
    })
}

fn find_panel_tile(tiles: &egui_tiles::Tiles<Pane>, id: &str) -> Option<egui_tiles::TileId> {
    tiles.iter().find_map(|(tile_id, tile)| match tile {
        egui_tiles::Tile::Pane(Pane::Panel(p)) if p == id => Some(*tile_id),
        _ => None,
    })
}

fn subtree_contains(
    tiles: &egui_tiles::Tiles<Pane>,
    root: egui_tiles::TileId,
    needle: egui_tiles::TileId,
) -> bool {
    if root == needle {
        return true;
    }
    let Some(egui_tiles::Tile::Container(container)) = tiles.get(root) else {
        return false;
    };
    container
        .children()
        .any(|&child| subtree_contains(tiles, child, needle))
}

fn is_empty_container(tiles: &egui_tiles::Tiles<Pane>, id: egui_tiles::TileId) -> bool {
    match tiles.get(id) {
        None => true,
        Some(egui_tiles::Tile::Pane(_)) => false,
        Some(egui_tiles::Tile::Container(c)) => {
            c.children().all(|&child| is_empty_container(tiles, child))
        }
    }
}

fn remove_tile_from(tiles: &mut egui_tiles::Tiles<Pane>, target: egui_tiles::TileId) {
    let parent_ids: Vec<egui_tiles::TileId> = tiles.iter().map(|(id, _)| *id).collect();
    for pid in parent_ids {
        if let Some(egui_tiles::Tile::Container(container)) = tiles.get_mut(pid) {
            container.retain(|child| child != target);
        }
    }
    tiles.remove(target);
}

fn insert_into_tab_with(
    tree: &mut egui_tiles::Tree<Pane>,
    target: egui_tiles::TileId,
    new_pane: egui_tiles::TileId,
) -> egui_tiles::TileId {
    let parent_tabs = tree.tiles.iter().find_map(|(pid, tile)| {
        if let egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) = tile
            && tabs.children.contains(&target)
        {
            Some(*pid)
        } else {
            None
        }
    });
    if let Some(tabs_id) = parent_tabs {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
            tree.tiles.get_mut(tabs_id)
        {
            tabs.add_child(new_pane);
            tabs.set_active(new_pane);
        }
        return tabs_id;
    }

    let tabs_id = tree.tiles.insert_tab_tile(vec![target, new_pane]);
    if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
        tree.tiles.get_mut(tabs_id)
    {
        tabs.set_active(new_pane);
    }
    let container_ids: Vec<egui_tiles::TileId> = tree.tiles.iter().map(|(id, _)| *id).collect();
    for cid in container_ids {
        if cid == tabs_id {
            continue;
        }
        if let Some(egui_tiles::Tile::Container(c)) = tree.tiles.get_mut(cid) {
            match c {
                egui_tiles::Container::Tabs(t) => {
                    for child in &mut t.children {
                        if *child == target {
                            *child = tabs_id;
                        }
                    }
                }
                egui_tiles::Container::Linear(l) => {
                    for child in &mut l.children {
                        if *child == target {
                            *child = tabs_id;
                        }
                    }
                }
                egui_tiles::Container::Grid(g) => {
                    let idx = g.children().position(|&c| c == target);
                    if let Some(i) = idx {
                        let _ = g.replace_at(i, tabs_id);
                    }
                }
            }
        }
    }
    tabs_id
}

fn activate_tab_containing(tiles: &mut egui_tiles::Tiles<Pane>, target: egui_tiles::TileId) {
    let parent_tabs: Vec<egui_tiles::TileId> = tiles
        .iter()
        .filter_map(|(pid, tile)| match tile {
            egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))
                if tabs.children.contains(&target) =>
            {
                Some(*pid)
            }
            _ => None,
        })
        .collect();
    for pid in parent_tabs {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
            tiles.get_mut(pid)
        {
            tabs.set_active(target);
        }
    }
}

fn snapshot_tree(tiles: &egui_tiles::Tiles<Pane>, id: egui_tiles::TileId) -> Option<LayoutNode> {
    match tiles.get(id)? {
        egui_tiles::Tile::Pane(Pane::Canvas) => Some(LayoutNode::Canvas),
        egui_tiles::Tile::Pane(Pane::Panel(p)) => Some(LayoutNode::Panel(p.clone())),
        egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) => {
            let children = tabs
                .children
                .iter()
                .filter_map(|&c| snapshot_tree(tiles, c))
                .collect();
            let active = tabs.active.and_then(|a| match tiles.get(a) {
                Some(egui_tiles::Tile::Pane(Pane::Panel(p))) => Some(p.clone()),
                _ => None,
            });
            Some(LayoutNode::Tabs { children, active })
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin)) => {
            let children = lin
                .children
                .iter()
                .filter_map(|&c| snapshot_tree(tiles, c))
                .collect();
            Some(LayoutNode::Linear {
                horizontal: lin.dir == egui_tiles::LinearDir::Horizontal,
                children,
            })
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Grid(grid)) => {
            let children = grid
                .children()
                .filter_map(|&c| snapshot_tree(tiles, c))
                .collect();
            Some(LayoutNode::Linear {
                horizontal: true,
                children,
            })
        }
    }
}

fn to_stored_location(loc: PanelLocation) -> StoredLocation {
    match loc {
        PanelLocation::Floating => StoredLocation::Floating,
        PanelLocation::Docked(edge) => StoredLocation::Docked(match edge {
            DockEdge::Leading => StoredDockEdge::Leading,
            DockEdge::Trailing => StoredDockEdge::Trailing,
            DockEdge::Top => StoredDockEdge::Top,
            DockEdge::Bottom => StoredDockEdge::Bottom,
            DockEdge::Center => StoredDockEdge::Center,
        }),
    }
}

fn from_stored_location(loc: StoredLocation) -> PanelLocation {
    match loc {
        StoredLocation::Floating => PanelLocation::Floating,
        StoredLocation::Docked(edge) => PanelLocation::Docked(match edge {
            StoredDockEdge::Leading => DockEdge::Leading,
            StoredDockEdge::Trailing => DockEdge::Trailing,
            StoredDockEdge::Top => DockEdge::Top,
            StoredDockEdge::Bottom => DockEdge::Bottom,
            StoredDockEdge::Center => DockEdge::Center,
        }),
    }
}

fn export_tree(tiles: &egui_tiles::Tiles<Pane>, id: egui_tiles::TileId) -> Option<StoredNode> {
    match tiles.get(id)? {
        egui_tiles::Tile::Pane(Pane::Canvas) => Some(StoredNode::Canvas),
        egui_tiles::Tile::Pane(Pane::Panel(p)) => Some(StoredNode::Panel(p.clone())),
        egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) => {
            let children = tabs
                .children
                .iter()
                .filter_map(|&c| export_tree(tiles, c))
                .collect();
            let active = tabs.active.and_then(|a| match tiles.get(a) {
                Some(egui_tiles::Tile::Pane(Pane::Panel(p))) => Some(p.clone()),
                _ => None,
            });
            Some(StoredNode::Tabs { children, active })
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin)) => {
            let mut children = Vec::with_capacity(lin.children.len());
            let mut shares = Vec::with_capacity(lin.children.len());
            for &c in &lin.children {
                if let Some(node) = export_tree(tiles, c) {
                    children.push(node);
                    shares.push(lin.shares[c]);
                }
            }
            Some(StoredNode::Linear {
                horizontal: lin.dir == egui_tiles::LinearDir::Horizontal,
                children,
                shares,
            })
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Grid(grid)) => {
            let children: Vec<StoredNode> = grid
                .children()
                .filter_map(|&c| export_tree(tiles, c))
                .collect();
            let shares = vec![1.0; children.len()];
            Some(StoredNode::Linear {
                horizontal: true,
                children,
                shares,
            })
        }
    }
}

fn import_tree(
    tiles: &mut egui_tiles::Tiles<Pane>,
    node: &StoredNode,
    panels: &HashMap<String, Box<dyn Panel>>,
) -> Option<egui_tiles::TileId> {
    match node {
        StoredNode::Canvas => Some(tiles.insert_pane(Pane::Canvas)),
        StoredNode::Panel(id) => panels
            .contains_key(id.as_str())
            .then(|| tiles.insert_pane(Pane::Panel(id.clone()))),
        StoredNode::Tabs { children, active } => {
            let child_ids: Vec<egui_tiles::TileId> = children
                .iter()
                .filter_map(|c| import_tree(tiles, c, panels))
                .collect();
            if child_ids.is_empty() {
                return None;
            }
            if child_ids.len() == 1 {
                return Some(child_ids[0]);
            }
            let tabs_id = tiles.insert_tab_tile(child_ids.clone());
            let active_tile = active.as_ref().and_then(|act| {
                child_ids.iter().copied().find(|&cid| {
                    matches!(tiles.get(cid), Some(egui_tiles::Tile::Pane(Pane::Panel(p))) if p == act)
                })
            });
            if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
                tiles.get_mut(tabs_id)
                && let Some(act_id) = active_tile
            {
                tabs.set_active(act_id);
            }
            Some(tabs_id)
        }
        StoredNode::Linear {
            horizontal,
            children,
            shares,
        } => {
            let mut items = Vec::with_capacity(children.len());
            for (idx, child) in children.iter().enumerate() {
                if let Some(cid) = import_tree(tiles, child, panels) {
                    let share = shares.get(idx).copied().unwrap_or(1.0);
                    items.push((cid, if share > 0.0 { share } else { 1.0 }));
                }
            }
            if items.is_empty() {
                return None;
            }
            if items.len() == 1 {
                return Some(items[0].0);
            }
            let dir = if *horizontal {
                egui_tiles::LinearDir::Horizontal
            } else {
                egui_tiles::LinearDir::Vertical
            };
            let ids: Vec<egui_tiles::TileId> = items.iter().map(|(id, _)| *id).collect();
            let mut lin = egui_tiles::Linear::new(dir, ids);
            for (id, share) in items {
                lin.shares.set_share(id, share);
            }
            Some(tiles.insert_container(lin))
        }
    }
}

fn tree_has_canvas(tiles: &egui_tiles::Tiles<Pane>) -> bool {
    tiles
        .iter()
        .any(|(_, tile)| matches!(tile, egui_tiles::Tile::Pane(Pane::Canvas)))
}
