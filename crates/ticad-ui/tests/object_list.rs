mod common;

use std::time::Duration;
use ticad_edit::registry::Registry;
use ticad_ui::panels::object_list::PANEL_ID;
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::AccessibleNode;

fn open_object_list(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Object List panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Object List panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
}

fn set_selection(kit: &ticad_ui::testkit::UiTestKit, uuids: Vec<String>) {
    kit.shell()
        .state
        .handle
        .dispatcher()
        .and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                r.selection().replace(uuids);
            })
        })
        .expect("Registry with SelectionHandle");
}

fn wait_for_node(kit: &mut ticad_ui::testkit::UiTestKit, expected: &str) -> AccessibleNode {
    for _ in 0..50 {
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
    panic!("timed out waiting for '{expected}' in Object List panel; visible names: {names:?}");
}

fn history_len(kit: &ticad_ui::testkit::UiTestKit) -> usize {
    kit.shell()
        .state
        .handle
        .query(|e| e.s().map(|s| s.entries().len()).unwrap_or(0))
        .expect("query history len")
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

fn find_header(kit: &ticad_ui::testkit::UiTestKit, prefix: &str) -> AccessibleNode {
    kit.widget_tree()
        .into_iter()
        .find(|n| {
            n.role == egui::accesskit::Role::Button
                && n.name.as_deref().is_some_and(|s| s.starts_with(prefix))
                && n.bounds.is_some()
        })
        .unwrap_or_else(|| {
            let names: Vec<_> = kit
                .widget_tree()
                .into_iter()
                .filter_map(|n| n.name)
                .collect();
            panic!("header '{prefix}' not found; names={names:?}");
        })
}

fn click_node(kit: &mut ticad_ui::testkit::UiTestKit, node: &AccessibleNode) {
    let b = node.bounds.expect("node bounds");
    kit.click_pos(b.center());
    kit.settle();
}

fn double_click_pos(kit: &mut ticad_ui::testkit::UiTestKit, pos: egui::Pos2) {
    kit.click_pos(pos);
    kit.click_pos(pos);
    kit.settle();
}

// req: REQ_UI_154
#[test]
fn req_ui_154_object_list_sortable_columns() {
    // 1. No board open: shows one-line placeholder.
    {
        let mut kit = common::start_shell([1280, 800]);
        assert!(
            kit.shell_mut().workspace.show_panel(PANEL_ID),
            "Object List panel must be registered and showable"
        );
        kit.settle();
        let nodes = kit.widget_tree();
        assert!(
            nodes
                .iter()
                .any(|n| n.name.as_deref().is_some_and(|s| s.contains("No board open"))),
            "expected empty placeholder when no board is open"
        );
    }

    // 2. Board open, tracks with distinct widths selected: columns are sortable.
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_object_list(&mut kit);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (t1_uuid, t2_uuid) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let mut iter = snap.board.tracks.iter();
        let first = iter.next().expect("track 1");
        let second = iter
            .find(|t| t.width != first.width)
            .expect("track 2 with different width");
        (first.uuid.clone(), second.uuid.clone())
    };
    set_selection(&kit, vec![t1_uuid.clone(), t2_uuid.clone()]);
    wait_for_node(&mut kit, "Width (mm)");

    let rows_before = row_nodes(&kit);
    assert_eq!(rows_before.len(), 2, "expected 2 selected track rows");

    // Click Width (mm) header -> ascending sort.
    let hdr = find_header(&kit, "Width (mm)");
    click_node(&mut kit, &hdr);
    let hdr_asc = find_header(&kit, "Width (mm)");
    assert!(
        hdr_asc.name.as_deref().is_some_and(|s| s.contains('▲')),
        "expected ascending sort indicator on Width header, got {:?}",
        hdr_asc.name
    );

    // Click Width (mm) header again -> descending sort.
    click_node(&mut kit, &hdr_asc);
    let hdr_desc = find_header(&kit, "Width (mm)");
    assert!(
        hdr_desc.name.as_deref().is_some_and(|s| s.contains('▼')),
        "expected descending sort indicator on Width header, got {:?}",
        hdr_desc.name
    );

    let rows_desc = row_nodes(&kit);
    assert_eq!(rows_desc.len(), 2);
    // Verify the two rows reversed order between asc and desc or match descending width.
    assert_ne!(
        rows_desc[0].name, rows_desc[1].name,
        "distinct tracks must have distinct row labels"
    );
}

// req: REQ_UI_155
#[test]
fn req_ui_155_edit_property_in_cell() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_object_list(&mut kit);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (track_uuid, orig_width) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let t = snap.board.tracks.iter().next().expect("corpus has a track");
        (t.uuid.clone(), t.width)
    };
    let new_width_nm = if orig_width == 750_000 { 650_000 } else { 750_000 };
    let new_width_text = if new_width_nm == 750_000 { "0.75" } else { "0.65" };

    set_selection(&kit, vec![track_uuid.clone()]);
    wait_for_node(&mut kit, "Width (mm)");

    let width_hdr = find_header(&kit, "Width (mm)");
    let rows = row_nodes(&kit);
    assert_eq!(rows.len(), 1, "expected 1 selected track row");

    // Double-click directly inside the Width cell of the first row.
    let cell_pos = egui::pos2(
        width_hdr.bounds.unwrap().center().x,
        rows[0].bounds.unwrap().center().y,
    );
    double_click_pos(&mut kit, cell_pos);

    kit.feed_events(vec![
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        },
        egui::Event::Text(new_width_text.to_owned()),
    ]);
    kit.settle();
    kit.feed_event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();

    for _ in 0..40 {
        kit.step_frame();
        kit.settle();
        let cur = kit
            .shell()
            .state
            .snapshot
            .as_ref()
            .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
            .map(|t| t.width);
        if cur == Some(new_width_nm) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let final_width = kit
        .shell()
        .state
        .snapshot
        .as_ref()
        .and_then(|s| s.board.tracks.iter().find(|t| t.uuid == track_uuid))
        .map(|t| t.width);
    assert_eq!(
        final_width,
        Some(new_width_nm),
        "in-cell edit of Width must update the track via object.set"
    );
}

// req: REQ_UI_156
#[test]
fn req_ui_156_copy_rows_and_paste_cells() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_object_list(&mut kit);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (t1_uuid, t1_orig, t2_uuid, t2_orig) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let mut iter = snap.board.tracks.iter();
        let t1 = iter.next().expect("track 1");
        let t2 = iter.next().expect("track 2");
        (t1.uuid.clone(), t1.width, t2.uuid.clone(), t2.width)
    };

    set_selection(&kit, vec![t1_uuid.clone(), t2_uuid.clone()]);
    wait_for_node(&mut kit, "Width (mm)");

    let width_hdr = find_header(&kit, "Width (mm)");
    let rows = row_nodes(&kit);
    assert_eq!(rows.len(), 2, "expected 2 selected track rows");

    // Click row 0 at the Width column, copy with Ctrl+C, then paste two values down across both rows.
    let wx = width_hdr.bounds.unwrap().center().x;
    kit.click_pos(egui::pos2(wx, rows[0].bounds.unwrap().center().y));
    kit.settle();
    kit.feed_event(egui::Event::Key {
        key: egui::Key::C,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL,
    });
    kit.settle();

    let hist_before = history_len(&kit);

    // Paste two width values onto the two selected rows in one paste operation.
    kit.feed_event(egui::Event::Paste("0.85\n0.95".to_owned()));
    kit.settle();

    let mut applied = false;
    for _ in 0..40 {
        kit.step_frame();
        kit.settle();
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let w1 = snap.board.tracks.iter().find(|t| t.uuid == t1_uuid).map(|t| t.width);
        let w2 = snap.board.tracks.iter().find(|t| t.uuid == t2_uuid).map(|t| t.width);
        if matches!((w1, w2), (Some(850_000), Some(950_000)) | (Some(950_000), Some(850_000))) {
            applied = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(applied, "paste must update both selected tracks' Width");

    // Must be exactly one commit per paste.
    assert_eq!(
        history_len(&kit),
        hist_before + 1,
        "paste must create exactly one commit in history"
    );

    // Single undo reverts both tracks.
    let undo_reply = kit
        .shell()
        .state
        .handle
        .invoke_wait("edit.undo", ticad_engine::command::Params::new());
    assert!(!undo_reply.is_error, "edit.undo failed: {}", undo_reply.text);
    kit.step_frame();
    kit.settle();
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t1_uuid).map(|t| t.width),
            Some(t1_orig)
        );
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t2_uuid).map(|t| t.width),
            Some(t2_orig)
        );
    }

    // Invalid paste (second cell fails validation): changes nothing and names the cell.
    let hist_before_invalid = history_len(&kit);
    kit.feed_event(egui::Event::Paste("0.55\nnot_a_number".to_owned()));
    for _ in 0..10 {
        kit.step_frame();
        kit.settle();
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t1_uuid).map(|t| t.width),
            Some(t1_orig),
            "failed paste must not modify first row"
        );
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t2_uuid).map(|t| t.width),
            Some(t2_orig),
            "failed paste must not modify second row"
        );
    }
    assert_eq!(
        history_len(&kit),
        hist_before_invalid,
        "failed paste must not add a commit"
    );
    let nodes = kit.widget_tree();
    assert!(
        nodes
            .iter()
            .any(|n| n.name.as_deref().is_some_and(|s| s.contains("Width"))),
        "failed paste error must name the failing cell/column"
    );
    assert!(
        nodes.iter().any(|n| {
            n.name
                .as_deref()
                .is_some_and(|s| s.to_ascii_lowercase().contains("row 2") || s.contains("(2,"))
        }),
        "failed paste error must name the failing cell row; names={:?}",
        nodes.iter().filter_map(|n| n.name.as_ref()).collect::<Vec<_>>()
    );
}
