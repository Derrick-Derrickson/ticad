//! Keyboard focus management, focus rings, and AccessKit accessibility helpers
//! (T2.036, ARCH_UI_011, UIG-039, UIG-041, UIG-130, UIG-131).

use std::collections::{HashMap, HashSet};

use egui::accesskit::{
    Action, ActionRequest, HasPopup, Node, NodeId, Role, TreeId, TreeUpdate,
};

use crate::tokens::Tokens;

/// Width in logical pixels of keyboard focus rings and the canvas focus frame (UIG-039, UIG-041).
pub const FOCUS_RING_WIDTH: f32 = 2.0;

/// Logical shell regions cycled by `F6` and `Shift+F6` (UIG-130).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FocusRegion {
    Canvas,
    Panel(String),
    CommandLine,
    Toolbars,
}

/// Per-frame region root IDs recorded by `Shell::draw_ui` in reading order.
#[derive(Clone, Debug, Default)]
pub struct FrameRegions {
    pub menubar: Option<egui::Id>,
    pub toolbar: Option<egui::Id>,
    pub tool_options: Option<egui::Id>,
    pub toolbox: Option<egui::Id>,
    pub dock_area: Option<egui::Id>,
    pub canvas: Option<egui::Id>,
    pub canvas_rect: Option<egui::Rect>,
    pub trailing_panels: Vec<(String, egui::Id)>,
    pub bottom_dock: Option<egui::Id>,
    pub bottom_panels: Vec<(String, egui::Id)>,
    pub command_line: Option<egui::Id>,
    pub status_bar: Option<egui::Id>,
}

/// Manages reading-order `Tab`/`Shift+Tab` traversal, `F6`/`Shift+F6` region cycling,
/// and keyboard-initiated focus ring visibility (UIG-039, UIG-041, UIG-130).
#[derive(Debug, Default)]
pub struct FocusManager {
    keyboard_focus_visible: bool,
    tab_order: Vec<NodeId>,
    f6_regions: Vec<(FocusRegion, Vec<NodeId>)>,
    multiline_inputs: HashSet<NodeId>,
}

impl FocusManager {
    /// Whether the outer 2 px keyboard focus ring should be drawn for non-canvas controls (UIG-039).
    pub fn keyboard_focus_visible(&self) -> bool {
        self.keyboard_focus_visible
    }

    /// Number of non-empty regions currently reachable via `F6` / `Shift+F6`.
    pub fn f6_region_count(&self) -> usize {
        self.f6_regions.len()
    }

    /// Inspect raw input events before `egui` processes them, handling `Tab`/`Shift+Tab`
    /// in reading order and `F6`/`Shift+F6` between regions, and updating focus-ring visibility.
    pub fn preprocess_input(
        &mut self,
        ctx: &egui::Context,
        raw: &mut egui::RawInput,
        cmdline_wants_tab: bool,
    ) {
        let mut requested_target: Option<NodeId> = None;
        let mut consumed_indices = Vec::new();
        let current = ctx.memory(|m| m.focused()).map(|id| id.accesskit_id());

        for (idx, event) in raw.events.iter().enumerate() {
            match event {
                egui::Event::PointerButton { pressed: true, .. } => {
                    self.keyboard_focus_visible = false;
                }
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if *key == egui::Key::F6 && (!modifiers.any() || modifiers.shift_only()) {
                        if let Some(target) = self.next_f6_target(current, modifiers.shift) {
                            requested_target = Some(target);
                            consumed_indices.push(idx);
                            self.keyboard_focus_visible = true;
                        }
                    } else if *key == egui::Key::Tab
                        && (!modifiers.any() || modifiers.shift_only())
                        && !current.is_some_and(|id| self.multiline_inputs.contains(&id))
                        && !(cmdline_wants_tab
                            && modifiers.is_none()
                            && current == Some(crate::cmdline::cmdline_input_id().accesskit_id()))
                    {
                        if let Some(target) = self.next_tab_target(current, modifiers.shift)
                            && Some(target) != current
                        {
                            requested_target = Some(target);
                            consumed_indices.push(idx);
                            self.keyboard_focus_visible = true;
                        }
                    } else if matches!(
                        key,
                        egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowLeft
                            | egui::Key::ArrowRight
                    ) && !modifiers.any()
                    {
                        self.keyboard_focus_visible = true;
                    }
                }
                _ => {}
            }
        }

        for idx in consumed_indices.into_iter().rev() {
            raw.events.remove(idx);
        }

        if let Some(target_node) = requested_target {
            raw.events.push(egui::Event::AccessKitActionRequest(ActionRequest {
                action: Action::Focus,
                target_node,
                target_tree: TreeId::ROOT,
                data: None,
            }));
        }
    }

    fn next_tab_target(&self, current: Option<NodeId>, reverse: bool) -> Option<NodeId> {
        step_cycle(&self.tab_order, current, reverse)
    }

    fn next_f6_target(&self, current: Option<NodeId>, reverse: bool) -> Option<NodeId> {
        if self.f6_regions.is_empty() {
            return None;
        }
        let current_idx = current.and_then(|cur| {
            self.f6_regions
                .iter()
                .position(|(_, nodes)| nodes.contains(&cur))
        });
        let len = self.f6_regions.len();
        let next_idx = match (current_idx, reverse) {
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        self.f6_regions[next_idx].1.first().copied()
    }

    /// Rebuild reading-order `Tab` sequence and `F6` region buckets from the latest AccessKit tree.
    pub fn update_from_accesskit(&mut self, regions: &FrameRegions, update: &TreeUpdate) {
        let node_map: HashMap<NodeId, &Node> =
            update.nodes.iter().map(|(id, node)| (*id, node)).collect();

        self.multiline_inputs.clear();
        for (id, node) in &update.nodes {
            if node.role() == Role::MultilineTextInput {
                self.multiline_inputs.insert(*id);
            }
        }

        self.tab_order.clear();
        let mut seen = HashSet::new();

        let mut menubar_nodes = Vec::new();
        if let Some(id) = regions.menubar {
            collect_focusables(id.accesskit_id(), &node_map, &mut seen, &mut menubar_nodes);
        }
        let mut toolbar_nodes = Vec::new();
        if let Some(id) = regions.toolbar {
            collect_focusables(id.accesskit_id(), &node_map, &mut seen, &mut toolbar_nodes);
        }
        let mut tool_options_nodes = Vec::new();
        if let Some(id) = regions.tool_options {
            collect_focusables(
                id.accesskit_id(),
                &node_map,
                &mut seen,
                &mut tool_options_nodes,
            );
        }
        let mut toolbox_nodes = Vec::new();
        if let Some(id) = regions.toolbox {
            collect_focusables(id.accesskit_id(), &node_map, &mut seen, &mut toolbox_nodes);
        }

        let mut canvas_nodes = Vec::new();
        if let Some(id) = regions.canvas {
            let nid = id.accesskit_id();
            if is_focusable_node(nid, &node_map) && seen.insert(nid) {
                canvas_nodes.push(nid);
            }
        }

        let mut panel_buckets: Vec<(String, Vec<NodeId>)> = Vec::new();
        for (panel_id, egui_id) in regions
            .trailing_panels
            .iter()
            .chain(regions.bottom_panels.iter())
        {
            let mut nodes = Vec::new();
            collect_focusables(egui_id.accesskit_id(), &node_map, &mut seen, &mut nodes);
            panel_buckets.push((panel_id.clone(), nodes));
        }

        let mut command_line_nodes = Vec::new();
        if let Some(id) = regions.command_line {
            collect_focusables(
                id.accesskit_id(),
                &node_map,
                &mut seen,
                &mut command_line_nodes,
            );
        }

        let mut status_bar_nodes = Vec::new();
        if let Some(id) = regions.status_bar {
            collect_focusables(
                id.accesskit_id(),
                &node_map,
                &mut seen,
                &mut status_bar_nodes,
            );
        }

        // Reading order: top bars -> leading toolbox -> canvas -> trailing/bottom panels -> command line -> status bar.
        self.tab_order.extend_from_slice(&menubar_nodes);
        self.tab_order.extend_from_slice(&toolbar_nodes);
        self.tab_order.extend_from_slice(&tool_options_nodes);
        self.tab_order.extend_from_slice(&toolbox_nodes);
        self.tab_order.extend_from_slice(&canvas_nodes);
        for (_, nodes) in &panel_buckets {
            self.tab_order.extend_from_slice(nodes);
        }
        self.tab_order.extend_from_slice(&command_line_nodes);
        self.tab_order.extend_from_slice(&status_bar_nodes);

        // F6 cycle order: Canvas -> Panels -> CommandLine -> Toolbars (when populated).
        self.f6_regions.clear();
        if !canvas_nodes.is_empty() {
            self.f6_regions.push((FocusRegion::Canvas, canvas_nodes));
        }
        for (panel_id, nodes) in panel_buckets {
            if !nodes.is_empty() {
                self.f6_regions.push((FocusRegion::Panel(panel_id), nodes));
            }
        }
        if !command_line_nodes.is_empty() {
            self.f6_regions
                .push((FocusRegion::CommandLine, command_line_nodes));
        }
        let mut all_toolbar_nodes = Vec::new();
        all_toolbar_nodes.extend(toolbar_nodes);
        all_toolbar_nodes.extend(tool_options_nodes);
        all_toolbar_nodes.extend(toolbox_nodes);
        if !all_toolbar_nodes.is_empty() {
            self.f6_regions
                .push((FocusRegion::Toolbars, all_toolbar_nodes));
        }
    }

    /// Paint the 2 px focus frame inside the canvas (UIG-041) or the 2 px focus ring outside
    /// any keyboard-focused control (UIG-039).
    pub fn paint_focus_ring(
        &self,
        ctx: &egui::Context,
        tokens: &Tokens,
        canvas_id: Option<egui::Id>,
        canvas_rect: Option<egui::Rect>,
    ) {
        let Some(focused_id) = ctx.memory(|m| m.focused()) else {
            return;
        };
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("ticad_a11y_focus_ring"),
        ));

        if Some(focused_id) == canvas_id {
            if let Some(rect) = canvas_rect
                && rect.is_positive()
            {
                draw_focus_ring(&painter, rect, egui::CornerRadius::ZERO, tokens, true);
            }
            return;
        }

        if self.keyboard_focus_visible
            && let Some(resp) = ctx.read_response(focused_id)
            && resp.rect.is_positive()
        {
            draw_focus_ring(&painter, resp.rect, egui::CornerRadius::same(5), tokens, false);
        }
    }
}

/// Draw a 2 px `tokens.focus` ring outside a control border (`inside = false`, UIG-039)
/// or inside the canvas edge (`inside = true`, UIG-041).
pub fn draw_focus_ring(
    painter: &egui::Painter,
    rect: egui::Rect,
    corner_radius: impl Into<egui::CornerRadius>,
    tokens: &Tokens,
    inside: bool,
) {
    let kind = if inside {
        egui::StrokeKind::Inside
    } else {
        egui::StrokeKind::Outside
    };
    painter.rect_stroke(
        rect,
        corner_radius,
        egui::Stroke::new(FOCUS_RING_WIDTH, tokens.focus),
        kind,
    );
}

/// Label any `egui::Id` with an AccessKit role and accessible name (UIG-131).
pub fn label_widget(
    ctx: &egui::Context,
    id: egui::Id,
    role: Role,
    name: impl Into<String>,
) {
    label_widget_with(ctx, id, role, name, |_| {});
}

/// Label any `egui::Id` with an AccessKit role, name, and custom node properties (UIG-131).
pub fn label_widget_with(
    ctx: &egui::Context,
    id: egui::Id,
    role: Role,
    name: impl Into<String>,
    configure: impl FnOnce(&mut Node),
) {
    let name = name.into();
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(role);
        node.set_label(name);
        configure(node);
    });
}

/// Helper for widgets to label their `egui::Response` with an AccessKit role and name (UIG-131).
pub fn label_response(response: &egui::Response, role: Role, name: impl Into<String>) {
    label_response_with(response, role, name, |_| {});
}

/// Helper for widgets to label their `egui::Response` with an AccessKit role, name, and state (UIG-131).
pub fn label_response_with(
    response: &egui::Response,
    role: Role,
    name: impl Into<String>,
    configure: impl FnOnce(&mut Node),
) {
    label_widget_with(&response.ctx, response.id, role, name, |node| {
        node.set_bounds(egui::accesskit::Rect {
            x0: response.rect.min.x.into(),
            y0: response.rect.min.y.into(),
            x1: response.rect.max.x.into(),
            y1: response.rect.max.y.into(),
        });
        if !response.enabled() {
            node.set_disabled();
        }
        if response.sense.is_focusable() {
            node.add_action(Action::Focus);
        }
        if response.sense.senses_click() {
            node.add_action(Action::Click);
        }
        configure(node);
    });
}

/// Publish that a button opens a menu, and whether that menu is open now (UIG-131).
pub fn label_menu_button(response: &egui::Response, expanded: bool) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_has_popup(HasPopup::Menu);
        node.set_expanded(expanded);
    });
}

/// Expose the board canvas to AccessKit with its localized name, active tool, and selection count.
pub fn label_canvas(response: &egui::Response, active_tool: &str, selection_count: usize) {
    let name = crate::tr!("canvas-name", context: "Accessible name for the main board canvas");
    let state_summary = crate::tr!(
        "canvas-state",
        context: "Accessible state for the board canvas",
        tool = active_tool,
        count = selection_count
    );
    label_response_with(response, Role::Canvas, name, |node| {
        node.set_value(state_summary);
    });
}

fn is_focusable_node(id: NodeId, node_map: &HashMap<NodeId, &Node>) -> bool {
    node_map
        .get(&id)
        .is_some_and(|n| n.supports_action(Action::Focus) && !n.is_disabled())
}

fn collect_focusables(
    root: NodeId,
    node_map: &HashMap<NodeId, &Node>,
    seen: &mut HashSet<NodeId>,
    out: &mut Vec<NodeId>,
) {
    if is_focusable_node(root, node_map) && seen.insert(root) {
        out.push(root);
    }
    if let Some(node) = node_map.get(&root) {
        for child in node.children() {
            collect_focusables(*child, node_map, seen, out);
        }
    }
}

fn step_cycle(items: &[NodeId], current: Option<NodeId>, reverse: bool) -> Option<NodeId> {
    if items.is_empty() {
        return None;
    }
    let len = items.len();
    let idx = match (current.and_then(|c| items.iter().position(|x| *x == c)), reverse) {
        (Some(i), false) => (i + 1) % len,
        (Some(i), true) => (i + len - 1) % len,
        (None, false) => 0,
        (None, true) => len - 1,
    };
    Some(items[idx])
}

const SCROLL_CLIP_RECTS_KEY: &str = "ticad_scroll_clip_rects";

fn scroll_clip_id() -> egui::Id {
    egui::Id::NULL.with(SCROLL_CLIP_RECTS_KEY)
}

/// Record the viewport clip rect of a `ScrollArea` for the current frame.
pub fn record_scroll_clip(ui: &egui::Ui) {
    let rect = ui.clip_rect();
    ui.ctx().data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<egui::Rect>>(scroll_clip_id());
        list.push(rect);
    });
}

/// Take and clear the `ScrollArea` clip rects recorded during the last frame.
pub fn take_scroll_clips(ctx: &egui::Context) -> Vec<egui::Rect> {
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<egui::Rect>>(scroll_clip_id());
        std::mem::take(list)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_cycle_wraps_forward_and_backward() {
        let items = [NodeId::from(1u64), NodeId::from(2u64), NodeId::from(3u64)];
        assert_eq!(step_cycle(&items, None, false), Some(items[0]));
        assert_eq!(step_cycle(&items, None, true), Some(items[2]));
        assert_eq!(step_cycle(&items, Some(items[0]), false), Some(items[1]));
        assert_eq!(step_cycle(&items, Some(items[2]), false), Some(items[0]));
        assert_eq!(step_cycle(&items, Some(items[0]), true), Some(items[2]));
        assert_eq!(step_cycle(&[], None, false), None);
    }

    #[test]
    fn f6_region_cycle_skips_empty_and_wraps() {
        let mut fm = FocusManager::default();
        let canvas = NodeId::from(10u64);
        let panel_btn = NodeId::from(20u64);
        let cmd = NodeId::from(30u64);
        fm.f6_regions = vec![
            (FocusRegion::Canvas, vec![canvas]),
            (FocusRegion::Panel("props".into()), vec![panel_btn]),
            (FocusRegion::CommandLine, vec![cmd]),
        ];

        assert_eq!(fm.next_f6_target(None, false), Some(canvas));
        assert_eq!(fm.next_f6_target(Some(canvas), false), Some(panel_btn));
        assert_eq!(fm.next_f6_target(Some(panel_btn), false), Some(cmd));
        assert_eq!(fm.next_f6_target(Some(cmd), false), Some(canvas));
        assert_eq!(fm.next_f6_target(Some(canvas), true), Some(cmd));
    }

    #[test]
    fn f6_regions_exclude_menubar_and_keep_tab_order() {
        let menu_id = egui::Id::unique("menu_bar");
        let menu_btn = egui::Id::unique("menu_view");
        let canvas_id = egui::Id::unique("board_canvas");

        let mut menu_root = Node::new(Role::MenuBar);
        menu_root.set_children(vec![menu_btn.accesskit_id()]);
        let mut menu_item = Node::new(Role::Button);
        menu_item.add_action(Action::Focus);
        let mut canvas_node = Node::new(Role::Canvas);
        canvas_node.add_action(Action::Focus);

        let update = TreeUpdate {
            nodes: vec![
                (menu_id.accesskit_id(), menu_root),
                (menu_btn.accesskit_id(), menu_item),
                (canvas_id.accesskit_id(), canvas_node),
            ],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: NodeId::from(0u64),
        };
        let regions = FrameRegions {
            menubar: Some(menu_id),
            canvas: Some(canvas_id),
            ..Default::default()
        };

        let mut fm = FocusManager::default();
        fm.update_from_accesskit(&regions, &update);

        assert_eq!(
            fm.tab_order,
            vec![menu_btn.accesskit_id(), canvas_id.accesskit_id()]
        );
        assert_eq!(
            fm.f6_regions,
            vec![(FocusRegion::Canvas, vec![canvas_id.accesskit_id()])]
        );
    }
}
