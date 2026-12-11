mod common;

use std::path::PathBuf;
use std::time::Duration;

use ticad_dsl::generated::parse_line;
use ticad_edit::net_rows::{NetColumn, NetReportEntry, NetReportFormat};
use ticad_engine::Engine;
use ticad_model::NetId;
use ticad_ui::panels::nets::{NetsGroupMode, NetsPanel, PANEL_ID};
use ticad_ui::panels::nets_actions::{
    export_net_report, format_net_report_from_table, table_to_net_report,
};
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::AccessibleNode;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_nets_actions_{}_{tag}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_nets_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Nets panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Nets panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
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
    panic!("timed out waiting for '{expected}' in Nets panel; visible names: {names:?}");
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

fn run_command(kit: &mut ticad_ui::testkit::UiTestKit, line: &str) {
    let r = ticad_dsl::exec_line(&mut &kit.shell().state.handle, line).expect("exec tl line");
    assert!(!r.reply.is_error, "command `{line}` failed: {}", r.reply.text);
}

// req: REQ_RUL_178
#[test]
fn req_rul_178_selected_nets_highlighted_on_board() {
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", [1400, 900]);
    kit.settle();
    let before_canvas = kit.screenshot();

    open_nets_panel(&mut kit);
    let _header = wait_for_node(&mut kit, "Net Name");
    let rows = row_nodes(&kit);
    assert!(rows.len() >= 2, "expected at least 2 net rows");

    let first_row = &rows[0];
    let first_name = first_row
        .name
        .as_deref()
        .unwrap()
        .split(" | ")
        .next()
        .unwrap()
        .trim()
        .to_owned();
    let first_pos = first_row.bounds.unwrap().center();

    // Click the first net row in the Nets panel.
    kit.click_pos(first_pos);
    kit.settle();

    let expected_id: NetId = {
        let snap = kit.shell().state.snapshot.as_ref().expect("open snapshot");
        snap.board.net(&first_name).expect("net exists on board")
    };
    assert!(
        kit.shell().state.editor.is_net_highlighted(expected_id),
        "selecting '{first_name}' in Nets panel must highlight it in EditorState"
    );
    assert_eq!(
        kit.shell().state.editor.highlighted_nets(),
        &std::collections::BTreeSet::from([expected_id])
    );

    // Click the second net row in the Nets panel: highlight switches to the newly selected net.
    let second_row = &rows[1];
    let second_name = second_row
        .name
        .as_deref()
        .unwrap()
        .split(" | ")
        .next()
        .unwrap()
        .trim()
        .to_owned();
    let second_pos = second_row.bounds.unwrap().center();
    kit.click_pos(second_pos);
    kit.settle();

    let second_id: NetId = {
        let snap = kit.shell().state.snapshot.as_ref().expect("open snapshot");
        snap.board.net(&second_name).expect("second net exists on board")
    };
    assert_eq!(
        kit.shell().state.editor.highlighted_nets(),
        &std::collections::BTreeSet::from([second_id]),
        "selecting '{second_name}' in Nets panel must highlight it on the board"
    );

    // Multi-net highlight: both nets highlighted in EditorState stay highlighted on canvas.
    kit.shell_mut()
        .state
        .editor
        .set_highlighted_nets([expected_id, second_id]);
    kit.settle();
    let highlighted = kit.shell().state.editor.highlighted_nets();
    assert!(highlighted.contains(&expected_id));
    assert!(highlighted.contains(&second_id));

    // Closing the Nets panel or docking it back shows the highlighted nets on the canvas.
    let _ = kit.shell_mut().workspace.hide_panel(PANEL_ID);
    kit.settle();
    let after_canvas = kit.screenshot();
    assert_ne!(
        before_canvas.rgba,
        after_canvas.rgba,
        "highlighting selected nets must visibly update the board canvas"
    );

    // Selecting empty/none clears highlight.
    kit.shell_mut().state.editor.clear_highlighted_nets();
    assert!(kit.shell().state.editor.highlighted_nets().is_empty());
}

// req: REQ_RUL_179
#[test]
fn req_rul_179_net_list_export() {
    let dir = TempDir::new("export");
    let csv_path = dir.0.join("nets_visible.csv");
    let txt_path = dir.0.join("nets_visible.txt");

    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", [1400, 900]);
    open_nets_panel(&mut kit);
    let _header = wait_for_node(&mut kit, "Net Name");

    let unfiltered_row_count = {
        let snap = kit.shell().state.snapshot.as_ref().unwrap();
        snap.board
            .nets
            .iter()
            .filter(|n| !n.is_empty())
            .count()
    };
    assert!(unfiltered_row_count > 1, "corpus board must have multiple nets");

    // Configure filter, grouping, and sort in the Nets panel so the exported file must reflect
    // the exact visible table (columns, filter, grouping, and order).
    {
        let panel = kit
            .shell_mut()
            .workspace
            .panel_mut::<NetsPanel>(PANEL_ID)
            .expect("NetsPanel downcast");
        panel.set_group_mode(NetsGroupMode::Column(NetColumn::NetClass));
        panel.set_filter_text("GND");
    }
    let _filtered_row = wait_for_node(&mut kit, "GND | Default");
    kit.settle();

    // Read the rendered widget rows (accessible " | " row names in top-to-bottom order) and
    // rendered column headers directly from the widget tree.
    let rendered_row_strings: Vec<String> = row_nodes(&kit)
        .into_iter()
        .map(|n| n.name.unwrap())
        .collect();
    assert!(
        !rendered_row_strings.is_empty(),
        "rendered Nets panel must show matching rows"
    );
    let tree_names: Vec<String> = kit
        .widget_tree()
        .into_iter()
        .filter(|n| n.bounds.is_some())
        .filter_map(|n| n.name)
        .collect();

    // Capture the visible table directly from the panel.
    let visible_table = {
        let panel = kit
            .shell()
            .workspace
            .panel::<NetsPanel>(PANEL_ID)
            .expect("NetsPanel downcast");
        let snap = kit.shell().state.snapshot.as_ref().unwrap();
        let model = panel.current_model().expect("computed model");
        table_to_net_report(
            &model,
            panel.table_state(),
            snap,
            kit.shell().state.board_path.clone(),
        )
    };
    assert!(
        !visible_table.entries.is_empty(),
        "visible table must have entries after filtering"
    );
    let group_count = visible_table
        .entries
        .iter()
        .filter(|e| matches!(e, NetReportEntry::Group { .. }))
        .count();
    assert!(
        group_count >= 1,
        "grouped export must contain at least one NetReportEntry::Group"
    );
    let filtered_rows: Vec<&Vec<String>> = visible_table
        .entries
        .iter()
        .filter_map(|e| match e {
            NetReportEntry::Row(cells) => Some(cells),
            NetReportEntry::Group { .. } => None,
        })
        .collect();
    assert!(
        !filtered_rows.is_empty() && filtered_rows.len() < unfiltered_row_count,
        "filtered row count ({}) must be > 0 and < unfiltered count ({unfiltered_row_count})",
        filtered_rows.len()
    );
    for cells in &filtered_rows {
        assert!(
            cells[0].to_ascii_uppercase().contains("GND"),
            "every exported row name '{}' must match the 'GND' filter",
            cells[0]
        );
    }

    let expected_csv = format_net_report_from_table(&visible_table, NetReportFormat::Csv);
    let expected_txt = format_net_report_from_table(&visible_table, NetReportFormat::Text);

    // 1. Export via panel action helper.
    export_net_report(&visible_table, &csv_path, None).expect("CSV export");
    let actual_csv = std::fs::read_to_string(&csv_path).unwrap();
    assert_eq!(
        actual_csv, expected_csv,
        "exported CSV file must equal the visible table"
    );

    // Verify CSV headers and data rows match the rendered widget tree (not just internal state).
    let mut csv_lines = actual_csv.lines();
    let header_line = csv_lines.next().expect("CSV header line");
    let expected_headers: Vec<&str> = header_line.split(',').collect();
    assert_eq!(expected_headers.len(), 6);
    for h in &expected_headers {
        assert!(
            tree_names.iter().any(|n| n.contains(h)),
            "CSV header '{h}' must be present in rendered widget tree"
        );
    }
    let mut csv_group_lines = 0usize;
    let mut csv_rendered_rows = Vec::new();
    for line in csv_lines {
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() == 6 && cols[1..].iter().all(|c| c.is_empty()) {
            csv_group_lines += 1;
        } else {
            assert_eq!(cols.len(), 6);
            assert!(
                cols[0].to_ascii_uppercase().contains("GND"),
                "CSV row name '{}' must match filter",
                cols[0]
            );
            csv_rendered_rows.push(cols.join(" | "));
        }
    }
    assert_eq!(csv_group_lines, group_count);
    assert_eq!(
        csv_rendered_rows, rendered_row_strings,
        "exported CSV row order and cells must match the rendered widget rows"
    );

    export_net_report(&visible_table, &txt_path, Some(NetReportFormat::Text)).expect("TXT export");
    let actual_txt = std::fs::read_to_string(&txt_path).unwrap();
    assert_eq!(
        actual_txt, expected_txt,
        "exported text file must equal the visible table"
    );
    for entry in &visible_table.entries {
        if let NetReportEntry::Group { key, count } = entry {
            assert!(
                actual_txt.contains(&format!("[{key} ({count})]")),
                "text export must contain group header [{key} ({count})]"
            );
        }
    }

    // 2. Export via `net.report FILE` through tl / registry command, and verify identical output.
    let tl_csv_path = dir.0.join("nets_tl.csv");
    let tl_line = format!("net.report \"{}\"", tl_csv_path.display());
    run_command(&mut kit, &tl_line);
    let tl_csv = std::fs::read_to_string(&tl_csv_path).unwrap();
    assert_eq!(
        tl_csv, expected_csv,
        "net.report via tl must produce the exact same file as the visible table"
    );

    // 3. Headless registry + tl parity when no panel is attached (default columns & order, UIG-125).
    let full_reg = ticad_edit::commands::registry();
    let (cmd_id, cmd_params) = parse_line(&full_reg, &format!("net.report \"{}\"", csv_path.display()))
        .expect("parse tl")
        .expect("non-empty command");
    let mut engine = Engine::new();
    let board_copy = dir.0.join("ecc83.kicad_pcb");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    std::fs::copy(&src, &board_copy).unwrap();
    engine.open(&board_copy).unwrap();
    let reply = full_reg.invoke(&mut engine, &cmd_id, cmd_params);
    assert!(!reply.is_error, "headless net.report failed: {}", reply.text);
    let headless_csv = std::fs::read_to_string(&csv_path).unwrap();
    assert!(headless_csv.starts_with("Net Name,Net Class,Pads,Vias,Routed Length (mm),Unrouted\n"));
    // Verify UIG-125 numeric formatting: '.' decimal mark, no digit grouping commas inside numbers.
    for line in headless_csv.lines().skip(1) {
        let cols: Vec<&str> = line.split(',').collect();
        assert_eq!(cols.len(), 6);
        assert!(cols[4].contains('.') && cols[4].ends_with(" mm"));
    }
}

#[test]
fn net_report_after_hiding_panel_and_opening_other_board_uses_new_board() {
    let dir = TempDir::new("switch_board");
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", [1400, 900]);
    open_nets_panel(&mut kit);
    let _header = wait_for_node(&mut kit, "Net Name");

    // Hide the Nets panel, then open a different board at the same initial revision and
    // immediately run `net.report` before the panel's next frame.
    assert!(kit.shell_mut().workspace.hide_panel(PANEL_ID));
    kit.settle();

    let other_board = dir.0.join("other_board.kicad_pcb");
    std::fs::write(
        &other_board,
        "(kicad_pcb (version 20240108) (generator \"ticad-test\")\n\
         (general (thickness 1.6))\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n\
         (net 0 \"\")\n\
         (net 1 \"OTHER_BOARD_NET\")\n\
         )\n",
    )
    .unwrap();

    run_command(
        &mut kit,
        &format!("board.open \"{}\"", other_board.display()),
    );
    kit.settle();
    let out_csv = dir.0.join("after_switch.csv");
    run_command(&mut kit, &format!("net.report \"{}\"", out_csv.display()));

    let csv = std::fs::read_to_string(&out_csv).unwrap();
    assert!(
        csv.contains("OTHER_BOARD_NET"),
        "net.report after board.open must export the new board's nets, got:\n{csv}"
    );
    assert!(
        !csv.contains("GND"),
        "net.report must not export stale nets from the previous board, got:\n{csv}"
    );
}

#[test]
fn net_report_while_panel_visible_across_board_switch_before_worker_finishes() {
    let dir = TempDir::new("visible_switch_board");
    let small_board = dir.0.join("small_board.kicad_pcb");
    std::fs::write(
        &small_board,
        "(kicad_pcb (version 20240108) (generator \"ticad-test\")\n\
         (general (thickness 1.6))\n\
         (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal))\n\
         (net 0 \"\")\n\
         (net 1 \"SMALL_BOARD_ONLY_NET\")\n\
         )\n",
    )
    .unwrap();

    let mut kit = common::start_shell([1400, 900]);
    run_command(
        &mut kit,
        &format!("board.open \"{}\"", small_board.display()),
    );
    open_nets_panel(&mut kit);
    let _ = wait_for_node(&mut kit, "SMALL_BOARD_ONLY_NET");

    // Copy a larger corpus board so switching to it keeps the Nets panel worker pending
    // across the first frame after `board.open`.
    let ecc83_copy = dir.0.join("ecc83-pp.kicad_pcb");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/ecc83/ecc83-pp.kicad_pcb");
    std::fs::copy(&src, &ecc83_copy).unwrap();

    run_command(&mut kit, &format!("board.open \"{}\"", ecc83_copy.display()));
    // Step a single frame with the Nets panel still visible: `NetsPanel::ui` submits
    // the new worker job while `self.computed` still holds `SMALL_BOARD_ONLY_NET`.
    kit.step_frame();

    let out_csv = dir.0.join("visible_switch.csv");
    run_command(&mut kit, &format!("net.report \"{}\"", out_csv.display()));

    let csv = std::fs::read_to_string(&out_csv).unwrap();
    assert!(
        csv.contains("GND"),
        "net.report across visible board switch must export the new board's nets, got:\n{csv}"
    );
    assert!(
        !csv.contains("SMALL_BOARD_ONLY_NET"),
        "net.report must not publish stale nets from the previous board while worker is pending, got:\n{csv}"
    );
}
