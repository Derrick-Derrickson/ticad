use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ticad_core::snapshot::Part;
use ticad_core::Snapshot;
use ticad_drc::{Severity, ViolationKey, ViolationState};
use ticad_edit::overlays::markers::marker_selection_id;
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::state::EditorState;
use ticad_edit::view::ViewportSize;
use ticad_engine::markers::{from_snapshot as markers_from_snapshot, Marker, MarkerStore, KEY as MARKERS_KEY};
use ticad_model::board::{Track, TrackGeom};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::pad::MaskPaste;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint, LayerId, NetId, Rect};
use ticad_ui::tokens::Tokens;
use ticad_ui::widgets::item_table::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};
use ticad_ui::widgets::table_sync::{
    register_table_sync_prefs, TableRowTarget, TableSync, PREF_ZOOM_ON_LIST_SELECTION,
};

fn mm(v: f64) -> Nm {
    (v * 1_000_000.0).round() as Nm
}

fn build_test_snapshot() -> Arc<Snapshot> {
    let mut board = Board::new();
    board.nets = Arc::new(vec![String::new(), "VCC".into(), "GND".into()]);

    let fp = Footprint {
        lib_id: "Test:IC".into(),
        reference: "U1".into(),
        value: "IC".into(),
        pos: Point::mm(40.0, 25.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: "fp-u1-uuid".into(),
    };
    board.footprints.push(fp);

    board.tracks.push(Track {
        uuid: "trk-vcc-uuid".into(),
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 10.0),
            b: Point::mm(40.0, 25.0),
        },
        width: mm(0.25),
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
    });
    board.tracks.push(Track {
        uuid: "trk-gnd-uuid".into(),
        geom: TrackGeom::Segment {
            a: Point::mm(80.0, 60.0),
            b: Point::mm(95.0, 60.0),
        },
        width: mm(0.25),
        layer: LayerId::F_CU,
        net: NetId(2),
        locked: false,
    });

    let snap = Snapshot::new(1, Arc::new(board));
    let key = ViolationKey {
        check: "clearance",
        item_uuids: vec!["trk-vcc-uuid".into(), "fp-u1-uuid".into()],
        layer: Some(LayerId::F_CU),
    };
    let marker = Marker {
        key,
        kind: "clearance",
        rule: "Minimum clearance".into(),
        pos: Point::mm(55.0, 35.0),
        layer: Some(LayerId::F_CU),
        required: None,
        actual: None,
        severity: Severity::Error,
        state: ViolationState::Open,
        items: vec!["trk-vcc-uuid".into(), "fp-u1-uuid".into()],
        boxes: vec![Rect::from_points(Point::mm(54.0, 34.0), Point::mm(56.0, 36.0))],
    };
    let mut store = MarkerStore::default();
    store.replace_run(None, None, vec![marker]);
    Arc::new(snap.with_part(1, Part::Stage(MARKERS_KEY, Arc::new(store))))
}

fn simple_model(rows: Vec<(RowId, &str)>) -> TableModel {
    TableModel {
        version: 1,
        columns: vec![TableColumn {
            id: "name".into(),
            title: "Name".into(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 180.0,
        }],
        rows: rows
            .into_iter()
            .map(|(id, label)| TableRow {
                id,
                cells: vec![CellValue::Text(label.to_owned())],
                editable_cells: None,
            })
            .collect(),
        empty_message: "Empty".into(),
    }
}

fn prefs_with_zoom(zoom: bool) -> PrefsHandle {
    let mut schema = Schema::new();
    register_table_sync_prefs(&mut schema);
    let handle = PrefsHandle::new(Prefs::new(schema));
    let _ = handle.set(PREF_ZOOM_ON_LIST_SELECTION, PrefValue::Bool(zoom));
    handle
}

fn render_table(
    ctx: &egui::Context,
    tokens: &Tokens,
    model: &TableModel,
    state: &mut ItemTableState,
    selection: &HashSet<RowId>,
    height: f32,
) {
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, height),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ItemTable::show(ui, tokens, model, state, selection);
            });
        },
    );
    out.textures_delta.clear();
}

// req: REQ_UI_136
#[test]
fn req_ui_136_list_selection_selects_or_highlights_on_canvas() {
    let snap = build_test_snapshot();
    let markers = markers_from_snapshot(&snap).expect("marker store");
    let marker_key = markers.iter().next().expect("one marker").key.clone();
    let marker_sel_id = marker_selection_id(&marker_key);

    let mut editor = EditorState::new();
    let prefs = prefs_with_zoom(false);
    let vp = ViewportSize::new(1280.0, 800.0);

    // 1) Net row -> highlights net on canvas.
    let mut net_sync = TableSync::new();
    let mut net_sel = HashSet::new();
    let net_targets: HashMap<RowId, TableRowTarget> =
        HashMap::from([(1, TableRowTarget::Net(NetId(1)))]);
    net_sync.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs),
        vp,
        HashSet::from([1]),
        &mut net_sel,
        false,
        true,
        |id| net_targets.get(&id).cloned(),
    );
    assert!(
        editor.is_net_highlighted(NetId(1)),
        "selecting a net row must highlight that net on the canvas"
    );

    // 2) Component row -> selects footprint UUID on canvas.
    let mut comp_sync = TableSync::new();
    let mut comp_sel = HashSet::new();
    let comp_targets: HashMap<RowId, TableRowTarget> =
        HashMap::from([(10, TableRowTarget::Object("fp-u1-uuid".into()))]);
    comp_sync.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs),
        vp,
        HashSet::from([10]),
        &mut comp_sel,
        true,
        false,
        |id| comp_targets.get(&id).cloned(),
    );
    assert_eq!(editor.selection.items(), &["fp-u1-uuid".to_string()]);

    // 3) Search result row -> selects search result UUID on canvas.
    let mut search_sync = TableSync::new();
    let mut search_sel = HashSet::new();
    let search_targets: HashMap<RowId, TableRowTarget> =
        HashMap::from([(20, TableRowTarget::Object("trk-gnd-uuid".into()))]);
    search_sync.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs),
        vp,
        HashSet::from([20]),
        &mut search_sel,
        true,
        false,
        |id| search_targets.get(&id).cloned(),
    );
    assert_eq!(editor.selection.items(), &["trk-gnd-uuid".to_string()]);

    // 4) Violation row -> selects DRC marker on canvas.
    let mut viol_sync = TableSync::new();
    let mut viol_sel = HashSet::new();
    let viol_targets: HashMap<RowId, TableRowTarget> =
        HashMap::from([(30, TableRowTarget::Object(marker_sel_id.clone()))]);
    viol_sync.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs),
        vp,
        HashSet::from([30]),
        &mut viol_sel,
        true,
        false,
        |id| viol_targets.get(&id).cloned(),
    );
    assert_eq!(editor.selection.items(), &[marker_sel_id]);
}

// req: REQ_UI_137
#[test]
fn req_ui_137_zoom_on_list_selection_setting() {
    let snap = build_test_snapshot();
    let vp = ViewportSize::new(1000.0, 800.0);

    // Setting disabled -> view stays unchanged when selecting a row.
    let mut editor = EditorState::new();
    let initial_view = editor.view.clone();
    let prefs_off = prefs_with_zoom(false);
    let mut sync_off = TableSync::new();
    let mut sel_off = HashSet::new();
    let targets: HashMap<RowId, TableRowTarget> = HashMap::from([
        (1, TableRowTarget::Object("trk-gnd-uuid".into())),
        (2, TableRowTarget::Net(NetId(1))),
    ]);

    let outcome_off = sync_off.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs_off),
        vp,
        HashSet::from([1]),
        &mut sel_off,
        true,
        false,
        |id| targets.get(&id).cloned(),
    );
    assert!(!outcome_off.zoomed);
    assert_eq!(editor.view.center, initial_view.center);
    assert_eq!(editor.view.nm_per_px, initial_view.nm_per_px);

    // Setting enabled -> view zooms to the selected object.
    let prefs_on = prefs_with_zoom(true);
    let outcome_on = sync_off.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs_on),
        vp,
        HashSet::from([1]),
        &mut sel_off,
        true,
        false,
        |id| targets.get(&id).cloned(),
    );
    assert!(outcome_on.zoomed);
    assert!(
        (editor.view.center.x - mm(87.5)).abs() < mm(1.0)
            && (editor.view.center.y - mm(60.0)).abs() < mm(1.0),
        "view should center on trk-gnd-uuid (87.5, 60.0 mm), got {:?}",
        editor.view.center
    );
    assert!(editor.view.nm_per_px < initial_view.nm_per_px);

    // Setting enabled -> selecting a net row zooms to the net's copper geometry.
    let mut net_sel = HashSet::new();
    let mut net_sync = TableSync::new();
    let outcome_net = net_sync.apply_to_editor(
        &mut editor,
        Some(&snap),
        Some(&prefs_on),
        vp,
        HashSet::from([2]),
        &mut net_sel,
        false,
        true,
        |id| targets.get(&id).cloned(),
    );
    assert!(outcome_net.zoomed);
    assert!(
        editor.view.center.x < mm(45.0),
        "view should zoom to NetId(1) around (25, 17.5 mm), got {:?}",
        editor.view.center
    );
}

// req: REQ_UI_138
#[test]
fn req_ui_138_canvas_selection_reflected_in_lists() {
    let ctx = egui::Context::default();
    let tokens = Tokens::dark();

    // Build two independent lists that both hold "target-uuid" at a far-down row (row 150 of 200).
    let mut rows_a = Vec::new();
    let mut targets_a = HashMap::new();
    let mut rows_b = Vec::new();
    let mut targets_b = HashMap::new();
    for i in 1..=200u64 {
        let uuid = if i == 150 {
            "target-uuid".to_owned()
        } else {
            format!("item-{i}")
        };
        rows_a.push((i, "row"));
        targets_a.insert(i, TableRowTarget::Object(uuid.clone()));
        rows_b.push((i + 1000, "row"));
        targets_b.insert(i + 1000, TableRowTarget::Object(uuid));
    }
    let model_a = simple_model(rows_a);
    let model_b = simple_model(rows_b);

    let mut state_a = ItemTableState::new(egui::Id::unique("list_a"));
    let mut sel_a = HashSet::new();
    let mut sync_a = TableSync::new();

    let mut state_b = ItemTableState::new(egui::Id::unique("list_b"));
    let mut sel_b = HashSet::new();
    let mut sync_b = TableSync::new();

    // Initial render near top (row 150 is off-screen).
    render_table(&ctx, &tokens, &model_a, &mut state_a, &sel_a, 220.0);
    render_table(&ctx, &tokens, &model_b, &mut state_b, &sel_b, 220.0);
    assert!(!state_a.last_rendered_range().contains(&149));
    assert!(!state_b.last_rendered_range().contains(&149));

    // Canvas selects "target-uuid".
    let mut editor = EditorState::new();
    editor.selection.replace(["target-uuid".to_owned()]);
    let rev_after_canvas = editor.selection.revision();

    let changed_a = sync_a.sync_from_editor(&editor, &model_a, &mut state_a, &mut sel_a, |id| {
        targets_a.get(&id).cloned()
    });
    let changed_b = sync_b.sync_from_editor(&editor, &model_b, &mut state_b, &mut sel_b, |id| {
        targets_b.get(&id).cloned()
    });
    assert!(changed_a && changed_b);
    assert_eq!(sel_a, HashSet::from([150]));
    assert_eq!(sel_b, HashSet::from([1150]));

    // Render both tables; both must scroll so row index 149 (RowId 150 / 1150) is visible.
    render_table(&ctx, &tokens, &model_a, &mut state_a, &sel_a, 220.0);
    render_table(&ctx, &tokens, &model_b, &mut state_b, &sel_b, 220.0);
    assert!(
        state_a.last_rendered_range().contains(&149),
        "list A should scroll to row 149, rendered {:?}",
        state_a.last_rendered_range()
    );
    assert!(
        state_b.last_rendered_range().contains(&149),
        "list B should scroll to row 149, rendered {:?}",
        state_b.last_rendered_range()
    );

    // No feedback loop: syncing again does not mutate selection or re-trigger scroll.
    assert!(!sync_a.sync_from_editor(&editor, &model_a, &mut state_a, &mut sel_a, |id| {
        targets_a.get(&id).cloned()
    }));
    assert!(!sync_b.sync_from_editor(&editor, &model_b, &mut state_b, &mut sel_b, |id| {
        targets_b.get(&id).cloned()
    }));
    assert_eq!(editor.selection.revision(), rev_after_canvas);
}
