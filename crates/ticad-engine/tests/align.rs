//! Integration tests for `align.*` and `distribute.*` (T2.440, REQ_BRD_095,
//! REQ_BRD_096, REQ_BRD_097, REQ_BRD_101).

use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::align::{
    align_items, align_to_grid, distribute_items, AlignEdge, DistributeAxis, DistributeMode,
    ExtentKind,
};
use ticad_engine::{courtyard, Engine};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::grid::{Grid, GridKind, GridObjectType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Nm, Point, Rect};
use ticad_model::Item;

fn make_footprint(
    reference: &str,
    uuid: &str,
    pos: Point,
    half_w: Nm,
    half_h: Nm,
    with_courtyard: bool,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(1.0), mm_f64(1.0)),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net: NetId::NONE,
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
        uuid: format!("{uuid}-pad1"),
    };

    let mut graphics = Vec::new();
    if with_courtyard {
        let a = Point::new(pos.x - half_w, pos.y - half_h);
        let b = Point::new(pos.x + half_w, pos.y + half_h);
        graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Rect { a, b }),
            width: 50_000,
            filled: false,
            layer: LayerId::F_CRTYD,
            net: NetId::NONE,
            uuid: format!("{uuid}-crtyd"),
        });
    }

    Footprint {
        lib_id: "Test:Part".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics,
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
        fields: vec![
            Field {
                name: "Reference".into(),
                text: reference.into(),
                layer: LayerId::F_SILKS,
                position: Point::ZERO,
                size: (1_000_000, 1_000_000),
                style: FieldStyle::default(),
                visible: true,
            },
            Field {
                name: "Value".into(),
                text: "10k".into(),
                layer: LayerId::F_FAB,
                position: Point::ZERO,
                size: (1_000_000, 1_000_000),
                style: FieldStyle::default(),
                visible: false,
            },
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

struct TmpDir(std::path::PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_engine_align_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn engine_with_footprints(tag: &str, fps: Vec<Footprint>) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let ops = fps.into_iter().map(|f| Op::Add(Item::Footprint(f))).collect();
    e.apply(ops).unwrap();
    (dir, e)
}

fn fp_extent(e: &Engine, reference: &str) -> Rect {
    let b = e.board().unwrap();
    let f = b.footprint(reference).unwrap();
    let cy = courtyard(f);
    assert!(!cy.is_empty(), "{reference} expected to have a courtyard");
    cy
}

// req: REQ_BRD_095
#[test]
fn req_brd_095_align_on_left_right_top_bottom_and_centre_lines() {
    let fps = vec![
        make_footprint("U1", "11111111-0000-4000-8000-000000000001", Point::mm(10.0, 20.0), mm_f64(2.0), mm_f64(1.0), true),
        make_footprint("U2", "11111111-0000-4000-8000-000000000002", Point::mm(30.0, 40.0), mm_f64(4.0), mm_f64(3.0), true),
        make_footprint("U3", "11111111-0000-4000-8000-000000000003", Point::mm(50.0, 15.0), mm_f64(1.0), mm_f64(2.0), true),
    ];
    let sel: Vec<String> = fps.iter().map(|f| f.uuid.clone()).collect();
    let (_dir, mut e) = engine_with_footprints("095a", fps);

    // Align left: extreme min.x is U1 (10 - 2 - 0.025 = 7.975 mm).
    let snap = e.snapshot().unwrap();
    let res = align_items(&snap, &sel, AlignEdge::Left, None).unwrap();
    assert_eq!(res.extent_kind, ExtentKind::Courtyard);
    e.apply(res.ops).unwrap();
    let target_left = fp_extent(&e, "U1").min.x;
    assert_eq!(fp_extent(&e, "U2").min.x, target_left);
    assert_eq!(fp_extent(&e, "U3").min.x, target_left);
    e.undo().unwrap();

    // Align right: extreme max.x is U3 (50 + 1 + 0.025 = 51.025 mm).
    let snap = e.snapshot().unwrap();
    let res = align_items(&snap, &sel, AlignEdge::Right, None).unwrap();
    assert_eq!(res.extent_kind, ExtentKind::Courtyard);
    e.apply(res.ops).unwrap();
    let target_right = fp_extent(&e, "U3").max.x;
    assert_eq!(fp_extent(&e, "U1").max.x, target_right);
    assert_eq!(fp_extent(&e, "U2").max.x, target_right);
    e.undo().unwrap();

    // Align top: extreme min.y is U3 (15 - 2 - 0.025 = 12.975 mm).
    let snap = e.snapshot().unwrap();
    let res = align_items(&snap, &sel, AlignEdge::Top, None).unwrap();
    e.apply(res.ops).unwrap();
    let target_top = fp_extent(&e, "U3").min.y;
    assert_eq!(fp_extent(&e, "U1").min.y, target_top);
    assert_eq!(fp_extent(&e, "U2").min.y, target_top);
    e.undo().unwrap();

    // Align bottom: extreme max.y is U2 (40 + 3 + 0.025 = 43.025 mm).
    let snap = e.snapshot().unwrap();
    let res = align_items(&snap, &sel, AlignEdge::Bottom, None).unwrap();
    e.apply(res.ops).unwrap();
    let target_bottom = fp_extent(&e, "U2").max.y;
    assert_eq!(fp_extent(&e, "U1").max.y, target_bottom);
    assert_eq!(fp_extent(&e, "U3").max.y, target_bottom);
    e.undo().unwrap();

    // Align centre_x: all centres match selection union centre.x.
    let snap = e.snapshot().unwrap();
    let expected_cx = (fp_extent(&e, "U1").min.x + fp_extent(&e, "U3").max.x) / 2;
    let res = align_items(&snap, &sel, AlignEdge::CentreX, None).unwrap();
    e.apply(res.ops).unwrap();
    assert_eq!(fp_extent(&e, "U1").center().x, expected_cx);
    assert_eq!(fp_extent(&e, "U2").center().x, expected_cx);
    assert_eq!(fp_extent(&e, "U3").center().x, expected_cx);
    e.undo().unwrap();

    // Align centre_y: all centres match selection union centre.y.
    let snap = e.snapshot().unwrap();
    let expected_cy = (fp_extent(&e, "U3").min.y + fp_extent(&e, "U2").max.y) / 2;
    let res = align_items(&snap, &sel, AlignEdge::CentreY, None).unwrap();
    e.apply(res.ops).unwrap();
    assert_eq!(fp_extent(&e, "U1").center().y, expected_cy);
    assert_eq!(fp_extent(&e, "U2").center().y, expected_cy);
    assert_eq!(fp_extent(&e, "U3").center().y, expected_cy);
    e.undo().unwrap();

    // Footprints without courtyards fall back to bounds and report ExtentKind::Bounds.
    let no_cy = vec![
        make_footprint("R1", "22222222-0000-4000-8000-000000000001", Point::mm(10.0, 10.0), 0, 0, false),
        make_footprint("R2", "22222222-0000-4000-8000-000000000002", Point::mm(25.0, 20.0), 0, 0, false),
    ];
    let sel_no_cy: Vec<String> = no_cy.iter().map(|f| f.uuid.clone()).collect();
    let (_dir2, mut e2) = engine_with_footprints("095b", no_cy);
    let snap2 = e2.snapshot().unwrap();
    let res2 = align_items(&snap2, &sel_no_cy, AlignEdge::Left, None).unwrap();
    assert_eq!(res2.extent_kind, ExtentKind::Bounds);
    e2.apply(res2.ops).unwrap();
    assert_eq!(e2.board().unwrap().footprint("R2").unwrap().pos.x, mm_f64(10.0));
}

// req: REQ_BRD_096
#[test]
fn req_brd_096_distribute_with_equal_centres_and_equal_gaps() {
    // Four footprints of varying sizes at uneven horizontal and vertical positions.
    let fps = vec![
        make_footprint("U1", "33333333-0000-4000-8000-000000000001", Point::mm(10.0, 10.0), mm_f64(2.0), mm_f64(1.0), true),
        make_footprint("U2", "33333333-0000-4000-8000-000000000002", Point::mm(18.0, 15.0), mm_f64(3.0), mm_f64(2.0), true),
        make_footprint("U3", "33333333-0000-4000-8000-000000000003", Point::mm(25.0, 28.0), mm_f64(1.0), mm_f64(1.5), true),
        make_footprint("U4", "33333333-0000-4000-8000-000000000004", Point::mm(70.0, 70.0), mm_f64(4.0), mm_f64(3.0), true),
    ];
    let sel: Vec<String> = fps.iter().map(|f| f.uuid.clone()).collect();
    let (_dir, mut e) = engine_with_footprints("096", fps);

    // Fewer than 3 items must fail.
    let snap = e.snapshot().unwrap();
    assert!(distribute_items(&snap, &sel[..2], DistributeAxis::Horizontal, DistributeMode::Centres).is_err());

    // Horizontal centres: U1 and U4 remain unmoved; centres are 10, 30, 50, 70 mm.
    let res = distribute_items(&snap, &sel, DistributeAxis::Horizontal, DistributeMode::Centres).unwrap();
    assert_eq!(res.extent_kind, ExtentKind::Courtyard);
    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(10.0, 10.0));
    assert_eq!(e.board().unwrap().footprint("U4").unwrap().pos, Point::mm(70.0, 70.0));
    assert_eq!(fp_extent(&e, "U2").center().x, mm_f64(30.0));
    assert_eq!(fp_extent(&e, "U3").center().x, mm_f64(50.0));
    e.undo().unwrap();

    // Horizontal gaps: U1 and U4 remain unmoved; all 3 gaps between courtyards are equal.
    let snap = e.snapshot().unwrap();
    let res = distribute_items(&snap, &sel, DistributeAxis::Horizontal, DistributeMode::Gaps).unwrap();
    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(10.0, 10.0));
    assert_eq!(e.board().unwrap().footprint("U4").unwrap().pos, Point::mm(70.0, 70.0));
    let r1 = fp_extent(&e, "U1");
    let r2 = fp_extent(&e, "U2");
    let r3 = fp_extent(&e, "U3");
    let r4 = fp_extent(&e, "U4");
    let g1 = r2.min.x - r1.max.x;
    let g2 = r3.min.x - r2.max.x;
    let g3 = r4.min.x - r3.max.x;
    assert!((g1 - g2).abs() <= 1 && (g2 - g3).abs() <= 1, "gaps: {g1}, {g2}, {g3}");
    e.undo().unwrap();

    // Vertical centres: U1 and U4 remain unmoved; centres are 10, 30, 50, 70 mm.
    let snap = e.snapshot().unwrap();
    let res = distribute_items(&snap, &sel, DistributeAxis::Vertical, DistributeMode::Centres).unwrap();
    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(10.0, 10.0));
    assert_eq!(e.board().unwrap().footprint("U4").unwrap().pos, Point::mm(70.0, 70.0));
    assert_eq!(fp_extent(&e, "U2").center().y, mm_f64(30.0));
    assert_eq!(fp_extent(&e, "U3").center().y, mm_f64(50.0));
    e.undo().unwrap();

    // Vertical gaps: U1 and U4 remain unmoved; all 3 vertical gaps between courtyards are equal.
    let snap = e.snapshot().unwrap();
    let res = distribute_items(&snap, &sel, DistributeAxis::Vertical, DistributeMode::Gaps).unwrap();
    e.apply(res.ops).unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(10.0, 10.0));
    assert_eq!(e.board().unwrap().footprint("U4").unwrap().pos, Point::mm(70.0, 70.0));
    let r1 = fp_extent(&e, "U1");
    let r2 = fp_extent(&e, "U2");
    let r3 = fp_extent(&e, "U3");
    let r4 = fp_extent(&e, "U4");
    let g1 = r2.min.y - r1.max.y;
    let g2 = r3.min.y - r2.max.y;
    let g3 = r4.min.y - r3.max.y;
    assert!((g1 - g2).abs() <= 1 && (g2 - g3).abs() <= 1, "gaps: {g1}, {g2}, {g3}");
}

// req: REQ_BRD_097
#[test]
fn req_brd_097_align_to_anchor_item_leaves_anchor_unmoved() {
    let mut u2 = make_footprint(
        "U2",
        "44444444-0000-4000-8000-000000000002",
        Point::mm(30.0, 35.0),
        mm_f64(3.0),
        mm_f64(2.0),
        true,
    );
    // Locked anchor should still be usable as an alignment reference without moving it.
    u2.locked = true;
    let u2_uuid = u2.uuid.clone();

    let fps = vec![
        make_footprint("U1", "44444444-0000-4000-8000-000000000001", Point::mm(10.0, 15.0), mm_f64(2.0), mm_f64(1.0), true),
        u2,
        make_footprint("U3", "44444444-0000-4000-8000-000000000003", Point::mm(60.0, 50.0), mm_f64(4.0), mm_f64(3.0), true),
    ];
    let sel: Vec<String> = fps.iter().map(|f| f.uuid.clone()).collect();
    let (_dir, mut e) = engine_with_footprints("097", fps);

    let anchor_before = fp_extent(&e, "U2");
    let anchor_pos_before = e.board().unwrap().footprint("U2").unwrap().pos;

    let snap = e.snapshot().unwrap();
    let res = align_items(&snap, &sel, AlignEdge::Left, Some(&u2_uuid)).unwrap();
    e.apply(res.ops).unwrap();

    // Anchor U2 is completely unmoved, and U1/U3 align to U2's left courtyard edge (not U1's).
    assert_eq!(e.board().unwrap().footprint("U2").unwrap().pos, anchor_pos_before);
    assert_eq!(fp_extent(&e, "U2"), anchor_before);
    assert_eq!(fp_extent(&e, "U1").min.x, anchor_before.min.x);
    assert_eq!(fp_extent(&e, "U3").min.x, anchor_before.min.x);
}

// req: REQ_BRD_101
#[test]
fn req_brd_101_origins_snapped_to_placement_grid_in_one_command() {
    let fps = vec![
        make_footprint("U1", "55555555-0000-4000-8000-000000000001", Point::mm(1.2, 2.7), mm_f64(1.0), mm_f64(1.0), true),
        make_footprint("U2", "55555555-0000-4000-8000-000000000002", Point::mm(6.4, 8.1), mm_f64(1.0), mm_f64(1.0), true),
        make_footprint("U3", "55555555-0000-4000-8000-000000000003", Point::mm(11.9, 14.3), mm_f64(1.0), mm_f64(1.0), true),
    ];
    let sel: Vec<String> = fps.iter().map(|f| f.uuid.clone()).collect();
    let (_dir, mut e) = engine_with_footprints("101", fps);

    // Configure a 2.5 mm placement (Components) grid override with origin (0.5 mm, 0.5 mm),
    // distinct from the default 1 mm active grid.
    let mut grids = e.board().unwrap().grids.clone();
    grids
        .add(Grid {
            name: "placement-2.5mm".into(),
            spacing_x: mm_f64(2.5),
            spacing_y: mm_f64(2.5),
            origin: Point::mm(0.5, 0.5),
            kind: GridKind::Cartesian,
        })
        .unwrap();
    grids
        .set_override(GridObjectType::Components, Some("placement-2.5mm"))
        .unwrap();
    e.apply(vec![Op::SetBoardPart(BoardPart::Grids(grids))]).unwrap();

    let snap = e.snapshot().unwrap();
    let ops = align_to_grid(&snap, &sel).unwrap();
    assert_eq!(ops.len(), 3);
    e.apply(ops).unwrap();

    // Expected grid points: origin 0.5 + k * 2.5 => 0.5, 3.0, 5.5, 8.0, 10.5, 13.0, 15.5
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(0.5, 3.0));
    assert_eq!(e.board().unwrap().footprint("U2").unwrap().pos, Point::mm(5.5, 8.0));
    assert_eq!(e.board().unwrap().footprint("U3").unwrap().pos, Point::mm(13.0, 15.5));
    // Pad moved with the footprint origin.
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pads[0].pos, Point::mm(0.5, 3.0));

    // One undo restores all three components.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().footprint("U1").unwrap().pos, Point::mm(1.2, 2.7));
    assert_eq!(e.board().unwrap().footprint("U2").unwrap().pos, Point::mm(6.4, 8.1));
    assert_eq!(e.board().unwrap().footprint("U3").unwrap().pos, Point::mm(11.9, 14.3));
}
