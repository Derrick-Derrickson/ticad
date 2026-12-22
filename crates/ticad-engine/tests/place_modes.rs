//! Acceptance and unit tests for push and avoid placement modes (T2.446, REQ_BRD_102,
//! REQ_BRD_103, ARCH_PLACE_001).

use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::{new_uuid, Op, Snapshot};
use ticad_engine::place_modes::{courtyard_hits, resolve_move, PlaceMode};
use ticad_engine::{courtyard_overlaps, Engine};
use ticad_geom::ItemIndex;
use ticad_model::board::{
    Board, Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers,
};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_place_modes_{}_{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_footprint(reference: &str, x_mm: f64, y_mm: f64, half_w_mm: f64, half_h_mm: f64, locked: bool) -> Footprint {
    let origin = Point::mm(x_mm, y_mm);
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::RoundRect { rratio: 0.25 },
        pos: origin,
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
        uuid: new_uuid(),
    };
    let cy = Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: origin + Point::mm(-half_w_mm, -half_h_mm),
            b: origin + Point::mm(half_w_mm, half_h_mm),
        }),
        layer: LayerId::F_CRTYD,
        width: mm_f64(0.05),
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    };
    let style = FieldStyle::default();
    Footprint {
        lib_id: "Test:FP".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos: origin,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked,
        pads: vec![pad],
        graphics: vec![cy],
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
                position: Point::mm(0.0, -2.0),
                size: (1_000_000, 1_000_000),
                style: style.clone(),
                visible: true,
            },
            Field {
                name: "Value".into(),
                text: "10k".into(),
                layer: LayerId::F_FAB,
                position: Point::mm(0.0, 2.0),
                size: (1_000_000, 1_000_000),
                style,
                visible: false,
            },
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: new_uuid(),
    }
}

fn setup_board(tag: &str, fps: Vec<Footprint>) -> (TmpDir, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    let ops = fps.into_iter().map(|fp| Op::Add(Item::Footprint(fp))).collect();
    e.apply(ops).unwrap();
    (dir, e)
}

fn fp_pos(b: &Board, reference: &str) -> Point {
    b.footprint(reference).unwrap().pos
}

// req: REQ_BRD_102
#[test]
fn req_brd_102_push_moves_unlocked_neighbours_aside_and_leaves_locked_ones() {
    // U1 at (10, 10), U2 (unlocked) at (15, 10), U3 (locked) at (10, 15).
    // Each has a 4x4 mm courtyard (half-extents 2.0 mm, plus 0.025 mm half-stroke).
    let (_dir, mut e) = setup_board(
        "push_locked",
        vec![
            make_footprint("U1", 10.0, 10.0, 2.0, 2.0, false),
            make_footprint("U2", 15.0, 10.0, 2.0, 2.0, false),
            make_footprint("U3", 10.0, 15.0, 2.0, 2.0, true),
        ],
    );

    // 1) Push U1 right to (13, 10): U2 is unlocked and gets pushed aside (+X).
    let snap = e.snapshot().unwrap();
    let u1_uuid = snap.board.footprint("U1").unwrap().uuid.clone();
    let ops = resolve_move(&snap, &u1_uuid, Point::mm(13.0, 10.0), PlaceMode::Push).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(fp_pos(b, "U1"), Point::mm(13.0, 10.0));
    assert!(
        fp_pos(b, "U2").x > mm_f64(17.0),
        "unlocked U2 should be pushed past 17 mm, got {:?}",
        fp_pos(b, "U2")
    );
    assert_eq!(fp_pos(b, "U3"), Point::mm(10.0, 15.0), "locked U3 must not move");
    assert!(courtyard_overlaps(b).is_empty(), "overlaps: {:?}", courtyard_overlaps(b));

    // 2) Push U1 up toward locked U3 at (10, 15): U3 must stay put and U1 must stop clear of U3.
    let snap2 = e.snapshot().unwrap();
    let ops2 = resolve_move(&snap2, &u1_uuid, Point::mm(10.0, 14.0), PlaceMode::Push).unwrap();
    e.apply(ops2).unwrap();

    let b2 = e.board().unwrap();
    assert_eq!(fp_pos(b2, "U3"), Point::mm(10.0, 15.0), "locked U3 must never move");
    assert!(
        fp_pos(b2, "U1").y < mm_f64(11.0),
        "U1 should stop clear of locked U3, got {:?}",
        fp_pos(b2, "U1")
    );
    assert!(courtyard_overlaps(b2).is_empty(), "overlaps: {:?}", courtyard_overlaps(b2));
}

// req: REQ_BRD_103
#[test]
fn req_brd_103_avoid_stops_at_nearest_position_meeting_clearance() {
    // U1 at (10, 10), U2 at (20, 10), each 4x4 mm courtyard (half-extents 2.0 mm + 0.025 mm stroke).
    // Moving U1 toward (19, 10) in avoid mode must leave U2 unmoved and stop U1 just clear of U2.
    let (_dir, mut e) = setup_board(
        "avoid_nearest",
        vec![
            make_footprint("U1", 10.0, 10.0, 2.0, 2.0, false),
            make_footprint("U2", 20.0, 10.0, 2.0, 2.0, false),
        ],
    );

    let snap = e.snapshot().unwrap();
    let u1_uuid = snap.board.footprint("U1").unwrap().uuid.clone();
    let ops = resolve_move(&snap, &u1_uuid, Point::mm(19.0, 10.0), PlaceMode::Avoid).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(fp_pos(b, "U2"), Point::mm(20.0, 10.0), "avoid must not move U2");
    let u1_pos = fp_pos(b, "U1");
    // U2 left courtyard edge is 20 - 2.025 = 17.975 mm; U1 half-width is 2.025 mm -> U1 centre <= 15.95 mm.
    assert!(
        u1_pos.x <= mm_f64(15.95) && u1_pos.x >= mm_f64(15.90),
        "U1 should stop just clear of U2 (~15.95 mm), got {:?}",
        u1_pos
    );
    assert_eq!(u1_pos.y, mm_f64(10.0));
    assert!(courtyard_overlaps(b).is_empty(), "overlaps: {:?}", courtyard_overlaps(b));
}

#[test]
fn both_modes_end_with_0_courtyard_overlaps() {
    for mode in [PlaceMode::Push, PlaceMode::Avoid] {
        let (_dir, mut e) = setup_board(
            &format!("zero_overlaps_{mode:?}"),
            vec![
                make_footprint("U1", 10.0, 10.0, 2.0, 2.0, false),
                make_footprint("U2", 15.0, 10.0, 2.0, 2.0, false),
                make_footprint("U3", 20.0, 10.0, 2.0, 2.0, false),
                make_footprint("U4", 15.0, 15.0, 2.0, 2.0, false),
            ],
        );
        let snap = e.snapshot().unwrap();
        let u1_uuid = snap.board.footprint("U1").unwrap().uuid.clone();
        let ops = resolve_move(&snap, &u1_uuid, Point::mm(14.5, 10.5), mode).unwrap();
        e.apply(ops).unwrap();

        let b = e.board().unwrap();
        assert!(
            courtyard_overlaps(b).is_empty(),
            "mode {mode:?} left overlaps: {:?}",
            courtyard_overlaps(b)
        );
    }
}

#[test]
fn resolver_bounded_on_reference_scale_board() {
    // 600-component grid (30 x 20, 8 mm pitch, 4x4 mm courtyards).
    let mut fps = Vec::with_capacity(600);
    for row in 0..20 {
        for col in 0..30 {
            let idx = row * 30 + col;
            let x = 10.0 + col as f64 * 8.0;
            let y = 10.0 + row as f64 * 8.0;
            fps.push(make_footprint(&format!("U{idx}"), x, y, 2.0, 2.0, false));
        }
    }
    let (_dir, e) = setup_board("scale_board", fps);
    let board = Arc::new(e.board().unwrap().clone());
    let index = Arc::new(ItemIndex::build(&board));
    let snap = Snapshot::new(1, Arc::clone(&board))
        .with_part(1, Part::Stage(ticad_engine::pipeline::index::KEY, index.clone()));

    let u0_uuid = board.footprint("U0").unwrap().uuid.clone();
    // Bounded spatial query returns only local neighbours (at most a handful, not 600).
    let hits = courtyard_hits(&board, &index, board.footprint("U0").unwrap(), Point::mm(6.0, 0.0));
    assert!(hits.len() <= 4, "expected bounded local hits, got {}", hits.len());

    // Both modes complete quickly and deterministically on the 600-component board.
    let ops_push_a = resolve_move(&snap, &u0_uuid, Point::mm(16.0, 10.0), PlaceMode::Push).unwrap();
    let ops_push_b = resolve_move(&snap, &u0_uuid, Point::mm(16.0, 10.0), PlaceMode::Push).unwrap();
    assert_eq!(ops_push_a.len(), ops_push_b.len());

    let ops_avoid_a = resolve_move(&snap, &u0_uuid, Point::mm(16.0, 10.0), PlaceMode::Avoid).unwrap();
    let ops_avoid_b = resolve_move(&snap, &u0_uuid, Point::mm(16.0, 10.0), PlaceMode::Avoid).unwrap();
    assert_eq!(ops_avoid_a.len(), ops_avoid_b.len());
}
