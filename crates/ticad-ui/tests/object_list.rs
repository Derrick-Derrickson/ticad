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

fn width_col_index(kit: &ticad_ui::testkit::UiTestKit) -> usize {
    let hdr = find_header(kit, "Width (mm)");
    let hdr_b = hdr.bounds.expect("Width header bounds");
    // Only the table's own header cells count: a toolbox button left of the table can share the
    // header's screen row.
    let table_left = row_nodes(kit)
        .first()
        .and_then(|row| row.bounds)
        .expect("a table row")
        .min
        .x;
    kit.widget_tree()
        .into_iter()
        .filter(|n| {
            n.role == egui::accesskit::Role::Button
                && n.bounds.is_some_and(|b| {
                    (b.min.y - hdr_b.min.y).abs() < 2.0
                        && b.min.x >= table_left - 2.0
                        && b.min.x < hdr_b.min.x
                })
        })
        .count()
}

fn parse_row_width(row: &AccessibleNode, width_col: usize) -> f64 {
    let name = row.name.as_deref().expect("row accessible name");
    let cell = name
        .split(" | ")
        .nth(width_col)
        .unwrap_or_else(|| panic!("missing column {width_col} in row '{name}'"));
    cell.trim()
        .parse::<f64>()
        .unwrap_or_else(|e| panic!("failed to parse width from '{cell}' in '{name}': {e}"))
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
    let width_col = width_col_index(&kit);

    // Click Width (mm) header -> ascending sort.
    let hdr = find_header(&kit, "Width (mm)");
    click_node(&mut kit, &hdr);
    let hdr_asc = find_header(&kit, "Width (mm)");
    assert!(
        hdr_asc
            .name
            .as_deref()
            .is_some_and(|s| s.contains("(ascending)")),
        "expected ascending sort indicator on Width header, got {:?}",
        hdr_asc.name
    );
    let rows_asc = row_nodes(&kit);
    assert_eq!(rows_asc.len(), 2);
    let w_asc: Vec<f64> = rows_asc
        .iter()
        .map(|r| parse_row_width(r, width_col))
        .collect();
    assert!(
        w_asc[0] < w_asc[1],
        "expected ascending Width order after first header click, got {w_asc:?} ({rows_asc:?})"
    );

    // Click Width (mm) header again -> descending sort.
    click_node(&mut kit, &hdr_asc);
    let hdr_desc = find_header(&kit, "Width (mm)");
    assert!(
        hdr_desc
            .name
            .as_deref()
            .is_some_and(|s| s.contains("(descending)")),
        "expected descending sort indicator on Width header, got {:?}",
        hdr_desc.name
    );

    let rows_desc = row_nodes(&kit);
    assert_eq!(rows_desc.len(), 2);
    let w_desc: Vec<f64> = rows_desc
        .iter()
        .map(|r| parse_row_width(r, width_col))
        .collect();
    assert!(
        w_desc[0] > w_desc[1],
        "expected descending Width order after second header click, got {w_desc:?} ({rows_desc:?})"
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

    let (t1_uuid, t1_orig, t1_layer_orig, t2_uuid, t2_orig, t2_layer_orig) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let mut iter = snap.board.tracks.iter();
        let t1 = iter.next().expect("track 1");
        let t2 = iter.next().expect("track 2");
        (t1.uuid.clone(), t1.width, t1.layer, t2.uuid.clone(), t2.width, t2.layer)
    };

    set_selection(&kit, vec![t1_uuid.clone(), t2_uuid.clone()]);
    wait_for_node(&mut kit, "Width (mm)");

    let width_hdr = find_header(&kit, "Width (mm)");
    let width_col = width_col_index(&kit);
    let rows = row_nodes(&kit);
    assert_eq!(rows.len(), 2, "expected 2 selected track rows");
    let expected_row0_cells: Vec<&str> = rows[0]
        .name
        .as_deref()
        .unwrap()
        .split(" | ")
        .collect();

    // Click row 0 at Width (selects row 0) and copy with Ctrl+C.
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

    // Verify clipboard holds the selected row as TSV with the expected cell values (UIG-102).
    let copied = kit
        .copied_text()
        .expect("Ctrl+C must place TSV text on the clipboard");
    let copied_lines: Vec<&str> = copied.lines().collect();
    assert_eq!(
        copied_lines.len(),
        1,
        "expected 1 TSV row in clipboard, got {copied:?}"
    );
    let copied_row0: Vec<&str> = copied_lines[0].split('\t').collect();
    assert_eq!(copied_row0, expected_row0_cells);
    assert_eq!(
        copied_row0[width_col],
        expected_row0_cells[width_col],
        "copied TSV must include Width cell"
    );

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
    let err_label = nodes
        .iter()
        .find(|n| {
            n.role == egui::accesskit::Role::Label
                && n.name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("row 2") && s.contains("Width"))
        })
        .unwrap_or_else(|| {
            panic!(
                "failed paste error label must name row 2 and Width; labels={:?}",
                nodes
                    .iter()
                    .filter(|n| n.role == egui::accesskit::Role::Label)
                    .filter_map(|n| n.name.as_ref())
                    .collect::<Vec<_>>()
            )
        });
    assert!(
        err_label
            .name
            .as_deref()
            .is_some_and(|s| s.contains("not_a_number")),
        "expected offending value in error label, got {:?}",
        err_label.name
    );

    // Atomic engine rollback: click row 0 at Layer and paste a valid layer for row 1
    // followed by an unknown layer for row 2. Row 1's object.set succeeds, row 2's fails
    // in the engine, and invoke_batch rolls back row 1.
    let layer_hdr = find_header(&kit, "Layer");
    let lx = layer_hdr.bounds.unwrap().center().x;
    let rows_now = row_nodes(&kit);
    kit.click_pos(egui::pos2(lx, rows_now[0].bounds.unwrap().center().y));
    kit.settle();

    let valid_new_layer = if t1_layer_orig == ticad_model::layer::LayerId::B_CU {
        "F.Cu"
    } else {
        "B.Cu"
    };
    let hist_before_engine_err = history_len(&kit);
    kit.feed_event(egui::Event::Paste(format!("{valid_new_layer}\nNoSuchLayer")));
    for _ in 0..20 {
        kit.step_frame();
        kit.settle();
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t1_uuid).map(|t| t.layer),
            Some(t1_layer_orig),
            "atomic batch rollback must leave first row layer unchanged"
        );
        assert_eq!(
            snap.board.tracks.iter().find(|t| t.uuid == t2_uuid).map(|t| t.layer),
            Some(t2_layer_orig),
            "atomic batch rollback must leave second row layer unchanged"
        );
    }
    assert_eq!(
        history_len(&kit),
        hist_before_engine_err,
        "atomic batch rollback must not add a commit"
    );
    let nodes = kit.widget_tree();
    assert!(
        nodes.iter().any(|n| {
            n.role == egui::accesskit::Role::Label
                && n.name
                    .as_deref()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("row 2") && s.contains("Layer"))
        }),
        "atomic batch error label must name row 2 and Layer; labels={:?}",
        nodes
            .iter()
            .filter(|n| n.role == egui::accesskit::Role::Label)
            .filter_map(|n| n.name.as_ref())
            .collect::<Vec<_>>()
    );
}

#[test]
fn object_list_paste_into_filter_field_changes_nothing() {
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
    assert_eq!(rows.len(), 2);

    // Focus the table body on the Width cell first.
    let wx = width_hdr.bounds.unwrap().center().x;
    kit.click_pos(egui::pos2(wx, rows[0].bounds.unwrap().center().y));
    kit.settle();

    // Now click the table's filter TextInput so it owns keyboard focus.
    let filter_node = kit
        .widget_tree()
        .into_iter()
        .find(|n| n.role == egui::accesskit::Role::TextInput && n.bounds.is_some() && n.name.as_deref() != Some("Command line"))
        .expect("Object List filter TextInput must be present");
    click_node(&mut kit, &filter_node);

    let hist_before = history_len(&kit);
    kit.feed_event(egui::Event::Paste("0.5".to_owned()));
    for _ in 0..10 {
        kit.step_frame();
        kit.settle();
        std::thread::sleep(Duration::from_millis(5));
    }

    let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
    assert_eq!(
        snap.board.tracks.iter().find(|t| t.uuid == t1_uuid).map(|t| t.width),
        Some(t1_orig),
        "pasting into filter field must not modify track 1"
    );
    assert_eq!(
        snap.board.tracks.iter().find(|t| t.uuid == t2_uuid).map(|t| t.width),
        Some(t2_orig),
        "pasting into filter field must not modify track 2"
    );
    assert_eq!(
        history_len(&kit),
        hist_before,
        "pasting into filter field must not create a commit"
    );
}

#[test]
fn object_list_manual_column_resize_survives_selection_change() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1280, 800]);
    open_object_list(&mut kit);
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    kit.settle();

    let (t1_uuid, t2_uuid) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let mut iter = snap.board.tracks.iter();
        let t1 = iter.next().expect("track 1").uuid.clone();
        let t2 = iter.next().expect("track 2").uuid.clone();
        (t1, t2)
    };

    set_selection(&kit, vec![t1_uuid]);
    wait_for_node(&mut kit, "Width (mm)");

    let hdr_before = find_header(&kit, "Width (mm)").bounds.unwrap();
    let orig_width = hdr_before.width();
    // Header click rect is `width - 6.0` wide; the resize handle sits 6 px past `click_rect.max.x`.
    let start = egui::pos2(hdr_before.max.x + 6.0, hdr_before.center().y);
    let end = egui::pos2(start.x + 60.0, start.y);

    kit.feed_event(egui::Event::PointerMoved(start));
    kit.feed_event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    kit.step_frame();
    kit.feed_event(egui::Event::PointerMoved(end));
    kit.step_frame();
    kit.feed_event(egui::Event::PointerButton {
        pos: end,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    kit.settle();

    let resized_width = find_header(&kit, "Width (mm)").bounds.unwrap().width();
    assert!(
        resized_width > orig_width + 40.0,
        "dragging column resize handle must widen Width column (orig={orig_width}, resized={resized_width})"
    );

    // Change selection to another track (same column set) and let the list worker recompute.
    set_selection(&kit, vec![t2_uuid]);
    for _ in 0..20 {
        kit.step_frame();
        kit.settle();
        std::thread::sleep(Duration::from_millis(5));
    }

    let after_width = find_header(&kit, "Width (mm)").bounds.unwrap().width();
    assert!(
        (after_width - resized_width).abs() <= 1.0,
        "user-resized column width must survive selection change (resized={resized_width}, after={after_width})"
    );
}
