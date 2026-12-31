use std::time::Duration;
use ticad_engine::command::Params;
use ticad_ui::app::{HeadlessShell, ShellState};
use ticad_ui::panels::{DefaultPlacement, DockEdge, Panel};

struct TestPanel {
    id: &'static str,
    title: &'static str,
    draw_count: usize,
}

impl TestPanel {
    fn new(id: &'static str, title: &'static str) -> Self {
        Self {
            id,
            title,
            draw_count: 0,
        }
    }
}

impl Panel for TestPanel {
    fn id(&self) -> &str {
        self.id
    }

    fn title(&self) -> String {
        self.title.to_owned()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _state: &mut ShellState) {
        self.draw_count += 1;
        ui.label(self.title);
    }
}

fn register_sample_panels(shell: &mut ticad_ui::app::Shell) {
    shell.add_panel_with_default(
        Box::new(TestPanel::new("properties", "Properties")),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    shell.add_panel_with_default(
        Box::new(TestPanel::new("layers", "Layers")),
        DefaultPlacement::docked(DockEdge::Trailing).with_tab_group(1),
    );
    shell.add_panel_with_default(
        Box::new(TestPanel::new("objects", "Objects")),
        DefaultPlacement::docked(DockEdge::Trailing).with_tab_group(1),
    );
    shell.add_panel_with_default(
        Box::new(TestPanel::new("console", "Console")),
        DefaultPlacement::docked(DockEdge::Bottom).with_tab_group(0),
    );
    shell.add_panel_with_default(
        Box::new(TestPanel::new("violations", "Violations")),
        DefaultPlacement::docked(DockEdge::Bottom).with_tab_group(0),
    );
    shell.add_panel_with_default(
        Box::new(TestPanel::new("search", "Search")),
        DefaultPlacement::hidden(DockEdge::Trailing),
    );
}

fn poll_command_reply(shell: &mut HeadlessShell) {
    for i in 0..8 {
        if shell.step_idle(Duration::from_millis(16 * (i + 1))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    shell.render_initial();
}

// req: REQ_UI_189
#[test]
fn req_ui_189_dock_float_tab_hide_every_panel() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.render_initial();

    let ids: Vec<String> = headless.shell.registered_panel_ids().to_vec();
    // 6 sample panels (including "layers", "properties", and "search", which replace the built-in ones)
    // + built-in "analysis", "constraints", "design_status", "history", "versions", "overview", "select_filter", "query_builder", "object_list", "route_settings", "nets", "unplaced", "libraries", "library_browser", "model_paths", "padstack_editor", "project" and "output_jobs" panels registered in Shell::new.
    assert_eq!(ids.len(), 24);

    let edges = [
        DockEdge::Leading,
        DockEdge::Trailing,
        DockEdge::Top,
        DockEdge::Bottom,
        DockEdge::Center,
    ];

    for id in &ids {
        // 1. Dock to each edge and verify placement.
        for &edge in &edges {
            assert!(
                headless.shell.dock_panel(id, edge),
                "dock_panel({id}, {edge:?}) must succeed"
            );
            assert!(
                headless.shell.is_panel_visible(id),
                "{id} must be visible after docking to {edge:?}"
            );
            assert_eq!(
                headless.shell.panel_dock_edge(id),
                Some(edge),
                "{id} must report dock edge {edge:?}"
            );
            assert!(
                !headless.shell.is_panel_floating(id),
                "{id} must not be floating after docking"
            );
        }
        headless.render_initial();

        // 2. Tab with another panel.
        let partner = ids.iter().find(|other| *other != id).expect("partner panel");
        assert!(headless.shell.dock_panel(partner, DockEdge::Trailing));
        assert!(
            headless.shell.tab_panel(id, partner),
            "tab_panel({id}, {partner}) must succeed"
        );
        assert!(
            headless.shell.are_panels_tabbed(id, partner),
            "{id} and {partner} must share a tab container"
        );
        headless.render_initial();

        // 3. Float as an egui viewport (native window, movable to another monitor).
        assert!(headless.shell.float_panel(id), "float_panel({id}) must succeed");
        assert!(
            headless.shell.is_panel_floating(id),
            "{id} must be floating"
        );
        assert!(
            headless.shell.set_floating_position(id, egui::pos2(2100.0, 120.0)),
            "floating panel {id} must accept secondary-monitor coordinates"
        );
        let floating = headless.shell.floating_panels();
        let fp = floating
            .iter()
            .find(|f| f.id == *id)
            .expect("floating panel entry present");
        assert_eq!(fp.position, Some(egui::pos2(2100.0, 120.0)));
        assert_ne!(fp.viewport_id, egui::ViewportId::ROOT);
        let vp_id = fp.viewport_id;
        headless.render_initial();
        assert!(!headless.egui_ctx().embed_viewports());
        let vo = headless
            .viewport_output(vp_id)
            .expect("floating panel must request a non-root viewport in viewport_output");
        assert_eq!(vo.builder.position, Some(egui::pos2(2100.0, 120.0)));

        // 4. Hide and verify hidden state.
        assert!(headless.shell.hide_panel(id), "hide_panel({id}) must succeed");
        assert!(
            !headless.shell.is_panel_visible(id),
            "{id} must be hidden after hide_panel"
        );
        assert!(
            !headless.shell.is_panel_floating(id),
            "{id} must not be floating while hidden"
        );
        headless.render_initial();

        // 5. Show via panel.show command and verify visible + focused.
        headless
            .shell
            .state
            .send_command("panel.show", Params::new().text("id", id));
        poll_command_reply(&mut headless);
        assert!(
            headless.shell.is_panel_visible(id),
            "{id} must be visible after panel.show command"
        );
        assert_eq!(
            headless.shell.active_focus_panel(),
            Some(id.as_str()),
            "{id} must be focused after panel.show"
        );
    }

    // Verify View > Panels toggle list reflects every registered panel.
    let toggles = headless.shell.panel_toggles();
    assert_eq!(toggles.len(), ids.len());
    for id in &ids {
        assert!(
            toggles.iter().any(|t| t.id == *id),
            "View > Panels toggle missing for {id}"
        );
    }
}

// req: REQ_UI_191
#[test]
fn req_ui_191_reset_panel_layout() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.render_initial();

    let default_layout = headless.shell.layout_snapshot();

    // Rearrange panels across edges, tabbing, floating, and hiding.
    assert!(headless.shell.dock_panel("properties", DockEdge::Leading));
    assert!(headless.shell.float_panel("layers"));
    assert!(headless.shell.tab_panel("console", "objects"));
    assert!(headless.shell.hide_panel("violations"));
    assert!(headless.shell.show_panel("search"));
    headless.render_initial();

    assert_ne!(
        headless.shell.layout_snapshot(),
        default_layout,
        "layout must differ from default after rearranging"
    );

    // Reset via workspace.reset command.
    headless
        .shell
        .state
        .send_command("workspace.reset", Params::new());
    poll_command_reply(&mut headless);

    assert_eq!(
        headless.shell.layout_snapshot(),
        default_layout,
        "workspace.reset must restore the exact default layout tree"
    );
}

#[test]
fn default_layout_canvas_keeps_at_least_60_percent() {
    for size in [[1500u32, 950], [1280, 800]] {
        let mut headless = HeadlessShell::new(None, size).expect("headless shell starts");
        // Without a GPU (CI's lavapipe) the software-renderer notice and status
        // indicator are showing; this test measures the dock layout, so clear both.
        headless
            .shell
            .state
            .messages
            .dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
        headless.shell.state.status.software_renderer = false;
        register_sample_panels(&mut headless.shell);
        headless.render_initial();

        let canvas = headless.regions().canvas.expect("canvas region present");
        let canvas_area = canvas.width() * canvas.height();
        let window_area = size[0] as f32 * size[1] as f32;
        assert!(
            canvas_area >= 0.60 * window_area,
            "at {size:?}, canvas area {canvas_area} ({:.1}%) is below 60% of window area {window_area}",
            100.0 * canvas_area / window_area
        );
    }
}

#[test]
fn canvas_survives_render_simplify_and_edge_redock() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    // 1. Dock a panel to Center, render, tab it elsewhere, render (triggers simplify on Tabs[Canvas]),
    // then dock/float/hide another panel and verify canvas is never lost.
    assert!(headless.shell.dock_panel("properties", DockEdge::Center));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    assert!(headless.shell.tab_panel("properties", "layers"));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    assert!(headless.shell.dock_panel("search", DockEdge::Leading));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    assert!(headless.shell.float_panel("search"));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    assert!(headless.shell.hide_panel("layers"));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());

    // 2. Single panel on Leading, render (simplify collapses Tabs[A] -> A), then dock B to Leading.
    assert!(headless.shell.dock_panel("properties", DockEdge::Leading));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());
    assert_eq!(
        headless.shell.panel_dock_edge("properties"),
        Some(DockEdge::Leading)
    );

    assert!(headless.shell.dock_panel("layers", DockEdge::Leading));
    headless.render_initial();
    assert!(headless.regions().canvas.is_some());
    assert_eq!(
        headless.shell.panel_dock_edge("properties"),
        Some(DockEdge::Leading)
    );
    assert_eq!(
        headless.shell.panel_dock_edge("layers"),
        Some(DockEdge::Leading)
    );
    assert!(headless.shell.are_panels_tabbed("properties", "layers"));
}

#[test]
fn default_tab_groups_are_separate_and_capped_at_five() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.render_initial();

    // Properties (no group) must not be tabbed with Layers/Objects (group 1).
    assert!(!headless.shell.are_panels_tabbed("properties", "layers"));
    assert!(headless.shell.are_panels_tabbed("layers", "objects"));

    // Tab bar must be visible for multi-tab groups (inactive tab "Objects" is rendered).
    assert!(
        headless.visible_strings().iter().any(|s| s == "Objects"),
        "tab bar should render inactive tab title 'Objects', got: {:?}",
        headless.visible_strings()
    );
    assert!(
        headless.visible_strings().iter().any(|s| s == "View"),
        "default menubar should expose View > Panels"
    );

    // UIG-020: adding 6 panels to the same (edge, tab_group) splits into a second tab group.
    let extra_ids = ["p1", "p2", "p3", "p4", "p5", "p6"];
    let mut ws = ticad_ui::workspace::Workspace::new();
    for id in extra_ids {
        ws.add_panel_with_default(
            Box::new(TestPanel::new(id, id)),
            DefaultPlacement::docked(DockEdge::Trailing).with_tab_group(1),
        );
    }
    let max_tabs = ws
        .tree
        .tiles
        .iter()
        .filter_map(|(_, tile)| match tile {
            egui_tiles::Tile::Container(egui_tiles::Container::Tabs(t)) => Some(t.children.len()),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    assert!(
        max_tabs <= ticad_ui::panels::MAX_PANELS_PER_TAB_GROUP,
        "tab group exceeded 5 panels: {max_tabs}"
    );
}

fn collect_layout_panels(
    node: &ticad_ui::workspace::LayoutNode,
    panels: &mut std::collections::BTreeSet<String>,
    has_canvas: &mut bool,
) {
    match node {
        ticad_ui::workspace::LayoutNode::Canvas => *has_canvas = true,
        ticad_ui::workspace::LayoutNode::Panel(id) => {
            panels.insert(id.clone());
        }
        ticad_ui::workspace::LayoutNode::Tabs { children, .. }
        | ticad_ui::workspace::LayoutNode::Linear { children, .. } => {
            for child in children {
                collect_layout_panels(child, panels, has_canvas);
            }
        }
    }
}

fn assert_all_docked_panels_reachable(shell: &ticad_ui::app::Shell) {
    let snap = shell.layout_snapshot();
    let mut in_tree = std::collections::BTreeSet::new();
    let mut has_canvas = false;
    if let Some(ref main_tree) = snap.main_tree {
        collect_layout_panels(main_tree, &mut in_tree, &mut has_canvas);
    }
    assert!(has_canvas, "canvas must remain reachable in main_tree");
    if let Some(ref bottom_tree) = snap.bottom_tree {
        let mut dummy = false;
        collect_layout_panels(bottom_tree, &mut in_tree, &mut dummy);
    }
    for id in shell.registered_panel_ids() {
        if shell.is_panel_visible(id) && !shell.is_panel_floating(id) {
            assert!(
                in_tree.contains(id),
                "visible non-floating panel '{id}' was orphaned from the dock tree! snapshot={snap:?}"
            );
        }
    }
}

#[test]
fn user_shaped_tree_siblings_survive_dock_and_hide() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.shell.add_panel_with_default(
        Box::new(TestPanel::new("extra_top", "Extra Top")),
        DefaultPlacement::docked(DockEdge::Top),
    );
    headless.shell.add_panel_with_default(
        Box::new(TestPanel::new("extra_side", "Extra Side")),
        DefaultPlacement::docked(DockEdge::Trailing),
    );
    headless.render_initial();

    // Simulate user dragging `properties` onto the bottom half of the canvas:
    // replace the canvas tile in-place with Vertical[canvas, properties], while `extra_top` is
    // already above the canvas in the center column.
    let tree = &mut headless.shell.workspace.tree;
    let prop_tile = tree
        .tiles
        .iter()
        .find_map(|(tid, tile)| match tile {
            egui_tiles::Tile::Pane(ticad_ui::workspace::Pane::Panel(id)) if id == "properties" => {
                Some(*tid)
            }
            _ => None,
        })
        .expect("properties tile present");
    let extra_side_tile = tree
        .tiles
        .iter()
        .find_map(|(tid, tile)| match tile {
            egui_tiles::Tile::Pane(ticad_ui::workspace::Pane::Panel(id)) if id == "extra_side" => {
                Some(*tid)
            }
            _ => None,
        })
        .expect("extra_side tile present");
    let canvas_tile = tree
        .tiles
        .iter()
        .find_map(|(tid, tile)| match tile {
            egui_tiles::Tile::Pane(ticad_ui::workspace::Pane::Canvas) => Some(*tid),
            _ => None,
        })
        .expect("canvas tile present");

    // Detach properties and extra_side from their current parents.
    let container_ids: Vec<_> = tree.tiles.iter().map(|(id, _)| *id).collect();
    for cid in container_ids {
        if let Some(egui_tiles::Tile::Container(c)) = tree.tiles.get_mut(cid) {
            c.retain(|child| child != prop_tile && child != extra_side_tile);
        }
    }
    // Insert `properties` after `canvas_tile` in the Vertical center column, and add `extra_side`
    // as a second sibling on the trailing side of the root Horizontal.
    let mut found_vertical = false;
    let container_ids: Vec<_> = tree.tiles.iter().map(|(id, _)| *id).collect();
    for cid in container_ids {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin))) =
            tree.tiles.get_mut(cid)
        {
            if lin.dir == egui_tiles::LinearDir::Vertical && lin.children.contains(&canvas_tile) {
                lin.children.push(prop_tile);
                found_vertical = true;
            } else if lin.dir == egui_tiles::LinearDir::Horizontal && Some(cid) == tree.root {
                lin.children.push(extra_side_tile);
            }
        }
    }
    assert!(found_vertical, "expected Vertical center column with top + canvas");
    // Render so egui_tiles runs its layout/GC pass on the user-shaped tree.
    headless.render_initial();
    assert_all_docked_panels_reachable(&headless.shell);

    // Now run programmatic hide, dock, and show operations — none of the user-placed siblings
    // (`properties` below canvas, `extra_top` above canvas, `extra_side` next to trailing) may be
    // dropped or orphaned.
    assert!(headless.shell.hide_panel("layers"));
    headless.render_initial();
    assert_all_docked_panels_reachable(&headless.shell);

    assert!(headless.shell.dock_panel("search", DockEdge::Leading));
    headless.render_initial();
    assert_all_docked_panels_reachable(&headless.shell);

    assert!(headless.shell.show_panel("objects"));
    headless.render_initial();
    assert_all_docked_panels_reachable(&headless.shell);
}

#[test]
fn floating_panel_focus_command_is_one_shot() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    assert!(headless.shell.float_panel("properties"));
    assert!(headless.shell.show_panel("properties"));

    let vp_id = headless
        .shell
        .floating_panels()
        .into_iter()
        .find(|fp| fp.id == "properties")
        .expect("properties is floating")
        .viewport_id;

    // Frame 1: Focus is requested once when show_panel activates the floating panel.
    headless.render_frame(std::time::Duration::from_millis(0));
    let frame1_has_focus = headless
        .viewport_output(vp_id)
        .is_some_and(|vo| vo.commands.contains(&egui::ViewportCommand::Focus));
    assert!(
        frame1_has_focus,
        "first frame after show_panel should send ViewportCommand::Focus"
    );

    // Frame 2: Focus must NOT be re-sent on subsequent repaints.
    headless.render_frame(std::time::Duration::from_millis(16));
    let frame2_has_focus = headless
        .viewport_output(vp_id)
        .is_some_and(|vo| vo.commands.contains(&egui::ViewportCommand::Focus));
    assert!(
        !frame2_has_focus,
        "second frame must not send ViewportCommand::Focus"
    );
}

#[test]
fn floating_panel_position_is_preserved_across_hide_and_show() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    assert!(headless.shell.float_panel("properties"));

    let second_monitor_pos = egui::pos2(1920.0, 140.0);
    assert!(
        headless
            .shell
            .set_floating_position("properties", second_monitor_pos)
    );
    headless.render_initial();

    // Hide and re-show: the floating panel must reopen at the saved second-monitor position.
    assert!(headless.shell.hide_panel("properties"));
    assert!(!headless.shell.is_panel_visible("properties"));
    assert!(headless.shell.show_panel("properties"));
    assert!(headless.shell.is_panel_floating("properties"));

    let fp = headless
        .shell
        .floating_panels()
        .into_iter()
        .find(|fp| fp.id == "properties")
        .expect("properties is floating again");
    assert_eq!(fp.position, Some(second_monitor_pos));
}

#[test]
fn solo_docked_panel_exposes_actions_menu_button() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    headless.render_initial();

    // `properties` is solo at Trailing top in the default layout and must show its actions button.
    let has_actions_button = headless.accesskit_update().is_some_and(|update| {
        update.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Button
                && node.label() == Some("Properties actions")
        })
    });
    assert!(
        has_actions_button,
        "solo docked panel should expose its actions menu button via AccessKit ('Properties actions')"
    );
}

#[test]
fn floating_panel_outer_rect_from_child_raw_input_is_preserved_across_hide_and_show() {
    let mut headless = HeadlessShell::new(None, [1500, 950]).expect("headless shell starts");
    register_sample_panels(&mut headless.shell);
    assert!(headless.shell.float_panel("properties"));

    let (vp_id, fp_size) = {
        let fp = headless
            .shell
            .floating_panels()
            .into_iter()
            .find(|fp| fp.id == "properties")
            .expect("properties is floating");
        (fp.viewport_id, fp.size)
    };
    let second_monitor_pos = egui::pos2(1920.0, 140.0);
    headless.set_child_viewport_outer_rect(
        vp_id,
        Some(egui::Rect::from_min_size(second_monitor_pos, fp_size)),
    );
    headless.render_initial();

    // Clear the seeded outer_rect so the re-shown panel must rely on observed_pos saved above.
    headless.set_child_viewport_outer_rect(vp_id, None);
    assert!(headless.shell.hide_panel("properties"));
    assert!(!headless.shell.is_panel_visible("properties"));
    assert!(headless.shell.show_panel("properties"));
    assert!(headless.shell.is_panel_floating("properties"));

    let fp_after = headless
        .shell
        .floating_panels()
        .into_iter()
        .find(|fp| fp.id == "properties")
        .expect("properties is floating again");
    assert_eq!(fp_after.position, Some(second_monitor_pos));
}
