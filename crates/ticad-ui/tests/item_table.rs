use std::collections::HashSet;
use std::time::{Duration, Instant};

use ticad_ui::tokens::Tokens;
use ticad_ui::widgets::item_table::{
    CellEdit, CellValue, ColumnKind, DisplayEntry, ItemTable, ItemTableState, RowId,
    SortDirection, SortSpec, TableColumn, TableModel, TableModelSlot, TableOutput, TableRow,
};

fn sample_columns() -> Vec<TableColumn> {
    vec![
        TableColumn {
            id: "ref".into(),
            title: "Ref".into(),
            unit: None,
            kind: ColumnKind::Text,
            editable: true,
            default_width: 120.0,
        },
        TableColumn {
            id: "net".into(),
            title: "Net".into(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 140.0,
        },
        TableColumn {
            id: "width".into(),
            title: "Width".into(),
            unit: Some("mm".into()),
            kind: ColumnKind::Number,
            editable: true,
            default_width: 100.0,
        },
        TableColumn {
            id: "locked".into(),
            title: "Locked".into(),
            unit: None,
            kind: ColumnKind::Check,
            editable: true,
            default_width: 70.0,
        },
    ]
}

fn sample_model(count: usize) -> TableModel {
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let net = match i % 3 {
            0 => "GND",
            1 => "VCC",
            _ => "SDA",
        };
        let width = ((count - i) % 50) as f64 * 0.25 + 0.1;
        rows.push(TableRow {
            id: (i + 1) as RowId,
            cells: vec![
                CellValue::Text(format!("R{}", i + 1)),
                CellValue::Text(net.into()),
                CellValue::Number {
                    value: width,
                    display: format!("{width:.2}"),
                },
                CellValue::Bool(i % 2 == 0),
            ],
            editable_cells: None,
        });
    }
    TableModel {
        version: 1,
        columns: sample_columns(),
        rows,
        empty_message: "No items. Add a component to inspect it.".into(),
    }
}

fn run_table_frame(
    ctx: &egui::Context,
    tokens: &Tokens,
    model: &TableModel,
    state: &mut ItemTableState,
    selection: &HashSet<RowId>,
    events: Vec<egui::Event>,
) -> TableOutput {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 480.0),
        )),
        events,
        ..Default::default()
    };
    let mut output = TableOutput::default();
    let mut full_out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            output = ItemTable::show(ui, tokens, model, state, selection);
        });
    });
    full_out.textures_delta.clear();
    output
}

fn key_press(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        },
    ]
}

// Infrastructure test, no requirement (T2.072: 200k rows virtualised frame time matches 20 rows).
#[test]
fn table_200k_rows_costs_like_20() {
    let tokens = Tokens::dark();
    let model_20 = sample_model(20);
    let model_200k = sample_model(200_000);

    // Off-UI-thread swap via TableModelSlot.
    let slot = TableModelSlot::new(model_20.clone());
    let snap_20 = slot.snapshot();
    assert_eq!(snap_20.rows.len(), 20);

    let ctx_20 = egui::Context::default();
    tokens.apply(&ctx_20);
    let mut state_20 = ItemTableState::new(egui::Id::unique("tbl"));
    let sel_20 = HashSet::new();

    // Warmup frame (builds projection).
    run_table_frame(&ctx_20, &tokens, &model_20, &mut state_20, &sel_20, vec![]);

    const FRAMES: u32 = 30;
    let t0 = Instant::now();
    for _ in 0..FRAMES {
        run_table_frame(&ctx_20, &tokens, &model_20, &mut state_20, &sel_20, vec![]);
    }
    let per_frame_20 = t0.elapsed() / FRAMES;

    // Swap in 200k-row model as a background thread would.
    slot.swap(model_200k);
    let snap_200k = slot.snapshot();
    assert_eq!(snap_200k.rows.len(), 200_000);

    let ctx_200k = egui::Context::default();
    tokens.apply(&ctx_200k);
    let mut state_200k = ItemTableState::new(egui::Id::unique("tbl"));
    let sel_200k = HashSet::new();

    // Warmup frame (builds projection once).
    run_table_frame(
        &ctx_200k,
        &tokens,
        &snap_200k,
        &mut state_200k,
        &sel_200k,
        vec![],
    );

    // Only visible rows are laid out.
    let rendered = state_200k.last_rendered_range();
    assert!(
        rendered.len() <= 40 && !rendered.is_empty(),
        "expected virtualised range <= 40 rows, got {rendered:?}"
    );

    let t1 = Instant::now();
    for _ in 0..FRAMES {
        run_table_frame(
            &ctx_200k,
            &tokens,
            &snap_200k,
            &mut state_200k,
            &sel_200k,
            vec![],
        );
    }
    let per_frame_200k = t1.elapsed() / FRAMES;

    // 200k rows must cost about the same per frame as 20 rows (well under 3x or 2ms slack).
    let budget = (per_frame_20.mul_f64(3.0)).max(Duration::from_millis(2));
    assert!(
        per_frame_200k <= budget,
        "200k-row frame ({per_frame_200k:?}) exceeded budget ({budget:?}, 20-row was {per_frame_20:?})"
    );
}

// Infrastructure test, no requirement (T2.072 / UIG-101 / UIG-103: sort, filter, group, empty state).
#[test]
fn table_sort_filter_group() {
    let tokens = Tokens::dark();
    let model = TableModel {
        version: 1,
        columns: sample_columns(),
        rows: vec![
            TableRow {
                id: 1,
                cells: vec![
                    CellValue::Text("R10".into()),
                    CellValue::Text("VCC".into()),
                    CellValue::Number {
                        value: 10.0,
                        display: "10.00".into(),
                    },
                    CellValue::Bool(false),
                ],
                editable_cells: None,
            },
            TableRow {
                id: 2,
                cells: vec![
                    CellValue::Text("R2".into()),
                    CellValue::Text("GND".into()),
                    CellValue::Number {
                        value: 2.0,
                        display: "2.00".into(),
                    },
                    CellValue::Bool(true),
                ],
                editable_cells: None,
            },
            TableRow {
                id: 3,
                cells: vec![
                    CellValue::Text("C1".into()),
                    CellValue::Text("GND".into()),
                    CellValue::Number {
                        value: 0.5,
                        display: "0.50".into(),
                    },
                    CellValue::Bool(false),
                ],
                editable_cells: None,
            },
        ],
        empty_message: "No violations. Run DRC to check the board.".into(),
    };

    let ctx = egui::Context::default();
    tokens.apply(&ctx);
    let mut state = ItemTableState::new(egui::Id::unique("tbl"));
    let sel = HashSet::new();

    // 1. Numeric sort ascending on column 2 (Width): 0.50 (id=3), 2.00 (id=2), 10.00 (id=1).
    state.sort = Some(SortSpec {
        col: 2,
        dir: SortDirection::Ascending,
    });
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    let row_ids: Vec<RowId> = state
        .entries()
        .iter()
        .filter_map(|e| match e {
            DisplayEntry::Row { row_idx } => Some(model.rows[*row_idx].id),
            DisplayEntry::Group { .. } => None,
        })
        .collect();
    assert_eq!(row_ids, vec![3, 2, 1]);

    // Descending numeric sort: 10.00, 2.00, 0.50.
    state.sort = Some(SortSpec {
        col: 2,
        dir: SortDirection::Descending,
    });
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    let row_ids_desc: Vec<RowId> = state
        .entries()
        .iter()
        .filter_map(|e| match e {
            DisplayEntry::Row { row_idx } => Some(model.rows[*row_idx].id),
            DisplayEntry::Group { .. } => None,
        })
        .collect();
    assert_eq!(row_ids_desc, vec![1, 2, 3]);

    // 2. Grouping by Net (column 1): GND (2), VCC (1).
    state.sort = None;
    state.group_by = Some(1);
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    let entries = state.entries();
    assert_eq!(entries.len(), 5); // 2 group headers + 3 rows
    assert!(matches!(
        &entries[0],
        DisplayEntry::Group { key, count: 2, collapsed: false } if key == "GND"
    ));

    // Collapse "GND" group -> its 2 child rows are hidden.
    state.toggle_group("GND");
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    assert_eq!(state.entries().len(), 3); // GND (collapsed) + VCC + R10

    // 3. Filter "R2" -> only GND group (expanded or collapsed, wait: GND has 1 match) and R2.
    state.collapsed_groups.clear();
    state.filter = "r2".into();
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    let filtered_ids: Vec<RowId> = state
        .entries()
        .iter()
        .filter_map(|e| match e {
            DisplayEntry::Row { row_idx } => Some(model.rows[*row_idx].id),
            DisplayEntry::Group { .. } => None,
        })
        .collect();
    assert_eq!(filtered_ids, vec![2]);

    // 4. Filter with no matches -> 0 entries, empty-state placeholder rendered.
    state.filter = "zzz_missing".into();
    run_table_frame(&ctx, &tokens, &model, &mut state, &sel, vec![]);
    assert!(state.entries().is_empty());

    // 5. Empty model -> 0 entries, empty_message shown.
    let empty_model = TableModel {
        version: 2,
        columns: sample_columns(),
        rows: vec![],
        empty_message: "No violations. Run DRC to check the board.".into(),
    };
    state.filter.clear();
    run_table_frame(&ctx, &tokens, &empty_model, &mut state, &sel, vec![]);
    assert!(state.entries().is_empty());
}

// Infrastructure test, no requirement (T2.072 / UIG-102: keyboard navigation and in-cell edit).
#[test]
fn table_keyboard_navigation_and_edit() {
    let tokens = Tokens::dark();
    let model = sample_model(5);
    let ctx = egui::Context::default();
    tokens.apply(&ctx);

    let mut state = ItemTableState::new(egui::Id::unique("tbl"));
    let mut selection: HashSet<RowId> = HashSet::new();

    // Initial frame + focus the table body.
    run_table_frame(&ctx, &tokens, &model, &mut state, &selection, vec![]);
    ctx.memory_mut(|m| m.request_focus(state.body_id()));
    run_table_frame(&ctx, &tokens, &model, &mut state, &selection, vec![]);

    // ArrowDown selects row 0 (id=1).
    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::ArrowDown, egui::Modifiers::NONE),
    );
    let new_sel = out.selection_change.expect("ArrowDown should emit selection_change");
    assert_eq!(new_sel, HashSet::from([1]));
    selection = new_sel;

    // ArrowDown again moves to row 1 (id=2).
    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::ArrowDown, egui::Modifiers::NONE),
    );
    let new_sel = out.selection_change.expect("second ArrowDown emits selection_change");
    assert_eq!(new_sel, HashSet::from([2]));
    selection = new_sel;

    // Move right 3 times to reach column 3 (Locked, Check column).
    for _ in 0..3 {
        run_table_frame(
            &ctx,
            &tokens,
            &model,
            &mut state,
            &selection,
            key_press(egui::Key::ArrowRight, egui::Modifiers::NONE),
        );
    }
    assert_eq!(state.focused_col, 3);

    // Space toggles the Check cell on row id=2 (initially false -> true).
    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::Space, egui::Modifiers::NONE),
    );
    assert_eq!(
        out.edited_cell,
        Some(CellEdit {
            row_id: 2,
            col: 3,
            value: CellValue::Bool(true),
        })
    );

    // Move left 3 times back to column 0 (Ref, editable Text column).
    for _ in 0..3 {
        run_table_frame(
            &ctx,
            &tokens,
            &model,
            &mut state,
            &selection,
            key_press(egui::Key::ArrowLeft, egui::Modifiers::NONE),
        );
    }
    assert_eq!(state.focused_col, 0);

    // F2 starts in-cell editing.
    run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::F2, egui::Modifiers::NONE),
    );
    assert!(state.editing.is_some(), "F2 should enter in-cell edit mode");

    // Escape cancels editing without committing.
    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::Escape, egui::Modifiers::NONE),
    );
    assert!(state.editing.is_none(), "Escape should exit edit mode");
    assert!(out.edited_cell.is_none(), "Escape must not commit edit");
    assert!(
        ctx.memory(|m| m.has_focus(state.body_id())),
        "body_id should regain focus after Escape, focused={:?}",
        ctx.memory(|m| m.focused())
    );

    // Enter starts editing again, type replacement text, and press Enter to commit.
    run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::Enter, egui::Modifiers::NONE),
    );
    assert!(state.editing.is_some(), "Enter should enter edit mode");
    if let Some(edit) = state.editing.as_mut() {
        edit.buffer = "R200".into();
    }
    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(egui::Key::Enter, egui::Modifiers::NONE),
    );
    assert!(state.editing.is_none(), "Enter should commit and exit edit mode");
    assert_eq!(
        out.edited_cell,
        Some(CellEdit {
            row_id: 2,
            col: 0,
            value: CellValue::Text("R200".into()),
        })
    );
}

// Infrastructure test, no requirement (T2.072 / UIG-102: Ctrl+C copies selected rows as TSV).
#[test]
fn table_copy_rows_as_tsv() {
    let tokens = Tokens::dark();
    let model = TableModel {
        version: 1,
        columns: sample_columns(),
        rows: vec![
            TableRow {
                id: 10,
                cells: vec![
                    CellValue::Text("R1".into()),
                    CellValue::Text("GND".into()),
                    CellValue::Number {
                        value: 0.25,
                        display: "0.25".into(),
                    },
                    CellValue::Bool(true),
                ],
                editable_cells: None,
            },
            TableRow {
                id: 20,
                cells: vec![
                    CellValue::Text("R2".into()),
                    CellValue::Text("VCC".into()),
                    CellValue::Number {
                        value: 0.50,
                        display: "0.50".into(),
                    },
                    CellValue::Bool(false),
                ],
                editable_cells: None,
            },
            TableRow {
                id: 30,
                cells: vec![
                    CellValue::Text("C1".into()),
                    CellValue::Text("SDA".into()),
                    CellValue::Number {
                        value: 0.15,
                        display: "0.15".into(),
                    },
                    CellValue::Bool(true),
                ],
                editable_cells: None,
            },
        ],
        empty_message: "Empty".into(),
    };

    let ctx = egui::Context::default();
    tokens.apply(&ctx);
    let mut state = ItemTableState::new(egui::Id::unique("tbl"));
    // Caller owns selection: select rows 10 and 30.
    let selection = HashSet::from([10, 30]);

    run_table_frame(&ctx, &tokens, &model, &mut state, &selection, vec![]);
    ctx.memory_mut(|m| m.request_focus(state.body_id()));
    run_table_frame(&ctx, &tokens, &model, &mut state, &selection, vec![]);

    let out = run_table_frame(
        &ctx,
        &tokens,
        &model,
        &mut state,
        &selection,
        key_press(
            egui::Key::C,
            egui::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        ),
    );

    assert_eq!(
        out.copied_tsv.as_deref(),
        Some("R1\tGND\t0.25\ttrue\nC1\tSDA\t0.15\ttrue")
    );
}
