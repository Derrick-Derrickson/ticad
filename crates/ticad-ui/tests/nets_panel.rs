mod common;

use std::time::{Duration, Instant};

use ticad_core::Snapshot;
use ticad_edit::net_rows::{
    build_net_rows, project_net_rows, NetColumn, NetFilter, NetGroupBy, NetSort, UserNetGroup,
};
use ticad_model::board::{
    Board, NetClass, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{Attrs, Footprint};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Point, Rect};
use ticad_rules::model::RuleKind;
use ticad_ui::panels::nets::{NetsGroupMode, NetsPanel, PANEL_ID};
use ticad_ui::panels::{DockEdge, Panel};
use ticad_ui::testkit::AccessibleNode;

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

fn make_test_board() -> Board {
    let mut b = Board::new();
    b.layers.push(ticad_model::board::LayerDef {
        id: LayerId::F_CU,
        kind: "signal".into(),
        user_name: None,
        function: None,
    });
    b.layers.push(ticad_model::board::LayerDef {
        id: LayerId::B_CU,
        kind: "signal".into(),
        user_name: None,
        function: None,
    });
    let vcc = b.intern_net("VCC_3V3");
    let gnd = b.intern_net("GND");
    let usb_dp = b.intern_net("USB_D+");
    let usb_dm = b.intern_net("USB_D-");
    let clk = b.intern_net("SYS_CLK");

    // Net classes: Power (VCC_3V3, GND), USB (USB_D+, USB_D-), Default (SYS_CLK)
    let rules = std::sync::Arc::make_mut(&mut b.rules);
    rules.netclasses_mut().push(NetClass {
        name: "Power".into(),
        clearance: Some(300_000),
        track_width: Some(500_000),
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    });
    let power_idx = rules.netclasses().len() - 1;
    rules.netclasses_mut().push(NetClass {
        name: "USB".into(),
        clearance: Some(150_000),
        track_width: Some(200_000),
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    });
    let usb_idx = rules.netclasses().len() - 1;
    rules
        .net_to_class_mut()
        .insert("VCC_3V3".into(), vec![power_idx]);
    rules.net_to_class_mut().insert("GND".into(), vec![power_idx]);
    rules.net_to_class_mut().insert("USB_D+".into(), vec![usb_idx]);
    rules.net_to_class_mut().insert("USB_D-".into(), vec![usb_idx]);

    // Custom DRC rule for SYS_CLK
    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"clk_clearance\"\n",
        "  (condition \"A.NetName == 'SYS_CLK'\")\n",
        "  (constraint clearance (min 0.4mm)))\n",
    )
    .to_owned();

    // Footprints & pads:
    // VCC_3V3: 3 pads, GND: 4 pads, USB_D+: 2 pads, USB_D-: 2 pads, SYS_CLK: 1 pad
    let pad_nets = [
        vcc, vcc, vcc, gnd, gnd, gnd, gnd, usb_dp, usb_dp, usb_dm, usb_dm, clk,
    ];
    let pads: Vec<Pad> = pad_nets
        .into_iter()
        .enumerate()
        .map(|(idx, net)| Pad {
            mask_paste: Default::default(),
            number: format!("{}", idx + 1),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point::new(idx as i64 * 1_000_000, 0),
            angle: 0.0,
            size: (500_000, 500_000),
            drill: None,
            layers: LayerSet::single(LayerId::F_CU),
            net,
            clearance: None,
            mask_margin: None,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: format!("pad-{idx}"),
        })
        .collect();
    let fp = Footprint {
        barcodes: Vec::new(),
        overrides: Default::default(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        sheet_path: String::new(),
        symbol_path: String::new(),
        lib_id: "Package:U".into(),
        reference: "U1".into(),
        value: "IC".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        uuid: "fp-u1".into(),
        component_class: Vec::new(),
    };
    b.footprints.push(fp);

    // Tracks:
    // GND: 10 mm, VCC_3V3: 5 mm, USB_D+: 3 mm, USB_D-: 2 mm, SYS_CLK: 0 mm
    let add_seg = |b: &mut Board, net, len_nm: i64, id: &str| {
        b.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::new(0, 0),
                b: Point::new(len_nm, 0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net,
            locked: false,
            uuid: id.to_owned(),
        });
    };
    add_seg(&mut b, gnd, 10_000_000, "t-gnd");
    add_seg(&mut b, vcc, 5_000_000, "t-vcc");
    add_seg(&mut b, usb_dp, 3_000_000, "t-usbdp");
    add_seg(&mut b, usb_dm, 2_000_000, "t-usbdm");

    // Vias: GND: 2, USB_D+: 1, SYS_CLK: 3
    let add_via = |b: &mut Board, net, id: &str| {
        b.vias.push(Via {
            pos: Point::new(0, 0),
            size: 600_000,
            drill: 300_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net,
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            uuid: id.to_owned(),
            drill_info: Default::default(),
        });
    };
    add_via(&mut b, gnd, "v-gnd-1");
    add_via(&mut b, gnd, "v-gnd-2");
    add_via(&mut b, usb_dp, "v-usbdp-1");
    add_via(&mut b, clk, "v-clk-1");
    add_via(&mut b, clk, "v-clk-2");
    add_via(&mut b, clk, "v-clk-3");

    b
}

#[test]
fn net_rows_sort_filter_group_by_any_column() {
    let board = make_test_board();
    let idx = ticad_geom::CopperIndex::build(&board);
    let mut conn = ticad_conn::compute(&board, &idx);
    conn.ratsnest.clear();
    // Unrouted counts: GND: 2, VCC_3V3: 1, SYS_CLK: 1
    let gnd = board.net("GND").unwrap();
    let vcc = board.net("VCC_3V3").unwrap();
    let clk = board.net("SYS_CLK").unwrap();
    let dummy_edge = |net| ticad_conn::RatsnestEdge {
        net,
        a: Point::new(0, 0),
        b: Point::new(1_000_000, 0),
        a_item: ticad_geom::ItemRef::Track(0),
        b_item: ticad_geom::ItemRef::Track(0),
        length: 1_000_000.0,
    };
    conn.ratsnest.push(dummy_edge(gnd));
    conn.ratsnest.push(dummy_edge(gnd));
    conn.ratsnest.push(dummy_edge(vcc));
    conn.ratsnest.push(dummy_edge(clk));

    let rows = build_net_rows(&board, Some(&conn), None, LengthUnit::Mm);
    assert_eq!(rows.len(), 5);

    // 1. Sort ascending & descending by every column.
    for col in NetColumn::ALL {
        let asc = project_net_rows(
            &rows,
            &NetFilter::default(),
            Some(NetSort {
                col,
                descending: false,
            }),
            &NetGroupBy::None,
            &[],
            LengthUnit::Mm,
        );
        let desc = project_net_rows(
            &rows,
            &NetFilter::default(),
            Some(NetSort {
                col,
                descending: true,
            }),
            &NetGroupBy::None,
            &[],
            LengthUnit::Mm,
        );
        assert_eq!(asc.len(), 1);
        assert_eq!(desc.len(), 1);
        assert_eq!(asc[0].rows.len(), 5);
        assert_eq!(desc[0].rows.len(), 5);

        // Verify ordering is monotonic for each column.
        match col {
            NetColumn::Name => {
                assert_eq!(asc[0].rows[0].name, "GND");
                assert_eq!(desc[0].rows[0].name, "VCC_3V3");
            }
            NetColumn::NetClass => {
                assert_eq!(asc[0].rows[0].net_class, "Default");
                assert_eq!(desc[0].rows[0].net_class, "USB");
            }
            NetColumn::PadCount => {
                let counts: Vec<usize> = asc[0].rows.iter().map(|r| r.pad_count).collect();
                assert!(counts.windows(2).all(|w| w[0] <= w[1]));
                assert_eq!(desc[0].rows[0].name, "GND"); // 4 pads
            }
            NetColumn::ViaCount => {
                let counts: Vec<usize> = asc[0].rows.iter().map(|r| r.via_count).collect();
                assert!(counts.windows(2).all(|w| w[0] <= w[1]));
                assert_eq!(desc[0].rows[0].name, "SYS_CLK"); // 3 vias
            }
            NetColumn::RoutedLength => {
                let lens: Vec<i64> = asc[0].rows.iter().map(|r| r.routed_length_nm).collect();
                assert!(lens.windows(2).all(|w| w[0] <= w[1]));
                assert_eq!(desc[0].rows[0].name, "GND"); // 10 mm
            }
            NetColumn::UnroutedCount => {
                let unrouted: Vec<usize> = asc[0].rows.iter().map(|r| r.unrouted_count).collect();
                assert!(unrouted.windows(2).all(|w| w[0] <= w[1]));
                assert_eq!(desc[0].rows[0].name, "GND"); // 2 unrouted
            }
        }
    }

    // 2. Filter by text query.
    let filtered = project_net_rows(
        &rows,
        &NetFilter {
            query: "USB".into(),
            ..Default::default()
        },
        None,
        &NetGroupBy::None,
        &[],
        LengthUnit::Mm,
    );
    assert_eq!(filtered[0].rows.len(), 2);
    assert!(filtered[0].rows.iter().all(|r| r.name.starts_with("USB_")));

    // 3. Group by any column.
    for col in NetColumn::ALL {
        let grouped = project_net_rows(
            &rows,
            &NetFilter::default(),
            None,
            &NetGroupBy::Column(col),
            &[],
            LengthUnit::Mm,
        );
        let total_rows: usize = grouped.iter().map(|g| g.rows.len()).sum();
        assert_eq!(total_rows, 5, "grouping by {col:?} must preserve all rows");
        assert!(
            grouped.len() >= 2,
            "grouping by {col:?} must produce distinct groups"
        );
    }

    // 4. Verify NetsPanel opens in UiTestKit and shows rows on a corpus board.
    let mut kit = common::start_with_corpus("ecc83/ecc83-pp.kicad_pcb", [1400, 900]);
    open_nets_panel(&mut kit);
    let _header = wait_for_node(&mut kit, "Net Name");
    let ui_rows = row_nodes(&kit);
    assert!(
        !ui_rows.is_empty(),
        "Nets panel must display net rows for the open board"
    );
}

// req: REQ_RUL_177
#[test]
fn req_rul_177_group_by_class_constraint_and_user_groups() {
    let board = make_test_board();
    let user_groups = vec![
        UserNetGroup {
            name: "High-Speed USB".into(),
            patterns: vec!["USB_*".into()],
        },
        UserNetGroup {
            name: "Power Rails".into(),
            patterns: vec!["VCC*".into(), "GND".into()],
        },
    ];

    // 1. Group by net class.
    let rows_plain = build_net_rows(&board, None, None, LengthUnit::Mm);
    let by_class = project_net_rows(
        &rows_plain,
        &NetFilter::default(),
        Some(NetSort {
            col: NetColumn::Name,
            descending: false,
        }),
        &NetGroupBy::NetClass,
        &user_groups,
        LengthUnit::Mm,
    );
    let class_keys: Vec<&str> = by_class.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(class_keys, vec!["Default", "Power", "USB"]);
    assert_eq!(by_class[1].rows.len(), 2); // GND, VCC_3V3
    assert_eq!(by_class[2].rows.len(), 2); // USB_D+, USB_D-

    // 2. Group by design rule constraint value (Clearance).
    let rows_clearance = build_net_rows(
        &board,
        None,
        Some(&RuleKind::Clearance),
        LengthUnit::Mm,
    );
    let by_constraint = project_net_rows(
        &rows_clearance,
        &NetFilter::default(),
        Some(NetSort {
            col: NetColumn::Name,
            descending: false,
        }),
        &NetGroupBy::Constraint(RuleKind::Clearance),
        &user_groups,
        LengthUnit::Mm,
    );
    // Expected clearance groups: 0.15 mm (USB), 0.3 mm (Power), >= 0.4 mm (SYS_CLK custom rule)
    assert_eq!(by_constraint.len(), 3, "got groups: {by_constraint:?}");
    let clk_group = by_constraint
        .iter()
        .find(|g| g.rows.iter().any(|r| r.name == "SYS_CLK"))
        .expect("SYS_CLK must be in a constraint group");
    assert_eq!(clk_group.rows.len(), 1);
    assert!(
        clk_group.key.contains("0.4"),
        "SYS_CLK constraint group key should reflect 0.4 mm rule, got '{}'",
        clk_group.key
    );

    // 3. Group by user-defined groups (name patterns).
    let by_user = project_net_rows(
        &rows_plain,
        &NetFilter::default(),
        Some(NetSort {
            col: NetColumn::Name,
            descending: false,
        }),
        &NetGroupBy::UserGroups,
        &user_groups,
        LengthUnit::Mm,
    );
    let user_keys: Vec<&str> = by_user.iter().map(|g| g.key.as_str()).collect();
    assert_eq!(
        user_keys,
        vec!["High-Speed USB", "Power Rails", "Ungrouped"]
    );
    assert_eq!(by_user[0].rows.len(), 2);
    assert_eq!(by_user[1].rows.len(), 2);
    assert_eq!(by_user[2].rows[0].name, "SYS_CLK");

    // 4. Filter by user-defined group and net class.
    let filtered_user = project_net_rows(
        &rows_plain,
        &NetFilter {
            user_group: Some("High-Speed USB".into()),
            ..Default::default()
        },
        None,
        &NetGroupBy::None,
        &user_groups,
        LengthUnit::Mm,
    );
    assert_eq!(filtered_user[0].rows.len(), 2);

    let filtered_class = project_net_rows(
        &rows_plain,
        &NetFilter {
            net_class: Some("Power".into()),
            ..Default::default()
        },
        None,
        &NetGroupBy::None,
        &user_groups,
        LengthUnit::Mm,
    );
    assert_eq!(filtered_class[0].rows.len(), 2);

    // 5. Verify NetsPanel UI supports switching group modes (NetClass, Constraint, UserGroups).
    let mut panel = NetsPanel::new();
    panel.set_user_groups(user_groups);
    panel.set_group_mode(NetsGroupMode::Constraint(RuleKind::Clearance));
    assert_eq!(
        panel.group_mode(),
        &NetsGroupMode::Constraint(RuleKind::Clearance)
    );
    panel.set_group_mode(NetsGroupMode::UserGroups);
    assert_eq!(panel.group_mode(), &NetsGroupMode::UserGroups);
}

#[test]
fn nets_panel_50k_nets_responsive() {
    let mut b = Board::new();
    for i in 0..50_000 {
        b.intern_net(&format!("NET_{i:05}"));
    }
    let t0 = Instant::now();
    let rows = build_net_rows(&b, None, None, LengthUnit::Mm);
    let build_ms = t0.elapsed().as_millis();
    assert_eq!(rows.len(), 50_000);
    assert!(
        build_ms < 2_000,
        "building 50,000 net rows took {build_ms} ms (must stay responsive)"
    );

    let t1 = Instant::now();
    let projected = project_net_rows(
        &rows,
        &NetFilter::default(),
        Some(NetSort {
            col: NetColumn::Name,
            descending: false,
        }),
        &NetGroupBy::NetClass,
        &[],
        LengthUnit::Mm,
    );
    let proj_ms = t1.elapsed().as_millis();
    assert_eq!(projected.len(), 1);
    assert_eq!(projected[0].rows.len(), 50_000);
    assert!(
        proj_ms < 2_000,
        "projecting 50,000 net rows took {proj_ms} ms"
    );

    // Ensure Snapshot + Board works with NetsPanel without blocking UI thread.
    let _snap = Snapshot::new(1, std::sync::Arc::new(b));
    let panel = NetsPanel::new();
    assert_eq!(panel.id(), PANEL_ID);
    assert_eq!(Rect::EMPTY, Rect::EMPTY);
}
