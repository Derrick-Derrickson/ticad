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
use ticad_ui::panels::{DockEdge, Panel};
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

    // Measure UI-thread frame cost of the virtualised Constraints panel after the worker has
    // populated the model (UIG-107), without conflating it with software-Vulkan board rasterisation.
    let shell = kit.shell_mut();
    let panel = shell
        .workspace
        .panel_mut::<ConstraintsPanel>(PANEL_ID)
        .expect("ConstraintsPanel downcast");
    let state = &mut shell.state;

    let ctx = egui::Context::default();
    state.ui_tokens.apply(&ctx);
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400.0, 900.0),
        )),
        ..Default::default()
    };

    // Warm up one frame, then verify virtualisation and average over 10 frames.
    let mut out = ctx.run_ui(raw_input.clone(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            panel.ui(ui, state);
        });
    });
    out.textures_delta.clear();
    let rendered = panel.last_rendered_range();
    assert!(
        !rendered.is_empty() && rendered.len() <= 60,
        "Constraints table must virtualise visible rows, got {rendered:?} out of {}",
        model.rows.len()
    );

    let start = Instant::now();
    for _ in 0..10 {
        let mut out = ctx.run_ui(raw_input.clone(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                panel.ui(ui, state);
            });
        });
        out.textures_delta.clear();
    }
    let per_frame = start.elapsed() / 10;
    assert!(
        per_frame < Duration::from_millis(50),
        "virtualised Constraints table frame cost too high on largest board: {per_frame:?}"
    );
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_diffpair_and_group_edits_apply_in_resolver() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();

    let (net_a, net_b, net_c) = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let nets: Vec<String> = snap
            .board
            .nets
            .iter()
            .skip(1)
            .filter(|n| !n.is_empty())
            .take(3)
            .cloned()
            .collect();
        assert!(nets.len() >= 3, "corpus board must have at least 3 nets");
        (nets[0].clone(), nets[1].clone(), nets[2].clone())
    };

    // Define an explicit diff pair with non-P/N net names and a net group.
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
            .text("members", &net_c),
    );

    open_constraints_panel(&mut kit);

    // 1. Edit Pair Gap on DiffPairs tab and verify Resolver on net_a.
    let pairs_model = wait_for_model(&mut kit, ConstraintTab::DiffPairs, 1);
    let dp_row_id = pairs_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "TEST_DP")
        .expect("TEST_DP row")
        .id;
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, dp_row_id, 7, "0.28");
    }
    let updated_pairs = wait_for_model(&mut kit, ConstraintTab::DiffPairs, pairs_model.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let net_a_id = snap
            .board
            .nets
            .iter()
            .position(|n| n == &net_a)
            .map(|i| ticad_model::NetId(i as u32))
            .expect("net_a id");
        let resolver = Resolver::new(&snap.board);
        let val = resolver.value(
            &snap.board,
            &RuleKind::DiffPairGap,
            Subject {
                item: ItemRef::Track(u32::MAX),
                net: net_a_id,
                prims: &[],
            },
            None,
        );
        assert_eq!(
            val.opt,
            Some(mm_f64(0.28)),
            "DiffPairGap rule from DiffPairs tab must apply to explicit pair's net in Resolver"
        );
    }

    // 2. Edit Width on Groups tab and verify Resolver on net_c.
    let groups_model = wait_for_model(&mut kit, ConstraintTab::Groups, updated_pairs.version + 1);
    let grp_row_id = groups_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "TEST_GRP")
        .expect("TEST_GRP row")
        .id;
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, grp_row_id, 2, "0.61");
    }
    let _updated_groups = wait_for_model(&mut kit, ConstraintTab::Groups, groups_model.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let net_c_id = snap
            .board
            .nets
            .iter()
            .position(|n| n == &net_c)
            .map(|i| ticad_model::NetId(i as u32))
            .expect("net_c id");
        let resolver = Resolver::new(&snap.board);
        let val = resolver.value(
            &snap.board,
            &RuleKind::TrackWidth,
            Subject {
                item: ItemRef::Track(u32::MAX),
                net: net_c_id,
                prims: &[],
            },
            None,
        );
        assert_eq!(
            val.opt,
            Some(mm_f64(0.61)),
            "TrackWidth rule from Groups tab must apply to group member net in Resolver"
        );
    }
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_repeated_edits_replace_and_clear_restores_inherited() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();
    open_constraints_panel(&mut kit);

    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let row_id = nets_model.rows[0].id;
    let orig_width = nets_model.rows[0].cells[2].display_str().to_owned();
    assert!(
        orig_width.starts_with('('),
        "initial net width must be inherited: {orig_width:?}"
    );

    // Edit twice.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 2, "0.42");
    }
    let after_first = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model.version + 1);
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 2, "0.55");
    }
    let after_second = wait_for_model(&mut kit, ConstraintTab::Nets, after_first.version + 1);
    let row_second = after_second
        .rows
        .iter()
        .find(|r| r.id == row_id)
        .expect("row after second edit");
    assert_eq!(row_second.cells[2].display_str(), "0.550");

    // Must not pile up multiple TrackWidth rules.
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        let tw_count = rs
            .iter()
            .filter(|r| r.kind == RuleKind::TrackWidth && r.name.starts_with("c_net_"))
            .count();
        assert_eq!(tw_count, 1, "repeated edits must replace, not pile up rules");
    }

    // Clear the cell -> must remove the rule and restore inherited value.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 2, "");
    }
    let after_clear = wait_for_model(&mut kit, ConstraintTab::Nets, after_second.version + 1);
    let row_cleared = after_clear
        .rows
        .iter()
        .find(|r| r.id == row_id)
        .expect("row after clear");
    assert_eq!(
        row_cleared.cells[2].display_str(),
        orig_width,
        "clearing must restore inherited value"
    );
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        assert!(
            !rs.iter().any(|r| r.kind == RuleKind::TrackWidth && r.name.starts_with("c_net_")),
            "clearing must remove all scoped TrackWidth rules for that row"
        );
    }
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_tab_switch_ignores_stale_edit_and_via_edits_handle_drill() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();

    invoke_ok(
        &mut kit,
        "netclass.set",
        Params::new()
            .text("name", "Power")
            .text("settings", "width=0.5 clearance=0.3 via=0.8/0.4"),
    );

    open_constraints_panel(&mut kit);
    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let net_row_id = nets_model.rows[0].id;
    let net_name = nets_model.rows[0].cells[0].display_str().to_owned();

    // 1. Switch to NetClasses and immediately attempt an edit before recompute completes:
    // must be ignored (no bogus netclass created).
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel_mut::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.set_active_tab(ConstraintTab::NetClasses);
        panel.apply_cell_edit_for_test(&mut shell.state, net_row_id, 2, "0.77");
    }
    kit.settle();
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        assert!(
            !snap.board.rules.netclasses().iter().any(|c| c.name == net_name),
            "stale edit during tab switch must not create a netclass named after a net"
        );
    }

    // 2. On Nets tab, editing Via with 'D/d' sets both ViaDiameter and HoleSize.
    let nets_model2 = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model.version + 1);
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, net_row_id, 4, "0.95/0.45");
    }
    let after_via = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model2.version + 1);
    let via_row = after_via
        .rows
        .iter()
        .find(|r| r.id == net_row_id)
        .expect("net row after via edit");
    assert_eq!(via_row.cells[4].display_str(), "0.950/0.450");
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let net_id = snap
            .board
            .nets
            .iter()
            .position(|n| n == &net_name)
            .map(|i| ticad_model::NetId(i as u32))
            .expect("net id");
        let style = Resolver::new(&snap.board).via_style(
            &snap.board,
            Subject {
                item: ItemRef::Track(u32::MAX),
                net: net_id,
                prims: &[],
            },
        );
        assert_eq!(style.size, mm_f64(0.95));
        assert_eq!(style.drill, mm_f64(0.45));
    }

    // 3. On NetClasses tab with no board_path, Via edit uses object.set and clearing clears both.
    let classes_model = wait_for_model(&mut kit, ConstraintTab::NetClasses, after_via.version + 1);
    let power_row_id = classes_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "Power")
        .expect("Power row")
        .id;
    {
        let shell = kit.shell_mut();
        shell.state.board_path = None;
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, power_row_id, 4, "1.1/0.55");
    }
    let after_nc_via = wait_for_model(&mut kit, ConstraintTab::NetClasses, classes_model.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let power = snap
            .board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Power")
            .expect("Power class");
        assert_eq!(power.via_diameter, Some(mm_f64(1.1)));
        assert_eq!(power.via_drill, Some(mm_f64(0.55)));
    }
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, power_row_id, 4, "");
    }
    let _after_nc_clear = wait_for_model(&mut kit, ConstraintTab::NetClasses, after_nc_via.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let power = snap
            .board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Power")
            .expect("Power class");
        assert_eq!(power.via_diameter, None);
        assert_eq!(power.via_drill, None);
    }
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_clear_length_limit_preserves_other_limit() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();
    open_constraints_panel(&mut kit);

    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let row = &nets_model.rows[0];
    let row_id = row.id;

    // Set both Length Min (col 5) and Length Max (col 6).
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 5, "10.0");
    }
    let after_min = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model.version + 1);
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 6, "25.0");
    }
    let after_both = wait_for_model(&mut kit, ConstraintTab::Nets, after_min.version + 1);
    let both_row = after_both.rows.iter().find(|r| r.id == row_id).unwrap();
    assert_eq!(both_row.cells[5].display_str(), "10.000");
    assert_eq!(both_row.cells[6].display_str(), "25.000");

    // Clear Length Min: Length Max must remain 25.000.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 5, "");
    }
    let after_clear_min = wait_for_model(&mut kit, ConstraintTab::Nets, after_both.version + 1);
    let row_after_clear_min = after_clear_min.rows.iter().find(|r| r.id == row_id).unwrap();
    assert_ne!(row_after_clear_min.cells[5].display_str(), "10.000");
    assert_eq!(row_after_clear_min.cells[6].display_str(), "25.000");

    // Re-set Length Min, then clear Length Max: Length Min must remain 10.000.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 5, "10.0");
    }
    let after_reset_min =
        wait_for_model(&mut kit, ConstraintTab::Nets, after_clear_min.version + 1);
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, row_id, 6, "");
    }
    let after_clear_max =
        wait_for_model(&mut kit, ConstraintTab::Nets, after_reset_min.version + 1);
    let row_after_clear_max = after_clear_max.rows.iter().find(|r| r.id == row_id).unwrap();
    assert_eq!(row_after_clear_max.cells[5].display_str(), "10.000");
    assert_ne!(row_after_clear_max.cells[6].display_str(), "25.000");
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_compound_and_two_scope_rules_preserved_on_edit() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();

    invoke_ok(
        &mut kit,
        "netclass.set",
        Params::new()
            .text("name", "Power")
            .text("settings", "width=0.5 clearance=0.3 via=0.8/0.4"),
    );

    let net_a = {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        snap.board
            .nets
            .iter()
            .skip(1)
            .find(|n| !n.is_empty())
            .expect("corpus board must have a named net")
            .clone()
    };

    // Add a narrower compound rule on net_a (e.g. NetName && B.Type == 'via') and a two-scope
    // class-pair clearance rule (Power <-> Default). Neither is a single-scope row rule.
    invoke_ok(
        &mut kit,
        "rule.add",
        Params::new()
            .text("name", "narrow_net_via_clr")
            .text("kind", "clearance")
            .text("scope_a", &format!("A.NetName == '{net_a}' && B.Type == 'via'"))
            .text("scope_b", "-")
            .text("values", "min=0.9 opt=0.9"),
    );
    invoke_ok(
        &mut kit,
        "rule.add",
        Params::new()
            .text("name", "class_pair_clr")
            .text("kind", "clearance")
            .text("scope_a", "A.NetClass == 'Power'")
            .text("scope_b", "B.NetClass == 'Default'")
            .text("values", "min=0.8 opt=0.8"),
    );

    open_constraints_panel(&mut kit);
    let nets_model = wait_for_model(&mut kit, ConstraintTab::Nets, 1);
    let net_row = nets_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == net_a)
        .expect("net_a row");
    let net_row_id = net_row.id;

    // The compound rule (0.900) must NOT be displayed as the net row's own explicit clearance.
    assert_ne!(net_row.cells[3].display_str(), "0.900");

    // Edit the net's clearance cell to 0.45, then clear it: the compound rule and class-pair rule
    // must both survive untouched.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, net_row_id, 3, "0.45");
    }
    let after_set = wait_for_model(&mut kit, ConstraintTab::Nets, nets_model.version + 1);
    let row_after_set = after_set.rows.iter().find(|r| r.id == net_row_id).unwrap();
    assert_eq!(row_after_set.cells[3].display_str(), "0.450");
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        assert!(
            rs.iter().any(|r| r.name == "narrow_net_via_clr"),
            "compound rule must be preserved after editing the net row"
        );
        assert!(
            rs.iter().any(|r| r.name == "class_pair_clr"),
            "two-scope rule must be preserved after editing the net row"
        );
    }

    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, net_row_id, 3, "");
    }
    let _after_clear = wait_for_model(&mut kit, ConstraintTab::Nets, after_set.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let rs = parse_rules(&snap.board.custom_rules);
        assert!(
            rs.iter().any(|r| r.name == "narrow_net_via_clr"),
            "compound rule must be preserved after clearing the net row"
        );
        assert!(
            rs.iter().any(|r| r.name == "class_pair_clr"),
            "two-scope rule must be preserved after clearing the net row"
        );
    }
}

// req: REQ_RUL_002
#[test]
fn req_rul_002_netclass_via_diameter_only_preserves_drill() {
    let mut kit = common::start_with_corpus("pic_programmer/pic_programmer.kicad_pcb", [1400, 900]);
    kit.render_initial();

    invoke_ok(
        &mut kit,
        "netclass.set",
        Params::new()
            .text("name", "Power")
            .text("settings", "width=0.5 clearance=0.3 via=0.8/0.35"),
    );

    open_constraints_panel(&mut kit);
    let classes_model = wait_for_model(&mut kit, ConstraintTab::NetClasses, 1);
    let power_row_id = classes_model
        .rows
        .iter()
        .find(|r| r.cells[0].display_str() == "Power")
        .expect("Power row")
        .id;

    // Edit Via cell with diameter only: existing class drill (0.35mm) must be preserved.
    {
        let shell = kit.shell_mut();
        let panel = shell
            .workspace
            .panel::<ConstraintsPanel>(PANEL_ID)
            .expect("ConstraintsPanel downcast");
        panel.apply_cell_edit_for_test(&mut shell.state, power_row_id, 4, "1.2");
    }
    let after_via = wait_for_model(&mut kit, ConstraintTab::NetClasses, classes_model.version + 1);
    {
        let snap = kit.shell().state.snapshot.as_ref().expect("snapshot");
        let power = snap
            .board
            .rules
            .netclasses()
            .iter()
            .find(|c| c.name == "Power")
            .expect("Power class");
        assert_eq!(power.via_diameter, Some(mm_f64(1.2)));
        assert_eq!(power.via_drill, Some(mm_f64(0.35)));
    }
    let _ = after_via;
}
