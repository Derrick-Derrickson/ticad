//! Acceptance tests for `place.rooms.generate` (T3.027, REQ_BRD_143, ARCH_MODEL_004, ARCH_PLACE_002).

use std::path::PathBuf;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::place_auto::rooms::{generate_rooms, GenerateRoomsOptions, RoomGroupBy};
use ticad_engine::{courtyard, Engine};
use ticad_model::area::{within, RoomBinding};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Pad, PadKind, PadShape, Shape, UnusedLayers};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Nm, Point, Rect};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_req_rooms_gen_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

#[allow(clippy::too_many_arguments)]
fn make_footprint(
    reference: &str,
    uuid: &str,
    sheet_path: &str,
    classes: Vec<String>,
    pos: Point,
    half_w: Nm,
    half_h: Nm,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (mm_f64(0.8), mm_f64(0.8)),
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
    let a = Point::new(pos.x - half_w, pos.y - half_h);
    let b = Point::new(pos.x + half_w, pos.y + half_h);
    let graphics = vec![Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a, b }),
        width: 50_000,
        filled: false,
        layer: LayerId::F_CRTYD,
        net: NetId::NONE,
        uuid: format!("{uuid}-crtyd"),
    }];
    Footprint {
        lib_id: "R:R_0603".into(),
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
                size: (mm_f64(1.0), mm_f64(1.0)),
                style: FieldStyle::default(),
                visible: true,
            },
            Field {
                name: "Value".into(),
                text: "10k".into(),
                layer: LayerId::F_FAB,
                position: Point::ZERO,
                size: (mm_f64(1.0), mm_f64(1.0)),
                style: FieldStyle::default(),
                visible: true,
            },
        ],
        component_class: classes,
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: sheet_path.into(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

fn add_board_outline(e: &mut Engine, min_x: Nm, min_y: Nm, max_x: Nm, max_y: Nm) {
    let rect = Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(min_x, min_y),
            b: Point::new(max_x, max_y),
        }),
        width: mm_f64(0.1),
        filled: false,
        layer: LayerId::EDGE_CUTS,
        net: NetId::NONE,
        uuid: "board-outline-rect".into(),
    };
    e.apply(vec![Op::Add(Item::Graphic(rect))]).unwrap();
}

fn outline_bbox(outline: &[Vec<Point>]) -> Rect {
    let mut r = Rect::EMPTY;
    for ring in outline {
        for &p in ring {
            r.add_point(p);
        }
    }
    r
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_one_room_per_sheet_bound_to_components() {
    let (_dir, mut e) = new_engine("one_room_per_sheet");
    add_board_outline(&mut e, 0, 0, mm_f64(100.0), mm_f64(80.0));

    let fps = vec![
        make_footprint("R1", "fp-r1", "/Ch1/", vec![], Point::new(mm_f64(10.0), mm_f64(10.0)), mm_f64(2.0), mm_f64(1.0)),
        make_footprint("R2", "fp-r2", "/Ch1/", vec![], Point::new(mm_f64(20.0), mm_f64(15.0)), mm_f64(2.0), mm_f64(1.0)),
        make_footprint("R3", "fp-r3", "/Ch2/", vec![], Point::new(mm_f64(50.0), mm_f64(40.0)), mm_f64(2.0), mm_f64(1.0)),
        make_footprint("R4", "fp-r4", "", vec![], Point::new(mm_f64(70.0), mm_f64(60.0)), mm_f64(2.0), mm_f64(1.0)),
    ];
    e.apply(fps.into_iter().map(|f| Op::Add(Item::Footprint(f))).collect()).unwrap();

    let snap = e.snapshot().unwrap();
    let out = generate_rooms(
        &snap,
        GenerateRoomsOptions {
            by: RoomGroupBy::Sheet,
            margin: mm_f64(1.0),
        },
    )
    .unwrap();
    assert!(!out.ops.is_empty());
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    let rooms: Vec<_> = b.areas().into_iter().filter(|a| a.room.is_some()).collect();
    assert_eq!(rooms.len(), 2, "expected one room per non-empty sheet path");

    let ch1 = rooms
        .iter()
        .find(|r| r.room == Some(RoomBinding::Sheet("/Ch1/".into())))
        .expect("room for /Ch1/");
    let mut ch1_comps = ch1.components(b);
    ch1_comps.sort();
    assert_eq!(ch1_comps, vec!["fp-r1", "fp-r2"]);

    let ch2 = rooms
        .iter()
        .find(|r| r.room == Some(RoomBinding::Sheet("/Ch2/".into())))
        .expect("room for /Ch2/");
    assert_eq!(ch2.components(b), vec!["fp-r3"]);
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_room_sized_to_contents() {
    let (_dir, mut e) = new_engine("sized_to_contents");
    add_board_outline(&mut e, 0, 0, mm_f64(100.0), mm_f64(80.0));

    let fp1 = make_footprint(
        "U1",
        "fp-u1",
        "/Analog/",
        vec!["Analog".into()],
        Point::new(mm_f64(20.0), mm_f64(20.0)),
        mm_f64(3.0),
        mm_f64(2.0),
    );
    let fp2 = make_footprint(
        "U2",
        "fp-u2",
        "/Analog/",
        vec!["Analog".into()],
        Point::new(mm_f64(35.0), mm_f64(28.0)),
        mm_f64(4.0),
        mm_f64(3.0),
    );
    let expected_cy = courtyard(&fp1).union(&courtyard(&fp2));
    let margin = mm_f64(2.5);
    let expected_box = expected_cy.inflate(margin);

    e.apply(vec![
        Op::Add(Item::Footprint(fp1)),
        Op::Add(Item::Footprint(fp2)),
    ])
    .unwrap();

    let snap = e.snapshot().unwrap();
    let out = generate_rooms(
        &snap,
        GenerateRoomsOptions {
            by: RoomGroupBy::Class,
            margin,
        },
    )
    .unwrap();
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    let rooms: Vec<_> = b.areas().into_iter().filter(|a| a.room.is_some()).collect();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].room, Some(RoomBinding::Class("Analog".into())));
    assert_eq!(outline_bbox(&rooms[0].outline), expected_box);
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_rerun_updates_rooms_not_duplicates() {
    let (_dir, mut e) = new_engine("rerun_updates");
    add_board_outline(&mut e, 0, 0, mm_f64(120.0), mm_f64(100.0));

    // Add a hand-made room bound to /Ch1/ before generating rooms.
    let hand_reply = e.add_area(
        &["F.Cu".into()],
        Some(ticad_engine::structure::Outline::Rect {
            x0: 2.0,
            y0: 2.0,
            x1: 8.0,
            y1: 8.0,
            r: 0.0,
        }),
        &ticad_engine::structure::ZoneSettings {
            name: Some("ManualCh1".into()),
            allow_tracks: Some(true),
            allow_vias: Some(true),
            allow_pads: Some(true),
            allow_pour: Some(true),
            allow_footprints: Some(true),
            ..Default::default()
        },
        &ticad_engine::structure::AreaMark {
            room: Some(RoomBinding::Sheet("/Ch1/".into())),
            ..Default::default()
        },
    );
    assert!(hand_reply.is_ok(), "hand room failed: {hand_reply:?}");
    let manual_uuid = e
        .board()
        .unwrap()
        .areas()
        .into_iter()
        .find(|a| a.name == "ManualCh1")
        .unwrap()
        .uuid;
    let manual_outline_before = e
        .board()
        .unwrap()
        .areas()
        .into_iter()
        .find(|a| a.uuid == manual_uuid)
        .unwrap()
        .outline;

    let fp1 = make_footprint(
        "R1",
        "fp-r1",
        "/Ch1/",
        vec![],
        Point::new(mm_f64(20.0), mm_f64(20.0)),
        mm_f64(2.0),
        mm_f64(1.0),
    );
    e.apply(vec![Op::Add(Item::Footprint(fp1))]).unwrap();

    // First run.
    let snap1 = e.snapshot().unwrap();
    let out1 = generate_rooms(
        &snap1,
        GenerateRoomsOptions {
            by: RoomGroupBy::Sheet,
            margin: mm_f64(1.0),
        },
    )
    .unwrap();
    e.apply(out1.ops).unwrap();
    assert_eq!(e.board().unwrap().rooms.len(), 2, "manual + 1 generated");

    // Move R1 and rerun with a larger margin.
    e.apply(vec![Op::PlaceFootprint {
        reference: "R1".into(),
        pos: Point::new(mm_f64(40.0), mm_f64(45.0)),
        angle: 0.0,
    }])
    .unwrap();

    let snap2 = e.snapshot().unwrap();
    let out2 = generate_rooms(
        &snap2,
        GenerateRoomsOptions {
            by: RoomGroupBy::Sheet,
            margin: mm_f64(3.0),
        },
    )
    .unwrap();
    assert_eq!(out2.created.len(), 0);
    assert_eq!(out2.updated.len(), 1);
    e.apply(out2.ops).unwrap();

    let b = e.board().unwrap();
    assert_eq!(b.rooms.len(), 2, "rerun must update, not duplicate");

    let manual_after = b.areas().into_iter().find(|a| a.uuid == manual_uuid).unwrap();
    assert_eq!(manual_after.outline, manual_outline_before, "hand-made room must not be altered");

    let gen_room = b
        .areas()
        .into_iter()
        .find(|a| a.uuid != manual_uuid && a.room == Some(RoomBinding::Sheet("/Ch1/".into())))
        .unwrap();
    let fp_moved = b.footprint("R1").unwrap();
    let expected = courtyard(fp_moved).inflate(mm_f64(3.0));
    assert_eq!(outline_bbox(&gen_room.outline), expected);
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_unplaced_components_room_beside_board() {
    let (_dir, mut e) = new_engine("unplaced_beside_board");
    add_board_outline(&mut e, 0, 0, mm_f64(80.0), mm_f64(60.0));

    let fp1 = make_footprint(
        "C1",
        "fp-c1",
        "/Power/",
        vec![],
        Point::new(mm_f64(10.0), mm_f64(10.0)),
        mm_f64(3.0),
        mm_f64(2.0),
    );
    let fp2 = make_footprint(
        "C2",
        "fp-c2",
        "/Power/",
        vec![],
        Point::new(mm_f64(10.0), mm_f64(10.0)),
        mm_f64(4.0),
        mm_f64(3.0),
    );
    let mut never_moved = e.board().unwrap().never_moved.clone();
    never_moved.insert("fp-c1".into());
    never_moved.insert("fp-c2".into());
    e.apply(vec![
        Op::Add(Item::Footprint(fp1)),
        Op::Add(Item::Footprint(fp2)),
        Op::SetBoardPart(BoardPart::NeverMoved(never_moved)),
    ])
    .unwrap();

    let snap = e.snapshot().unwrap();
    let out = generate_rooms(
        &snap,
        GenerateRoomsOptions {
            by: RoomGroupBy::Sheet,
            margin: mm_f64(2.0),
        },
    )
    .unwrap();
    e.apply(out.ops).unwrap();

    let b = e.board().unwrap();
    let room = b
        .areas()
        .into_iter()
        .find(|a| a.room == Some(RoomBinding::Sheet("/Power/".into())))
        .expect("room for /Power/");
    let rbox = outline_bbox(&room.outline);
    assert!(
        rbox.min.x > mm_f64(80.0),
        "unplaced room should be placed beside the board (got min.x={})",
        rbox.min.x
    );
    // Room must be at least large enough to contain the packed footprints + margin.
    assert!(rbox.max.x - rbox.min.x >= mm_f64(8.0) + mm_f64(4.0));
    assert!(rbox.max.y - rbox.min.y >= mm_f64(6.0) + mm_f64(4.0));
    // Verify it is not inside the board outline.
    assert!(!within(
        &[vec![
            Point::new(0, 0),
            Point::new(mm_f64(80.0), 0),
            Point::new(mm_f64(80.0), mm_f64(60.0)),
            Point::new(0, mm_f64(60.0)),
        ]],
        &[rbox.min, rbox.max],
    ));
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_rooms_rerun_leaves_mechanically_owned_outline() {
    let (_dir, mut e) = new_engine("owned_room");
    let fp = |r: &str, uuid: &str, sheet: &str, x: f64| {
        let at = Point::new(mm_f64(x), mm_f64(10.0));
        Op::Add(Item::Footprint(make_footprint(r, uuid, sheet, vec![], at, mm_f64(2.0), mm_f64(1.0))))
    };
    e.apply(vec![fp("R1", "fp-r1", "/Ch1/", 10.0), fp("R2", "fp-r2", "/Ch2/", 40.0)]).unwrap();
    let options = GenerateRoomsOptions { by: RoomGroupBy::Sheet, margin: mm_f64(1.0) };
    let out = generate_rooms(&e.snapshot().unwrap(), options.clone()).unwrap();
    e.apply(out.ops).unwrap();

    let room = |e: &Engine, name: &str| e.board().unwrap().zones.iter().find(|z| z.name == name).unwrap().clone();
    let owned = room(&e, "/Ch1/");
    let other = room(&e, "/Ch2/");
    let item = ticad_core::ops::ItemRef::new(ticad_model::item::ItemKind::Zone, owned.uuid.clone());
    let flag = ticad_core::mech_owner::set_owned_op(e.board().unwrap(), &[item], true).unwrap().unwrap();
    // A part added to each sheet makes both rooms want a larger outline.
    e.apply(vec![flag, fp("R3", "fp-r3", "/Ch1/", 20.0), fp("R4", "fp-r4", "/Ch2/", 50.0)]).unwrap();

    let out = generate_rooms(&e.snapshot().unwrap(), options.clone()).unwrap();
    assert!(out.describe().contains("mechanically owned and left: zone"), "{}", out.describe());
    e.apply(out.ops).unwrap();
    assert_eq!(room(&e, "/Ch1/").outline, owned.outline);
    assert_ne!(room(&e, "/Ch2/").outline, other.outline);
}
