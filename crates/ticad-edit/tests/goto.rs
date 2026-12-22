use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::{Session, Snapshot};
use ticad_edit::commands::registry;
use ticad_edit::ViewportSize;
use ticad_engine::command::Params;
use ticad_engine::markers::{MarkerStore, KEY as MARKERS_KEY};
use ticad_engine::Engine;
use ticad_model::board::{Board, NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;

fn make_pad(number: &str, pos: Point, net: NetId) -> Pad {
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (1_000_000, 600_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: ticad_model::uuids::new_uuid(),
    }
}

fn make_test_engine() -> (Engine, String) {
    let mut b = Board::new();
    let vcc = NetId(1);
    let gnd = NetId(2);
    b.nets = Arc::new(vec![String::new(), "VCC".into(), "GND".into()]);

    // Footprint U3 at (50, 40) mm with pad "7" at (52, 43) mm on net VCC.
    let fp = Footprint {
        lib_id: "Test:IC".into(),
        reference: "U3".into(),
        value: "IC".into(),
        pos: Point::mm(50.0, 40.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            make_pad("7", Point::mm(52.0, 43.0), vcc),
            make_pad("1", Point::mm(48.0, 37.0), gnd),
        ],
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
        uuid: ticad_model::uuids::new_uuid(),
    };
    b.footprints.push(fp);

    // Track on VCC from (52, 43) mm to (90, 70) mm.
    b.tracks.push(Track {
        uuid: ticad_model::uuids::new_uuid(),
        geom: TrackGeom::Segment {
            a: Point::mm(52.0, 43.0),
            b: Point::mm(90.0, 70.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: vcc,
        locked: false,
    });

    // Attach a DRC violation marker at (80, 15) mm.
    let mut snap = Snapshot::new(1, Arc::new(b));
    let mut store = MarkerStore::default();
    let key = ticad_drc::ViolationKey {
        check: "external",
        item_uuids: vec!["dfm-001".into()],
        layer: Some(LayerId::F_SILKS),
    };
    let marker_id = key.to_string();
    let marker = ticad_engine::markers::Marker {
        key,
        kind: "external",
        rule: "Minimum silkscreen clearance".into(),
        pos: Point::mm(80.0, 15.0),
        layer: Some(LayerId::F_SILKS),
        required: None,
        actual: None,
        severity: ticad_drc::Severity::Warning,
        state: ticad_drc::ViolationState::Open,
        items: vec!["dfm".into(), "Silkscreen too close to pad".into()],
        boxes: vec![ticad_model::Rect::from_points(
            Point::mm(79.0, 14.0),
            Point::mm(81.0, 16.0),
        )],
    };
    store.replace_run(None, None, vec![marker]);
    snap = snap.with_part(1, Part::Stage(MARKERS_KEY, Arc::new(store)));

    let mut engine = Engine::new();
    engine.session = Some(Session::from_snapshot(&Arc::new(snap), None));
    (engine, marker_id)
}

// req: REQ_UI_039
#[test]
fn req_ui_039_goto_coordinate_ref_net_pad_marker() {
    let (mut engine, marker_id) = make_test_engine();
    let reg = registry();
    let vp = ViewportSize::new(800.0, 600.0);
    reg.view().set_context(vp, None);

    // 1. Coordinate target
    let r = reg.invoke(
        &mut engine,
        "view.goto",
        Params::new().text("target", "15,25"),
    );
    assert!(!r.is_error, "coordinate goto failed: {}", r.text);
    assert_eq!(reg.view().state().center, Point::mm(15.0, 25.0));
    assert_eq!(reg.view().board_cursor(), Some(Point::mm(15.0, 25.0)));
    let screen_cursor = reg.view().context().1.expect("screen cursor set");
    assert!((screen_cursor.x - 400.0).abs() < 1e-3);
    assert!((screen_cursor.y - 300.0).abs() < 1e-3);

    // 2. Reference designator target
    let r = reg.invoke(&mut engine, "view.goto", Params::new().text("target", "U3"));
    assert!(!r.is_error, "ref goto failed: {}", r.text);
    assert_eq!(reg.view().state().center, Point::mm(50.0, 40.0));
    assert_eq!(reg.view().board_cursor(), Some(Point::mm(50.0, 40.0)));

    // 3. Net name target (bounds cover (52,43) to (90,70), center ~(71, 56.5))
    let r = reg.invoke(&mut engine, "view.goto", Params::new().text("target", "VCC"));
    assert!(!r.is_error, "net goto failed: {}", r.text);
    let view = reg.view().state();
    let net_cursor = reg.view().board_cursor().expect("net cursor set");
    assert!(
        (net_cursor.x - Point::mm(71.0, 56.5).x).abs() <= 600_000
            && (net_cursor.y - Point::mm(71.0, 56.5).y).abs() <= 600_000,
        "net cursor should be near net center, got {net_cursor:?}"
    );
    let p1 = view.board_to_screen(Point::mm(52.0, 43.0), vp);
    let p2 = view.board_to_screen(Point::mm(90.0, 70.0), vp);
    assert!(
        p1.x >= 0.0 && p1.x <= vp.width && p1.y >= 0.0 && p1.y <= vp.height,
        "net start must be framed: {p1:?}"
    );
    assert!(
        p2.x >= 0.0 && p2.x <= vp.width && p2.y >= 0.0 && p2.y <= vp.height,
        "net end must be framed: {p2:?}"
    );

    // 4. Pad target (U3.7)
    let r = reg.invoke(
        &mut engine,
        "view.goto",
        Params::new().text("target", "U3.7"),
    );
    assert!(!r.is_error, "pad goto failed: {}", r.text);
    assert_eq!(reg.view().state().center, Point::mm(52.0, 43.0));
    assert_eq!(reg.view().board_cursor(), Some(Point::mm(52.0, 43.0)));

    // 5. Marker ID target
    let r = reg.invoke(
        &mut engine,
        "view.goto",
        Params::new().text("target", &marker_id),
    );
    assert!(!r.is_error, "marker goto failed: {}", r.text);
    assert_eq!(reg.view().state().center, Point::mm(80.0, 15.0));
    assert_eq!(reg.view().board_cursor(), Some(Point::mm(80.0, 15.0)));

    // 6. Unknown target reports in the status bar and leaves view unchanged
    let before = reg.view().state();
    let r = reg.invoke(
        &mut engine,
        "view.goto",
        Params::new().text("target", "UNKNOWN_TARGET_XYZ"),
    );
    assert!(r.is_error, "unknown target must return error");
    assert_eq!(reg.view().state(), before);
    let status = reg
        .view()
        .take_status_message()
        .expect("unknown target must report in status bar");
    assert!(
        status.contains("UNKNOWN_TARGET_XYZ"),
        "status message should mention unknown target, got: {status}"
    );
}
