mod common;

use std::time::Duration;

use ticad_model::Board;
use ticad_ui::panels::search::PANEL_ID;
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::AccessibleNode;

fn open_search_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Search panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Search panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    kit.settle();
}

fn wait_for_node(kit: &mut ticad_ui::testkit::UiTestKit, expected: &str) -> AccessibleNode {
    for _ in 0..60 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let nodes = kit.widget_tree();
        if let Some(node) = nodes
            .into_iter()
            .find(|n| n.name.as_deref().is_some_and(|s| s.contains(expected)) && n.bounds.is_some())
        {
            return node;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let names: Vec<_> = kit
        .widget_tree()
        .into_iter()
        .filter_map(|n| n.name)
        .collect();
    panic!("timed out waiting for '{expected}' in Search panel; visible names: {names:?}");
}

fn row_nodes(kit: &ticad_ui::testkit::UiTestKit) -> Vec<AccessibleNode> {
    let mut rows: Vec<AccessibleNode> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.contains(" | "))
                && n.bounds.is_some()
        })
        .collect();
    rows.sort_by(|a, b| {
        a.bounds
            .unwrap()
            .min
            .y
            .total_cmp(&b.bounds.unwrap().min.y)
    });
    rows
}

fn find_tab(kit: &ticad_ui::testkit::UiTestKit, label: &str) -> AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::Tab
                && n.name.as_deref() == Some(label)
                && n.bounds.is_some()
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter_map(|n| n.name)
                .collect();
            panic!("tab '{label}' not found; visible names={names:?}");
        })
}

fn board_from_kit(kit: &ticad_ui::testkit::UiTestKit) -> std::sync::Arc<Board> {
    std::sync::Arc::clone(
        &kit.shell()
            .state
            .snapshot
            .as_ref()
            .expect("snapshot loaded")
            .board,
    )
}

// req: REQ_UI_162
#[test]
fn req_ui_162_search_tabs_for_each_object_kind() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_search_panel(&mut kit);

    // Every required tab must exist with Role::Tab.
    let tab_names = [
        "Footprints",
        "Nets",
        "Text",
        "Zones",
        "Groups",
        "Drills",
        "Ratsnest",
    ];
    for name in tab_names {
        let tab = find_tab(&kit, name);
        let bounds = tab.bounds.expect("tab has bounds");
        assert!(
            bounds.width() > 0.0 && bounds.height() > 0.0,
            "tab '{name}' must have non-zero size"
        );
    }

    let board = board_from_kit(&kit);

    // 1. Footprints tab (default)
    let first_fp_ref = board
        .footprints
        .iter()
        .next()
        .expect("corpus board has footprints")
        .reference
        .clone();
    wait_for_node(&mut kit, &first_fp_ref);
    assert!(
        !row_nodes(&kit).is_empty(),
        "Footprints tab must list the corpus board's footprints"
    );

    // 2. Nets tab
    kit.click_by_name("Nets").expect("click Nets tab");
    let first_net = board
        .nets
        .iter()
        .skip(1)
        .find(|n| !n.is_empty())
        .expect("corpus board has nets")
        .clone();
    wait_for_node(&mut kit, &first_net);
    assert!(
        !row_nodes(&kit).is_empty(),
        "Nets tab must list the corpus board's nets"
    );

    // 3. Text tab
    kit.click_by_name("Text").expect("click Text tab");
    let first_text = board
        .texts
        .iter()
        .map(|t| t.text.clone())
        .chain(board.footprints.iter().flat_map(|fp| {
            fp.graphics.iter().filter_map(|g| match &g.geom {
                ticad_model::GraphicGeom::Text { item, .. } => Some(item.text.clone()),
                _ => None,
            })
        }))
        .find(|s| !s.trim().is_empty())
        .expect("corpus board has text");
    wait_for_node(&mut kit, &first_text);
    assert!(
        !row_nodes(&kit).is_empty(),
        "Text tab must list the corpus board's text items"
    );

    // 4. Zones tab
    kit.click_by_name("Zones").expect("click Zones tab");
    let keepout_col = ticad_ui::tr!("search-col-keepout");
    wait_for_node(&mut kit, &keepout_col);
    if board.zones.is_empty() {
        assert!(row_nodes(&kit).is_empty());
    } else {
        assert!(!row_nodes(&kit).is_empty());
    }

    // 5. Groups tab
    kit.click_by_name("Groups").expect("click Groups tab");
    wait_for_node(&mut kit, "Members");
    if board.groups.is_empty() {
        assert!(row_nodes(&kit).is_empty());
    } else {
        assert!(!row_nodes(&kit).is_empty());
    }

    // 6. Drills tab
    kit.click_by_name("Drills").expect("click Drills tab");
    let has_drills = !board.vias.is_empty()
        || board
            .footprints
            .iter()
            .any(|fp| fp.pads.iter().any(|p| p.drill.is_some()));
    assert!(has_drills, "corpus board must have drills");
    wait_for_node(&mut kit, "Diameter");
    wait_for_node(&mut kit, " | ");
    assert!(
        !row_nodes(&kit).is_empty(),
        "Drills tab must list the corpus board's drilled holes"
    );

    // 7. Ratsnest tab
    kit.click_by_name("Ratsnest").expect("click Ratsnest tab");
    wait_for_node(&mut kit, "From X");
    let has_ratsnest = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .and_then(|s| s.resolved_connectivity())
        .is_some_and(|c| !c.ratsnest.is_empty());
    if has_ratsnest {
        wait_for_node(&mut kit, " | ");
        assert!(!row_nodes(&kit).is_empty());
    } else {
        assert!(row_nodes(&kit).is_empty());
    }

    // UIG-020 review focus: all 7 tabs still fit cleanly at 200% scale (half logical width).
    let mut narrow_kit =
        common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [640, 480]);
    open_search_panel(&mut narrow_kit);
    for name in tab_names {
        let tab = find_tab(&narrow_kit, name);
        let bounds = tab.bounds.expect("tab has bounds at 200%");
        assert!(
            bounds.max.x <= 640.0 && bounds.max.y <= 480.0 && bounds.min.x >= 0.0,
            "tab '{name}' clipped at 200% scale: {bounds:?}"
        );
    }
}

// req: REQ_UI_163
#[test]
fn req_ui_163_rows_filter_as_user_types() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_search_panel(&mut kit);

    let board = board_from_kit(&kit);
    assert!(
        board.footprints.len() >= 2,
        "corpus board must have at least 2 footprints for filtering"
    );
    let target_ref = board
        .footprints
        .iter()
        .next()
        .expect("first footprint")
        .reference
        .clone();

    wait_for_node(&mut kit, &target_ref);
    let initial_rows = row_nodes(&kit).len();
    assert!(initial_rows > 1, "expected multiple visible footprint rows");

    // Focus the ItemTable filter input and type the target reference.
    let filter_input = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.bounds.is_some() && n.name.as_deref() != Some("Command line"))
        .expect("table filter TextInput must be present");
    let center = filter_input.bounds.unwrap().center();
    kit.click_pos(center);
    kit.feed_event(egui::Event::Text(target_ref.clone()));
    kit.settle();

    let filtered_rows = row_nodes(&kit);
    assert!(
        !filtered_rows.is_empty() && filtered_rows.len() < initial_rows,
        "typing '{target_ref}' must filter rows from {initial_rows} down to matching rows (got {})",
        filtered_rows.len()
    );
    assert!(
        filtered_rows.iter().all(|r| {
            r.name
                .as_deref()
                .is_some_and(|s| s.to_ascii_lowercase().contains(&target_ref.to_ascii_lowercase()))
        }),
        "all visible rows after filtering must match '{target_ref}'"
    );

    // Clearing the filter restores all rows.
    kit.click_by_name("Clear table filter")
        .or_else(|_| kit.click_by_name("×"))
        .expect("click clear filter button");
    kit.settle();
    let restored_rows = row_nodes(&kit).len();
    assert_eq!(
        restored_rows, initial_rows,
        "clearing filter must restore all {initial_rows} rows"
    );
}

fn registry_highlight(kit: &ticad_ui::testkit::UiTestKit) -> Vec<String> {
    let dispatcher = kit.shell().state.handle.dispatcher().expect("dispatcher");
    let registry = dispatcher.as_any().downcast_ref::<ticad_edit::Registry>().expect("registry");
    registry.highlight().nets().into_iter().collect()
}

fn highlighted_names(kit: &ticad_ui::testkit::UiTestKit) -> Vec<String> {
    let board = board_from_kit(kit);
    let nets = kit.shell().state.editor.highlighted_nets();
    let mut names: Vec<String> = nets.iter().map(|id| board.nets[id.0 as usize].clone()).collect();
    names.sort();
    names
}

fn run_command(kit: &mut ticad_ui::testkit::UiTestKit, id: &str, params: ticad_engine::command::Params) {
    let reply = kit.shell().state.handle.invoke_wait(id, params);
    assert!(!reply.is_error, "{id}: {}", reply.text);
    kit.settle();
}

#[test]
fn search_nets_highlight_is_the_one_highlight_commands_read_and_set() {
    use ticad_engine::command::Params;
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_search_panel(&mut kit);
    kit.click_by_name("Nets").expect("click Nets tab");
    let first_net = board_from_kit(&kit).nets.iter().find(|n| !n.is_empty()).expect("nets").clone();
    wait_for_node(&mut kit, &first_net);

    let click_row = |kit: &mut ticad_ui::testkit::UiTestKit, row: usize| {
        let at = row_nodes(kit)[row].bounds.expect("row bounds").center();
        kit.click_pos(at);
        kit.settle();
    };

    click_row(&mut kit, 0);
    let picked = highlighted_names(&kit);
    assert_eq!(picked.len(), 1, "a net row highlights its net");
    assert_eq!(registry_highlight(&kit), picked);

    // What `highlight.set {"nets":[]}` of the API runs.
    run_command(&mut kit, "highlight.clear", Params::new());
    assert!(highlighted_names(&kit).is_empty(), "a clear removes the panel's highlight");

    // A pick replaces a highlight that a command set.
    run_command(&mut kit, "highlight.net", Params::new().text("names", &picked[0]));
    assert_eq!(highlighted_names(&kit), picked);
    click_row(&mut kit, 1);
    let second = highlighted_names(&kit);
    assert_ne!(second, picked);
    assert_eq!(registry_highlight(&kit), second);
}

/// `highlight.net` splits its argument at spaces, so such a name takes another way.
#[test]
fn search_nets_highlight_of_a_name_with_a_space_reaches_the_registry() {
    let board = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "Net A")
  (segment (start 5 5) (end 15 5) (width 1) (layer "F.Cu") (net 1) (uuid "trk-1")))
"#;
    let dir = std::env::temp_dir().join(format!("ticad-search-highlight-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("space.kicad_pcb");
    std::fs::write(&path, board).expect("write board");
    let mut kit = ticad_ui::testkit::UiTestKit::new(Some(&path), [1280, 800]).expect("start kit");
    open_search_panel(&mut kit);
    kit.click_by_name("Nets").expect("click Nets tab");
    wait_for_node(&mut kit, "Net A");

    let at = row_nodes(&kit)[0].bounds.expect("row bounds").center();
    kit.click_pos(at);
    kit.settle();
    assert_eq!(highlighted_names(&kit), ["Net A"]);
    assert_eq!(registry_highlight(&kit), ["Net A"]);
    drop(kit);
    std::fs::remove_dir_all(&dir).expect("remove temp dir");
}
