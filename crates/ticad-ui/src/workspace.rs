//! Dockable workspace over `egui_tiles` and egui viewports (ARCH_UI_002, REQ_UI_189, REQ_UI_191).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ticad_edit::{PanelToggleEntry, WorkspaceHandle};

use crate::app::ShellState;
use crate::panels::{DefaultPlacement, DockEdge, Panel, PanelToggle};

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

/// Manages all registered [`Panel`]s, their dock trees, floating viewports, and default layout reset.
pub struct Workspace {
    pub tree: egui_tiles::Tree<Pane>,
    pub bottom_tree: Option<egui_tiles::Tree<Pane>>,
    center_tile: egui_tiles::TileId,
    leading_tile: Option<egui_tiles::TileId>,
    trailing_tile: Option<egui_tiles::TileId>,
    top_tile: Option<egui_tiles::TileId>,
    panels: HashMap<String, Box<dyn Panel>>,
    panel_order: Vec<String>,
    defaults: HashMap<String, DefaultPlacement>,
    floating: BTreeMap<String, FloatingPanel>,
    hidden: BTreeSet<String>,
    last_location: HashMap<String, PanelLocation>,
    focus_panel: Option<String>,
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
            center_tile: canvas,
            leading_tile: None,
            trailing_tile: None,
            top_tile: None,
            panels: HashMap::new(),
            panel_order: Vec::new(),
            defaults: HashMap::new(),
            floating: BTreeMap::new(),
            hidden: BTreeSet::new(),
            last_location: HashMap::new(),
            focus_panel: None,
            handle: None,
        }
    }

    /// Attach a [`WorkspaceHandle`] so `panel.show` and `workspace.reset` commands sync with the UI.
    pub fn attach_handle(&mut self, handle: WorkspaceHandle) {
        self.handle = Some(handle);
        self.sync_handle_panels();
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
        if !self.panels.contains_key(&id) {
            self.panel_order.push(id.clone());
        }
        self.panels.insert(id.clone(), panel);
        self.defaults.insert(id.clone(), default);
        self.apply_default_placement(&id, default);
        self.sync_handle_panels();
    }

    fn apply_default_placement(&mut self, id: &str, default: DefaultPlacement) {
        if !default.visible {
            self.hidden.insert(id.to_owned());
            self.last_location
                .insert(id.to_owned(), PanelLocation::Docked(default.edge));
            return;
        }
        if let Some(group) = default.tab_group
            && let Some(partner) = self.panel_order.iter().find(|other| {
                other.as_str() != id
                    && !self.hidden.contains(other.as_str())
                    && self.defaults.get(other.as_str()).is_some_and(|d| {
                        d.visible && d.edge == default.edge && d.tab_group == Some(group)
                    })
            })
        {
            let partner = partner.clone();
            if self.tab_panel(id, &partner) {
                return;
            }
        }
        self.dock_panel(id, default.edge);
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
                    title: p.title().to_owned(),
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
        if self
            .leading_tile
            .is_some_and(|root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Leading)
        } else if self
            .trailing_tile
            .is_some_and(|root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Trailing)
        } else if self
            .top_tile
            .is_some_and(|root| subtree_contains(&self.tree.tiles, root, tile))
        {
            Some(DockEdge::Top)
        } else if subtree_contains(&self.tree.tiles, self.center_tile, tile) {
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
        if !self.panels.contains_key(id) {
            return false;
        }
        self.remove_panel_everywhere(id);
        self.hidden.remove(id);
        self.last_location
            .insert(id.to_owned(), PanelLocation::Docked(edge));

        match edge {
            DockEdge::Center => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                self.center_tile = push_to_tabs_in(&mut self.tree.tiles, self.center_tile, pane_id);
                self.rebuild_dock_layout();
            }
            DockEdge::Leading => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                self.leading_tile = Some(match self.leading_tile {
                    Some(t) => push_to_tabs_in(&mut self.tree.tiles, t, pane_id),
                    None => self.tree.tiles.insert_tab_tile(vec![pane_id]),
                });
                self.rebuild_dock_layout();
            }
            DockEdge::Trailing => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                self.trailing_tile = Some(match self.trailing_tile {
                    Some(t) => push_to_tabs_in(&mut self.tree.tiles, t, pane_id),
                    None => self.tree.tiles.insert_tab_tile(vec![pane_id]),
                });
                self.rebuild_dock_layout();
            }
            DockEdge::Top => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                self.top_tile = Some(match self.top_tile {
                    Some(t) => push_to_tabs_in(&mut self.tree.tiles, t, pane_id),
                    None => self.tree.tiles.insert_tab_tile(vec![pane_id]),
                });
                self.rebuild_dock_layout();
            }
            DockEdge::Bottom => {
                if let Some(bottom_tree) = &mut self.bottom_tree {
                    let pane_id = bottom_tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
                    if let Some(root) = bottom_tree.root {
                        bottom_tree.root =
                            Some(push_to_tabs_in(&mut bottom_tree.tiles, root, pane_id));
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
            let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id.to_owned()));
            let container = insert_into_tab_with(&mut self.tree, target_tile, pane_id);
            self.update_slot_after_tab_wrap(target_tile, container);
            self.rebuild_dock_layout();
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

    fn update_slot_after_tab_wrap(
        &mut self,
        old_tile: egui_tiles::TileId,
        new_tile: egui_tiles::TileId,
    ) {
        if old_tile == new_tile {
            return;
        }
        if self.center_tile == old_tile {
            self.center_tile = new_tile;
        }
        if self.leading_tile == Some(old_tile) {
            self.leading_tile = Some(new_tile);
        }
        if self.trailing_tile == Some(old_tile) {
            self.trailing_tile = Some(new_tile);
        }
        if self.top_tile == Some(old_tile) {
            self.top_tile = Some(new_tile);
        }
    }

    /// Float panel `id` as an independent egui viewport (native window).
    pub fn float_panel(&mut self, id: &str) -> bool {
        let Some(panel) = self.panels.get(id) else {
            return false;
        };
        let title = panel.title().to_owned();
        let prev_pos = self.floating.get(id).and_then(|f| f.position);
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
        self.sync_handle_panels();
        true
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
        self.center_tile = canvas;
        self.leading_tile = None;
        self.trailing_tile = None;
        self.top_tile = None;
        self.floating.clear();
        self.hidden.clear();
        self.last_location.clear();
        self.focus_panel = None;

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

    /// Render any floating panels as egui viewports (native windows).
    pub fn draw_floating_viewports(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        let ids: Vec<String> = self.floating.keys().cloned().collect();
        let mut to_hide = Vec::new();

        for id in ids {
            let Some(fp) = self.floating.get(&id).cloned() else {
                continue;
            };
            let panels = &mut self.panels;
            let focus = self.focus_panel.as_deref() == Some(id.as_str());
            if ctx.embed_viewports() {
                let mut open = true;
                let mut win = egui::Window::new(&fp.title)
                    .id(egui::Id::unique(("ticad_floating_panel", &id)))
                    .collapsible(false)
                    .default_size(fp.size)
                    .open(&mut open);
                if let Some(pos) = fp.position
                    && ctx.viewport_rect().contains(pos)
                {
                    win = win.default_pos(pos);
                }
                win.show(ctx, |ui| {
                    if let Some(panel) = panels.get_mut(&id) {
                        panel.ui(ui, state);
                    }
                });
                if !open {
                    to_hide.push(id);
                }
            } else {
                let mut builder = egui::ViewportBuilder::default()
                    .with_title(fp.title)
                    .with_inner_size(fp.size);
                if let Some(pos) = fp.position {
                    builder = builder.with_position(pos);
                }
                ctx.show_viewport_immediate(fp.viewport_id, builder, |ui, _class| {
                    if focus {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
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
        }

        for id in to_hide {
            self.hide_panel(&id);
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
            if let Some(slot) = self.leading_tile
                && is_empty_container(&self.tree.tiles, slot)
            {
                self.tree.tiles.remove(slot);
                self.leading_tile = None;
            }
            if let Some(slot) = self.trailing_tile
                && is_empty_container(&self.tree.tiles, slot)
            {
                self.tree.tiles.remove(slot);
                self.trailing_tile = None;
            }
            if let Some(slot) = self.top_tile
                && is_empty_container(&self.tree.tiles, slot)
            {
                self.tree.tiles.remove(slot);
                self.top_tile = None;
            }
            self.rebuild_dock_layout();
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

    fn rebuild_dock_layout(&mut self) {
        let center_col = match self.top_tile {
            Some(top) => {
                let mut lin =
                    egui_tiles::Linear::new(egui_tiles::LinearDir::Vertical, vec![top, self.center_tile]);
                lin.shares.set_share(top, 1.0);
                lin.shares.set_share(self.center_tile, 5.0);
                self.tree.tiles.insert_container(lin)
            }
            None => self.center_tile,
        };

        let mut row_children = Vec::new();
        if let Some(leading) = self.leading_tile {
            row_children.push((leading, 1.0));
        }
        row_children.push((center_col, 6.0));
        if let Some(trailing) = self.trailing_tile {
            row_children.push((trailing, 1.0));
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
