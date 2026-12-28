//! Net statistics columns of the Nets panel (T3.053).

mod common;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use ticad_engine::command::Params;
use ticad_model::layer::LayerId;
use ticad_model::NetId;
use ticad_signal::NetMetrics;
use ticad_testkit::boards::BoardBuilder;
use ticad_ui::panels::net_stats::NetStat;
use ticad_ui::panels::nets::{NetsGroupMode, NetsPanel, PANEL_ID};
use ticad_ui::panels::DockEdge;
use ticad_ui::testkit::UiTestKit;
use ticad_ui::widgets::{CellValue, DisplayEntry, SortDirection, TableModel};

const INNER1: &str = "In1.Cu";

/// A 4-layer board: `SIG_A` is routed on F.Cu and B.Cu through a via and has a die length on
/// one pad, `SIG_B` is routed on In1.Cu, and `SIG_C` is unrouted.
fn stats_engine() -> ticad_engine::Engine {
    let built = BoardBuilder::new()
        .layers(4)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("U1", 10.0, 10.0)
        .smd2("U2", 40.0, 10.0)
        .smd2("U3", 10.0, 30.0)
        .net("SIG_A", &[("U1", "1"), ("U2", "1")])
        .net("SIG_B", &[("U1", "2"), ("U2", "2")])
        .net("SIG_C", &[("U3", "1"), ("U3", "2")])
        .track("SIG_A", "F.Cu", 10.0, 10.0, 20.0, 10.0, 0.25)
        .track("SIG_A", "B.Cu", 20.0, 10.0, 27.0, 10.0, 0.25)
        .via("SIG_A", 20.0, 10.0, 0.6, 0.3)
        .track("SIG_B", INNER1, 12.0, 15.0, 15.0, 15.0, 0.25)
        .build();
    let mut board = (*built.snapshot().expect("builder snapshot").board).clone();
    let u1 = board
        .footprints
        .iter()
        .position(|f| f.reference == "U1")
        .expect("U1");
    board.footprints.iter_mut().nth(u1).expect("U1").pads[0].pad_to_die = Some(1_500_000);

    let mut engine = ticad_dsl::front_end_engine();
    let mut session = ticad_core::Session::from_board(board);
    let _ = session.index();
    engine.session = Some(session);
    engine
}

fn panel(kit: &UiTestKit) -> &NetsPanel {
    kit.shell()
        .workspace
        .panel::<NetsPanel>(PANEL_ID)
        .expect("NetsPanel downcast")
}

fn panel_mut(kit: &mut UiTestKit) -> &mut NetsPanel {
    kit.shell_mut()
        .workspace
        .panel_mut::<NetsPanel>(PANEL_ID)
        .expect("NetsPanel downcast")
}

fn open_nets_panel(kit: &mut UiTestKit) {
    kit.render_initial();
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
    assert!(kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center));
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
}

/// Step frames until the panel's table satisfies `ready`.
fn wait_for_model(
    kit: &mut UiTestKit,
    what: &str,
    ready: impl Fn(&TableModel) -> bool,
) -> std::sync::Arc<TableModel> {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        if let Some(model) = panel(kit).current_model()
            && ready(&model)
        {
            // One more frame so the table is projected and drawn from this model.
            kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
            kit.settle();
            return model;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn col(model: &TableModel, id: &str) -> Option<usize> {
    model.columns.iter().position(|c| c.id == id)
}

fn layer_col_id(layer: LayerId) -> String {
    NetStat::LayerLength(layer).column_id()
}

fn copper_stack(kit: &UiTestKit) -> Vec<LayerId> {
    kit.shell()
        .state
        .snapshot
        .as_ref()
        .expect("snapshot")
        .board
        .copper_stack()
}

/// Show the length column of every copper layer and wait for the table to hold them all.
fn show_all_layer_columns(kit: &mut UiTestKit) -> std::sync::Arc<TableModel> {
    let layers = copper_stack(kit);
    for &l in &layers {
        panel_mut(kit).set_layer_column_shown(l, true);
    }
    wait_for_model(kit, "all layer columns", |m| {
        layers.iter().all(|&l| col(m, &layer_col_id(l)).is_some())
    })
}

fn number(model: &TableModel, row: usize, id: &str) -> f64 {
    let c = col(model, id).unwrap_or_else(|| panic!("column '{id}' missing"));
    match &model.rows[row].cells[c] {
        CellValue::Number { value, .. } => *value,
        other => panic!("column '{id}' is not numeric: {other:?}"),
    }
}

/// A length cell in millimetres, back to integer nanometres.
fn length_nm(model: &TableModel, row: usize, id: &str) -> i64 {
    (number(model, row, id) * 1e6).round() as i64
}

fn text(model: &TableModel, row: usize, id: &str) -> String {
    let c = col(model, id).unwrap_or_else(|| panic!("column '{id}' missing"));
    model.rows[row].cells[c].display_str().to_owned()
}

fn row_of(model: &TableModel, name: &str) -> usize {
    (0..model.rows.len())
        .find(|&r| text(model, r, "name") == name)
        .unwrap_or_else(|| panic!("no row for net '{name}'"))
}

fn column_ids(model: &TableModel) -> Vec<&str> {
    model.columns.iter().map(|c| c.id.as_str()).collect()
}

fn header_names(kit: &UiTestKit) -> Vec<String> {
    kit.widget_tree()
        .into_iter()
        .filter(|n| n.role == egui::accesskit::Role::Button && n.bounds.is_some())
        .filter_map(|n| n.name)
        .collect()
}

// req: REQ_UI_102
#[test]
fn req_ui_102_columns_present_and_match_metrics() {
    let mut kit = UiTestKit::with_engine(stats_engine(), [2200, 900]).expect("shell starts");
    open_nets_panel(&mut kit);
    let model = wait_for_model(&mut kit, "net rows", |m| m.rows.len() == 3);

    // By default the routed total is shown and the per-layer columns are hidden.
    assert_eq!(
        column_ids(&model),
        [
            "name",
            "net_class",
            "pads",
            "vias",
            "routed_length",
            "unrouted",
            "delay",
            "die_length"
        ]
    );
    let headers = header_names(&kit);
    for h in [
        "Pads",
        "Vias",
        "Routed Length (mm)",
        "Unrouted",
        "Signal Delay (ps)",
        "Die Length (mm)",
    ] {
        assert!(headers.iter().any(|n| n == h), "header '{h}' not drawn: {headers:?}");
    }

    // The user shows a layer column from the panel's menu.
    kit.click_by_name("Layer Columns").expect("layer columns menu");
    kit.click_by_name("F.Cu").expect("F.Cu check box");
    let model = wait_for_model(&mut kit, "the F.Cu column", |m| {
        col(m, &layer_col_id(LayerId::F_CU)).is_some()
    });
    assert!(col(&model, &layer_col_id(LayerId::B_CU)).is_none());
    assert!(header_names(&kit).iter().any(|n| n == "F.Cu Length (mm)"));

    let model = show_all_layer_columns(&mut kit);
    let layers = copper_stack(&kit);
    assert_eq!(layers.len(), 4, "one column per copper layer");

    // Known values, so that the panel and the metrics cannot be wrong together.
    let a = row_of(&model, "SIG_A");
    assert_eq!(number(&model, a, "pads"), 2.0);
    assert_eq!(number(&model, a, "vias"), 1.0);
    assert_eq!(length_nm(&model, a, "routed_length"), 17_000_000);
    assert_eq!(length_nm(&model, a, &layer_col_id(LayerId::F_CU)), 10_000_000);
    assert_eq!(length_nm(&model, a, &layer_col_id(LayerId::B_CU)), 7_000_000);
    assert_eq!(length_nm(&model, a, "die_length"), 1_500_000);
    assert!(number(&model, a, "delay") > 0.0);
    let c = row_of(&model, "SIG_C");
    assert_eq!(number(&model, c, "unrouted"), 1.0);
    assert_eq!(length_nm(&model, c, "routed_length"), 0);
    assert_eq!(number(&model, c, "delay"), 0.0);
    assert_eq!(length_nm(&model, c, "die_length"), 0);

    let snapshot = kit.shell().state.snapshot.clone().expect("snapshot");
    for r in 0..model.rows.len() {
        let net = NetId(u32::try_from(model.rows[r].id).expect("net id"));
        let m = NetMetrics::of(&snapshot, net);
        assert_eq!(number(&model, r, "pads"), m.pad_count as f64);
        assert_eq!(number(&model, r, "vias"), m.via_count as f64);
        assert_eq!(number(&model, r, "unrouted"), m.unrouted_count as f64);
        assert_eq!(length_nm(&model, r, "routed_length"), m.total_length);
        for &l in &layers {
            assert_eq!(
                length_nm(&model, r, &layer_col_id(l)),
                m.length_by_layer.get(&l).copied().unwrap_or(0)
            );
        }
        assert_eq!((number(&model, r, "delay") * 1000.0).round() as i64, m.total_delay_fs());
        assert_eq!(length_nm(&model, r, "die_length"), m.package.length);
    }
}

// req: REQ_UI_102
#[test]
fn req_ui_102_updates_after_route_commit() {
    let engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 50.0, 40.0)
        .smd2("U1", 10.0, 20.0)
        .smd2("U2", 35.0, 20.0)
        .net("SIG", &[("U1", "2"), ("U2", "1")])
        .build();
    let mut kit = UiTestKit::with_engine(engine, [1800, 900]).expect("shell starts");
    open_nets_panel(&mut kit);
    wait_for_model(&mut kit, "net rows", |m| m.rows.len() == 1);
    panel_mut(&mut kit).set_layer_column_shown(LayerId::F_CU, true);
    let f_cu = layer_col_id(LayerId::F_CU);
    let before = wait_for_model(&mut kit, "the F.Cu column", |m| col(m, &f_cu).is_some());
    assert_eq!(number(&before, 0, "unrouted"), 1.0);
    assert_eq!(length_nm(&before, 0, "routed_length"), 0);
    assert_eq!(length_nm(&before, 0, &f_cu), 0);
    assert_eq!(number(&before, 0, "delay"), 0.0);

    let pad = |kit: &UiTestKit, reference: &str, number: &str| {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let fp = snap
            .board
            .footprints
            .iter()
            .find(|f| f.reference == reference)
            .expect("footprint");
        fp.pads.iter().find(|p| p.number == number).expect("pad").pos
    };
    let to = pad(&kit, "U2", "1");
    for (command, params) in [
        ("route.begin", Params::new().text("from", "U1.2")),
        (
            "route.to",
            Params::new()
                .text("x", &format!("{}mm", to.x as f64 / 1e6))
                .text("y", &format!("{}mm", to.y as f64 / 1e6)),
        ),
        ("route.commit", Params::new()),
    ] {
        let reply = kit
            .shell_mut()
            .state
            .handle
            .invoke(command, params)
            .recv()
            .expect("command reply");
        assert!(!reply.is_error, "{command} failed: {}", reply.text);
    }

    let after = wait_for_model(&mut kit, "the routed length", |m| {
        m.rows.len() == 1 && length_nm(m, 0, "routed_length") > 0
    });
    assert_eq!(number(&after, 0, "unrouted"), 0.0);
    assert_eq!(
        length_nm(&after, 0, &f_cu),
        length_nm(&after, 0, "routed_length")
    );
    assert!(number(&after, 0, "delay") > 0.0);
}

// req: REQ_UI_102
#[test]
fn req_ui_102_per_layer_lengths_sum_to_total() {
    let mut kit = common::start_with_corpus("video/video.kicad_pcb", [1600, 900]);
    open_nets_panel(&mut kit);
    wait_for_model(&mut kit, "net rows", |m| !m.rows.is_empty());
    let model = show_all_layer_columns(&mut kit);
    let layers = copper_stack(&kit);

    let mut on_two_layers = 0;
    for r in 0..model.rows.len() {
        let per_layer: Vec<i64> = layers
            .iter()
            .map(|&l| length_nm(&model, r, &layer_col_id(l)))
            .collect();
        assert_eq!(
            per_layer.iter().sum::<i64>(),
            length_nm(&model, r, "routed_length"),
            "net {}",
            text(&model, r, "name")
        );
        if per_layer.iter().filter(|&&l| l > 0).count() >= 2 {
            on_two_layers += 1;
        }
    }
    assert!(on_two_layers > 0, "the corpus board routes nets over several layers");
}

// req: REQ_UI_102
#[test]
fn net_stats_scroll_cost_on_largest_board() {
    let mut kit = common::start_with_corpus(
        "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb",
        [1600, 900],
    );
    open_nets_panel(&mut kit);
    // The statistics of thousands of nets are computed off the UI thread: the frame that first
    // shows the panel draws no table.
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
    assert!(
        panel(&kit).current_model().is_none(),
        "the net table was built on the UI thread"
    );
    wait_for_model(&mut kit, "net rows", |m| m.rows.len() > 1000);
    let model = show_all_layer_columns(&mut kit);
    assert!(model.columns.len() > 9, "the largest board has many copper layers");

    let version = model.version;
    let start_row = panel(&kit).table_state().last_rendered_range().start;
    let viewport = panel(&kit)
        .table_state()
        .last_viewport_rect()
        .expect("table viewport");
    kit.feed_event(egui::Event::PointerMoved(viewport.center()));
    for _ in 0..10 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -400.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
    }
    kit.settle();
    let rendered = panel(&kit).table_state().last_rendered_range();
    assert!(rendered.start > start_row, "the table did not scroll: {rendered:?}");
    assert!(
        rendered.len() <= 60,
        "only visible rows are laid out, got {rendered:?} of {}",
        model.rows.len()
    );
    assert_eq!(
        panel(&kit).current_model().expect("model").version,
        version,
        "scrolling must not recompute the table"
    );

    // The panel's own frame cost, without software-Vulkan board rasterisation.
    let shell = kit.shell_mut();
    let nets = shell
        .workspace
        .panel_mut::<NetsPanel>(PANEL_ID)
        .expect("NetsPanel downcast");
    let state = &mut shell.state;
    let ctx = egui::Context::default();
    state.ui_tokens.apply(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        ..Default::default()
    };
    let mut frame = || {
        let mut out = ctx.run_ui(raw_input.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ticad_ui::panels::Panel::ui(nets, ui, state);
            });
        });
        out.textures_delta.clear();
    };
    frame();
    let start = Instant::now();
    for _ in 0..10 {
        frame();
    }
    let per_frame = start.elapsed() / 10;
    assert!(
        per_frame < Duration::from_millis(50),
        "net table frame cost too high on the largest board: {per_frame:?}"
    );
}

fn entries(kit: &UiTestKit) -> Vec<DisplayEntry> {
    panel(kit).table_state().entries().to_vec()
}

fn row_order(kit: &UiTestKit) -> Vec<usize> {
    entries(kit)
        .iter()
        .filter_map(|e| match e {
            DisplayEntry::Row { row_idx } => Some(*row_idx),
            DisplayEntry::Group { .. } => None,
        })
        .collect()
}

fn assert_sorted(model: &TableModel, order: &[usize], column: usize, dir: SortDirection) {
    assert_eq!(order.len(), model.rows.len());
    for pair in order.windows(2) {
        let (mut a, mut b) = (&model.rows[pair[0]].cells[column], &model.rows[pair[1]].cells[column]);
        if dir == SortDirection::Descending {
            std::mem::swap(&mut a, &mut b);
        }
        match (a, b) {
            (CellValue::Number { value: a, .. }, CellValue::Number { value: b, .. }) => {
                assert!(a <= b, "column {column} is not sorted {dir:?}: {a} then {b}");
            }
            _ => assert!(
                a.display_str().to_ascii_lowercase() <= b.display_str().to_ascii_lowercase(),
                "column {column} is not sorted {dir:?}"
            ),
        }
    }
}

fn group_mode_for(id: &str, layers: &[LayerId]) -> NetsGroupMode {
    use ticad_edit::net_rows::NetColumn;
    match id {
        "name" => NetsGroupMode::Column(NetColumn::Name),
        "net_class" => NetsGroupMode::NetClass,
        "pads" => NetsGroupMode::Column(NetColumn::PadCount),
        "vias" => NetsGroupMode::Column(NetColumn::ViaCount),
        "routed_length" => NetsGroupMode::Column(NetColumn::RoutedLength),
        "unrouted" => NetsGroupMode::Column(NetColumn::UnroutedCount),
        "delay" => NetsGroupMode::Stat(NetStat::Delay),
        "die_length" => NetsGroupMode::Stat(NetStat::DieLength),
        other => NetsGroupMode::Stat(NetStat::LayerLength(
            layers
                .iter()
                .copied()
                .find(|&l| layer_col_id(l) == other)
                .unwrap_or_else(|| panic!("unexpected column '{other}'")),
        )),
    }
}

// req: REQ_UI_103
#[test]
fn req_ui_103_sort_filter_and_group_rows_by_any_column() {
    let mut kit = UiTestKit::with_engine(stats_engine(), [2400, 900]).expect("shell starts");
    open_nets_panel(&mut kit);
    wait_for_model(&mut kit, "net rows", |m| m.rows.len() == 3);
    let model = show_all_layer_columns(&mut kit);
    let layers = copper_stack(&kit);
    assert_eq!(model.columns.len(), 6 + layers.len() + 2);

    for (c, column) in model.columns.iter().enumerate() {
        // Sort: the header cycles ascending, descending, unsorted.
        let label = column.header_label();
        for (name, dir) in [
            (label.clone(), SortDirection::Ascending),
            (format!("{label} (ascending)"), SortDirection::Descending),
        ] {
            kit.click_by_name(&name).expect("column header");
            let sort = panel(&kit).table_state().sort.expect("sorted");
            assert_eq!((sort.col, sort.dir), (c, dir), "header '{label}'");
            assert_sorted(&model, &row_order(&kit), c, dir);
        }
        kit.click_by_name(&format!("{label} (descending)")).expect("column header");
        assert!(panel(&kit).table_state().sort.is_none());

        // Filter: the text of any cell finds its row, and every row left contains the text.
        for target in 0..model.rows.len() {
            let needle = model.rows[target].cells[c].display_str().to_owned();
            panel_mut(&mut kit).set_filter_text(needle.clone());
            kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
            kit.settle();
            let shown = row_order(&kit);
            assert!(shown.contains(&target), "filter '{needle}' on {label}");
            let needle = needle.to_ascii_lowercase();
            for r in shown {
                assert!(model.rows[r]
                    .cells
                    .iter()
                    .any(|v| v.display_str().to_ascii_lowercase().contains(&needle)));
            }
        }
        panel_mut(&mut kit).set_filter_text("");

        // Group: one header per distinct value, followed by the rows holding that value.
        let mode = group_mode_for(&column.id, &layers);
        panel_mut(&mut kit).set_group_mode(mode);
        let grouped = wait_for_model(&mut kit, "grouped table", |_| true);
        let distinct: HashSet<&str> = grouped.rows.iter().map(|r| r.cells[c].display_str()).collect();
        let mut keys = HashSet::new();
        let mut current = String::new();
        let mut rows = 0;
        for e in entries(&kit) {
            match e {
                DisplayEntry::Group { key, .. } => {
                    current = key.clone();
                    assert!(keys.insert(key), "group repeated");
                }
                DisplayEntry::Row { row_idx } => {
                    assert_eq!(grouped.rows[row_idx].cells[c].display_str(), current, "{label}");
                    rows += 1;
                }
            }
        }
        assert_eq!(rows, grouped.rows.len(), "grouping by {label} keeps every row");
        assert_eq!(keys.len(), distinct.len(), "grouping by {label}");
        panel_mut(&mut kit).set_group_mode(NetsGroupMode::None);
        wait_for_model(&mut kit, "ungrouped table", |_| true);
    }

    // The new columns are offered by the group-by selector.
    kit.click_by_name("Group:").expect("group-by selector");
    // The list scrolls: bring its end into view.
    let entry = kit.find_by_name("User Groups").expect("entry");
    kit.feed_event(egui::Event::PointerMoved(entry.bounds.expect("bounds").center()));
    for _ in 0..4 {
        kit.feed_event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -400.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
    }
    for _ in 0..30 {
        kit.feed_event(egui::Event::PointerMoved(entry.bounds.expect("bounds").center()));
    }
    kit.click_by_name("Signal Delay").expect("delay grouping entry");
    assert_eq!(panel(&kit).group_mode(), &NetsGroupMode::Stat(NetStat::Delay));

    // Hiding a layer column keeps the sort on the same column, and drops a grouping by the
    // hidden column.
    panel_mut(&mut kit).set_group_mode(NetsGroupMode::Stat(NetStat::LayerLength(LayerId::F_CU)));
    let grouped = wait_for_model(&mut kit, "grouped table", |_| true);
    let die = col(&grouped, "die_length").expect("die length column");
    kit.click_by_name(&grouped.columns[die].header_label())
        .expect("die length header");
    panel_mut(&mut kit).set_layer_column_shown(LayerId::F_CU, false);
    let fewer = wait_for_model(&mut kit, "F.Cu column removed", |m| {
        col(m, &layer_col_id(LayerId::F_CU)).is_none()
    });
    assert_eq!(panel(&kit).group_mode(), &NetsGroupMode::None);
    let sort = panel(&kit).table_state().sort.expect("still sorted");
    assert_eq!(sort.col, col(&fewer, "die_length").expect("die length column"));
    assert_sorted(&fewer, &row_order(&kit), sort.col, sort.dir);
}
