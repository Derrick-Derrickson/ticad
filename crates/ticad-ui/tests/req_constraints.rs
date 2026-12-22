mod common;

use std::time::{Duration, Instant};

use ticad_engine::command::Params;
use ticad_geom::ItemRef;
use ticad_model::units::mm_f64;
use ticad_rules::model::RuleKind;
use ticad_rules::resolver::Resolver;
use ticad_rules::{parse_rules, Subject};
use ticad_ui::panels::constraints::{
    ConstraintTab, ConstraintsPanel, MeasuredColumn, MeasuredColumns, PANEL_ID,
};
use ticad_ui::panels::DockEdge;
use ticad_ui::widgets::{CellValue, ColumnKind};

fn open_constraints_panel(kit: &mut ticad_ui::testkit::UiTestKit) {
    assert!(
        kit.shell_mut().workspace.show_panel(PANEL_ID),
        "Constraints panel must be registered and showable"
    );
    assert!(
        kit.shell_mut().workspace.dock_panel(PANEL_ID, DockEdge::Center),
        "Constraints panel must be dockable"
    );
    assert!(kit.shell_mut().workspace.show_panel(PANEL_ID));
}

fn wait_for_model(
    kit: &mut ticad_ui::testkit::UiTestKit,
    tab: ConstraintTab,
    min_version: u64,
) -> std::sync::Arc<ticad_ui::widgets::TableModel> {
    {
        let panel = kit
            .shell_mut()
            .workspace
            .panel_mut::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.set_active_tab(tab);
    }
    for _ in 0..80 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::ZERO));
        kit.settle();
        let panel = kit
            .shell()
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        if panel.active_tab() == tab
            && !panel.is_computing()
            && let Some(model) = panel.current_model()
            && model.version >= min_version
        {
            return model;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for ConstraintsPanel model on tab {tab:?} (min_version={min_version})");
}

fn invoke_ok(kit: &mut ticad_ui::testkit::UiTestKit, id: &str, params: Params) {
    let reply = kit
        .shell()
        .state
        .handle
        .invoke(id, params)
        .recv()
        .unwrap_or_else(|e| panic!("command {id} failed to reply: {e}"));
    assert!(!reply.is_error, "{id} error: {}", reply.text);
    kit.settle();
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_rows_for_nets_classes_pairs_groups() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();

    // Seed a custom net class, an explicit differential pair, and a net group so all four tabs
    // have concrete rows on the board.
    invoke_ok(
        &mut kit,
        "netclass.set",
        Params::new()
            .text("name", "Power")
            .text("settings", "width=0.5 clearance=0.3 via=0.8/0.4"),
    );

    let (net_a, net_b) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let nets: Vec<String> = snap
            .board
            .nets
            .iter()
            .skip(1)
            .filter(|n| !n.is_empty())
            .take(2)
            .cloned()
            .collect();
        assert!(nets.len() >= 2, "corpus board must have at least 2 nets");
        (nets[0].clone(), nets[1].clone())
    };

    invoke_ok(
        &mut kit,
        "diffpair.define",
        Params::new()
            .text("name", "TEST_DP")
            .text("positive", &net_a)
            .text("negative", &net_b),
    );
    invoke_ok(
        &mut kit,
        "netgroup.define",
        Params::new()
            .text("name", "TEST_GRP")
            .text("members", &format!("{net_a},{net_b}")),
    );

    open_constraints_panel(&mut kit);

    // 1. Nets tab: rows for nets, columns for rule values, tabular digits, inherited distinction.
    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    assert!(!nets_model.rows.is_empty(), "Nets tab must have rows");
    let col_ids: Vec<&str> = nets_model.columns.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        col_ids,
        vec![
            "name",
            "context",
            "width",
            "clearance",
            "via",
            "length_min",
            "length_max",
            "pair_gap",
            "impedance",
        ]
    );
    assert_eq!(nets_model.columns[2].kind, ColumnKind::Number);
    assert_eq!(nets_model.columns[3].kind, ColumnKind::Number);
    assert!(nets_model.columns[2].unit.is_some());

    // Inherited values on Nets tab are formatted with parentheses (UIG-045: not colour alone).
    let first_net_width = nets_model.rows[0].cells[2].display_str();
    assert!(
        first_net_width.starts_with('(') && first_net_width.ends_with(')'),
        "inherited net width must be marked without colour alone, got {first_net_width:?}"
    );

    // 2. Net Classes tab: contains Default and Power; Power's explicitly set width has no parens.
    let classes_model = wait_for_model(&mut kit, ConstraintTab::NetClasses, 2);
    let power_row = classes_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "Power")
        .expect("Power netclass row");
    assert!(
        !power_row.cells[2].display_str().starts_with('('),
        "explicitly set Power width must not be marked inherited, got {:?}",
        power_row.cells[2].display_str()
    );

    // 3. Differential Pairs tab: contains TEST_DP.
    let pairs_model = wait_for_model(&mut kit, ConstraintTab::DiffPairs, 3);
    assert!(
        pairs_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "TEST_DP"),
        "DiffPairs tab must list TEST_DP"
    );

    // 4. Groups tab: contains TEST_GRP.
    let groups_model = wait_for_model(&mut kit, ConstraintTab::Groups, 4);
    assert!(
        groups_model
            .rows
            .iter()
            .any(|r| r.cells[0].display_str() == "TEST_GRP"),
        "Groups tab must list TEST_GRP"
    );

    // 5. MeasuredColumns hook appends extra columns.
    struct DummyMeasured;
    impl MeasuredColumns for DummyMeasured {
        fn columns(&self, _tab: ConstraintTab) -> Vec<MeasuredColumn> {
            vec![MeasuredColumn {
                id: "measured_len".into(),
                title: "Routed".into(),
                unit: Some("mm".into()),
                kind: ColumnKind::Number,
                default_width: 90.0,
            }]
        }

        fn values(&self, _tab: ConstraintTab, _row_name: &str) -> Vec<CellValue> {
            vec![CellValue::Number {
                value: 12.345,
                display: "12.345".into(),
            }]
        }
    }
    let cur_ver = groups_model.version;
    {
        let panel = kit
            .shell_mut()
            .workspace
            .panel_mut::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.set_measured_columns(Some(std::sync::Arc::new(DummyMeasured)));
    }
    let with_measured = wait_for_model(&mut kit, ConstraintTab::Groups, cur_ver + 1);
    assert_eq!(with_measured.columns.last().unwrap().id, "measured_len");
    assert_eq!(
        with_measured.rows[0].cells.last().unwrap().display_str(),
        "12.345"
    );
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_cell_edit_sets_scoped_value_one_undo_step() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();
    open_constraints_panel(&mut kit);

    // 1. Edit a net's Width cell on the Nets tab.
    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let target_row = &nets_model.rows[0];
    let net_name = target_row.cells[0].display_str().to_owned();
    let row_id = target_row.id;

    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(
            &mut shell.state,
            row_id,
            2, // Width column
            "0.42",
        );
    }
    let updated_nets = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model.version + 1);
    let updated_row = updated_nets
        .rows
        .iter()
        .find(|r| r.id == row_id)
        .expect("updated net row");
    assert_eq!(updated_row.cells[2].display_str(), "0.420");

    // Verify RuleSet and Resolver both reflect the scoped rule.
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        assert!(
            rs.iter().any(|r| r.kind == RuleKind::TrackWidth),
            "rule.add must have created a TrackWidth rule"
        );
        let net_id = snap
            .board
            .nets
            .iter()
            .position(|n| n == &net_name)
            .map(|i| ticad_model::NetId(i as u32))
            .expect("net id");
        let resolver = Resolver::new(&snap.board);
        let val = resolver.value(
            &snap.board,
            &RuleKind::TrackWidth,
            Subject {
                item: ItemRef::Track(u32::MAX),
                net: net_id,
                prims: &[],
            },
            None,
        );
        assert_eq!(val.opt, Some(mm_f64(0.42)));
    }

    // Undo in ONE step!
    invoke_ok(&mut kit, "edit.undo", Params::new());
    let after_undo = wait_for_model(&mut kit, ConstraintTab::Nets, updated_nets.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        assert!(
            !rs.iter().any(|r| r.kind == RuleKind::TrackWidth && r.name.starts_with("c_")),
            "one undo step must revert the scoped TrackWidth rule"
        );
    }
    let reverted_row = after_undo
        .rows
        .iter()
        .find(|r| r.id == row_id)
        .expect("reverted net row");
    assert!(
        reverted_row.cells[2].display_str().starts_with('('),
        "after one undo step, net width must return to inherited: {:?}",
        reverted_row.cells[2].display_str()
    );

    // 2. Edit a Net Class cell (Default clearance) via netclass.set and undo in ONE step.
    let classes_model = wait_for_model(&mut kit, ConstraintTab::NetClasses, after_undo.version + 1);
    let default_row = classes_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "Default")
        .expect("Default netclass row");
    let default_row_id = default_row.id;
    let orig_clr = default_row.cells[3].display_str().to_owned();

    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(
            &mut shell.state,
            default_row_id,
            3, // Clearance column
            "0.33",
        );
    }
    let updated_classes = wait_for_model(&mut kit, ConstraintTab::NetClasses, classes_model.version + 1);
    let updated_default = updated_classes
        .rows
        .iter()
        .find(|r| r.id == default_row_id)
        .expect("updated Default row");
    assert_eq!(updated_default.cells[3].display_str(), "0.330");

    invoke_ok(&mut kit, "edit.undo", Params::new());
    let undone_classes = wait_for_model(&mut kit, ConstraintTab::NetClasses, updated_classes.version + 1);
    let reverted_default = undone_classes
        .rows
        .iter()
        .find(|r| r.id == default_row_id)
        .expect("reverted Default row");
    assert_eq!(reverted_default.cells[3].display_str(), orig_clr);
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_refreshes_when_rule_file_changes() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();
    open_constraints_panel(&mut kit);

    let initial = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let net_name = initial.rows[0].cells[0].display_str().to_owned();

    // Mutate the rules outside the panel (simulating a rule file / text editor change).
    invoke_ok(
        &mut kit,
        "rule.add",
        Params::new()
            .text("name", "external_clr_rule")
            .text("kind", "clearance")
            .text("scope_a", &format!("A.NetName == '{net_name}'"))
            .text("scope_b", "-")
            .text("values", "min=0.55mm"),
    );

    let refreshed = wait_for_model(&mut kit, ConstraintTab::Nets, initial.version + 1);
    let row = refreshed
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == net_name)
        .expect("net row after external rule change");
    assert_eq!(row.cells[3].display_str(), "0.550");
}

#[test]
fn constraints_table_frame_cost_on_largest_board() {
    // Use the largest corpus board (jetson-agx-thor-baseboard or video).
    let mut kit = common::start_with_corpus(
        "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb",
        [1400, 900],
    );
    kit.render_initial();
    open_constraints_panel(&mut kit);

    let model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    assert!(
        model.rows.len() > 100,
        "largest board must have many net rows, got {}",
        model.rows.len()
    );

    // Measure UI-thread frame cost after the worker has populated the model (UIG-107).
    // Warm up one frame, then average over 10 frames.
    kit.feed_event(egui::Event::PointerMoved(egui::Pos2::new(400.0, 400.0)));
    kit.settle();

    let start = Instant::now();
    for i in 0..10 {
        kit.feed_event(egui::Event::PointerMoved(egui::Pos2::new(
            400.0 + i as f32,
            400.0,
        )));
        kit.settle();
    }
    let per_frame = start.elapsed() / 10;
    assert!(
        per_frame < Duration::from_millis(50),
        "virtualised Constraints table frame cost too high on largest board: {per_frame:?}"
    );
}
