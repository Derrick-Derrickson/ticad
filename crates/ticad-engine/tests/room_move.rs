//! Acceptance and unit tests for moving a room with its contents (T2.444, REQ_BRD_141).

use std::path::PathBuf;
use ticad_core::{with_uuid_sequence, Op};
use ticad_engine::room_move::move_room;
use ticad_engine::structure::{AreaMark, ZoneSettings};
use ticad_engine::transform::{move_items, MoveTarget};
use ticad_engine::{Engine, Outline};
use ticad_model::area::RoomBinding;
use ticad_model::board::{
    NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::integrity::check_integrity;
use ticad_model::item::Item;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_room_move_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TmpDir, PathBuf, Engine) {
    let dir = TmpDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let e = with_uuid_sequence((0x7432_3434_3400_0001, 0), || {
        let mut e = Engine::new();
        e.new_board(&path, 2, &[], None).unwrap();
        e
    });
    (dir, path, e)
}

fn smd_pad(number: &str, pos: Point) -> Pad {
    let mut layers = LayerSet::EMPTY;
    layers.insert(LayerId::F_CU);
    layers.insert(LayerId::F_MASK);
    layers.insert(LayerId::F_PASTE);
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        size: (mm_f64(1.0), mm_f64(1.2)),
        angle: 0.0,
        drill: None,
        layers,
        net: NetId::NONE,
        uuid: ticad_core::new_uuid(),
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
    }
}

fn add_footprint(
    e: &mut Engine,
    reference: &str,
    pos: Point,
    class: Option<&str>,
) -> String {
    with_uuid_sequence((0x7432_3434_3400_0010, pos.x as u64), || {
        let uuid = ticad_core::new_uuid();
        let fp = Footprint {
            reference: reference.into(),
            value: "10k".into(),
            lib_id: "Device:R_0805".into(),
            layer: LayerId::F_CU,
            pos,
            angle: 0.0,
            locked: false,
            attrs: Attrs {
                mount: MountType::Smd,
                ..Default::default()
            },
            pads: vec![
                smd_pad("1", pos + Point::mm(-1.0, 0.0)),
                smd_pad("2", pos + Point::mm(1.0, 0.0)),
            ],
            graphics: Vec::new(),
            fields: Vec::new(),
            uuid: uuid.clone(),
            zones: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            component_class: class.map(|c| vec![c.to_string()]).unwrap_or_default(),
            overrides: FootprintOverrides::default(),
            heights: Heights::default(),
            embed_orientation: None,
            sheet_path: String::new(),
            symbol_path: String::new(),
        };
        e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
        uuid
    })
}

fn add_track(e: &mut Engine, a: Point, b: Point, layer: LayerId) -> String {
    let uuid = ticad_core::new_uuid();
    let tr = Track {
        uuid: uuid.clone(),
        layer,
        width: mm_f64(0.25),
        net: NetId::NONE,
        locked: false,
        geom: TrackGeom::Segment { a, b },
    };
    e.apply(vec![Op::Add(Item::Track(tr))]).unwrap();
    uuid
}

fn add_via(e: &mut Engine, pos: Point) -> String {
    let uuid = ticad_core::new_uuid();
    let via = Via {
        pos,
        size: mm_f64(0.6),
        drill: mm_f64(0.3),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        uuid: uuid.clone(),
        locked: false,
        padstack: Padstack::default(),
        unused: UnusedLayers::default(),
        drill_info: Default::default(),
    };
    e.apply(vec![Op::Add(Item::Via(via))]).unwrap();
    uuid
}

fn add_class_room(
    e: &mut Engine,
    name: &str,
    class: &str,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> String {
    let z = ZoneSettings {
        name: Some(name.into()),
        allow_tracks: Some(true),
        allow_vias: Some(true),
        allow_pads: Some(true),
        allow_pour: Some(true),
        allow_footprints: Some(true),
        ..Default::default()
    };
    let mark = AreaMark {
        room: Some(RoomBinding::Class(class.into())),
        ..Default::default()
    };
    let outline = Outline::Rect { x0, y0, x1, y1, r: 0.0 };
    e.add_area(&["F.Cu".into()], Some(outline), &z, &mark).unwrap();
    e.board()
        .unwrap()
        .zones
        .iter()
        .find(|z| z.name == name)
        .unwrap()
        .uuid
        .clone()
}

// req: REQ_BRD_141
#[test]
fn req_brd_141_room_move_takes_its_components_with_it() {
    let (_dir, _path, mut e) = new_engine("takes_components");
    let room_uuid = add_class_room(&mut e, "Analog", "AnalogClass", 10.0, 10.0, 30.0, 30.0);

    // Bound component inside the room, and bound component outside the room (binding, not geometry).
    let u1_uuid = add_footprint(&mut e, "U1", Point::mm(15.0, 15.0), Some("AnalogClass"));
    let u2_uuid = add_footprint(&mut e, "U2", Point::mm(45.0, 15.0), Some("AnalogClass"));
    // Unbound component geometrically inside the room: must NOT move.
    let r1_uuid = add_footprint(&mut e, "R1", Point::mm(20.0, 20.0), Some("DigitalClass"));

    // Track and via wholly inside the room: must move.
    let tr_in = add_track(&mut e, Point::mm(12.0, 12.0), Point::mm(25.0, 25.0), LayerId::F_CU);
    let via_in = add_via(&mut e, Point::mm(18.0, 18.0));

    let delta = Point::mm(10.0, 5.0);
    let snap = e.snapshot().unwrap();
    let outcome = move_room(&snap, "Analog", delta).unwrap();
    assert_eq!(outcome.moved_components, 2);
    assert_eq!(outcome.moved_tracks, 1);
    assert_eq!(outcome.moved_vias, 1);
    assert!(outcome.partly_outside.is_empty());

    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    assert!(check_integrity(b).is_empty());

    // Room outline moved by (10, 5).
    let z = b.zones.iter().find(|z| z.uuid == room_uuid).unwrap();
    assert_eq!(z.outline[0][0], Point::mm(20.0, 15.0));

    // Both bound components moved by (10, 5); unbound R1 stayed put.
    assert_eq!(b.footprints[b.footprints.by_uuid(&u1_uuid).unwrap()].pos, Point::mm(25.0, 20.0));
    assert_eq!(b.footprints[b.footprints.by_uuid(&u2_uuid).unwrap()].pos, Point::mm(55.0, 20.0));
    assert_eq!(b.footprints[b.footprints.by_uuid(&r1_uuid).unwrap()].pos, Point::mm(20.0, 20.0));

    // Wholly inside track and via moved by (10, 5).
    let tr = &b.tracks[b.tracks.by_uuid(&tr_in).unwrap()];
    assert_eq!(
        tr.geom,
        TrackGeom::Segment { a: Point::mm(22.0, 17.0), b: Point::mm(35.0, 30.0) }
    );
    assert_eq!(b.vias[b.vias.by_uuid(&via_in).unwrap()].pos, Point::mm(28.0, 23.0));

    // Also verify `edit.move` of the room UUID does the same in one commit.
    let snap2 = e.snapshot().unwrap();
    let ops = move_items(&snap2, std::slice::from_ref(&room_uuid), MoveTarget::Relative(Point::mm(-10.0, -5.0))).unwrap();
    e.apply(ops).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.footprints[b.footprints.by_uuid(&u1_uuid).unwrap()].pos, Point::mm(15.0, 15.0));
    assert_eq!(b.footprints[b.footprints.by_uuid(&u2_uuid).unwrap()].pos, Point::mm(45.0, 15.0));
    assert_eq!(b.footprints[b.footprints.by_uuid(&r1_uuid).unwrap()].pos, Point::mm(20.0, 20.0));
    assert_eq!(b.vias[b.vias.by_uuid(&via_in).unwrap()].pos, Point::mm(18.0, 18.0));
}

#[test]
fn items_partly_outside_stay_and_are_reported() {
    let (_dir, _path, mut e) = new_engine("partly_outside");
    add_class_room(&mut e, "RF", "RFClass", 10.0, 10.0, 30.0, 30.0);

    // Track wholly inside -> moves.
    let tr_in = add_track(&mut e, Point::mm(12.0, 12.0), Point::mm(20.0, 20.0), LayerId::F_CU);
    // Track straddling the boundary (one end inside, one end outside) -> stays & reported.
    let tr_straddle = add_track(&mut e, Point::mm(25.0, 20.0), Point::mm(35.0, 20.0), LayerId::F_CU);
    // Track wholly outside -> stays & NOT reported.
    let tr_out = add_track(&mut e, Point::mm(50.0, 50.0), Point::mm(60.0, 50.0), LayerId::F_CU);

    // Via straddling the boundary (centre on edge at 30.0, 15.0) -> stays & reported.
    let via_straddle = add_via(&mut e, Point::mm(30.0, 15.0));

    let snap = e.snapshot().unwrap();
    let outcome = move_room(&snap, "RF", Point::mm(5.0, 0.0)).unwrap();
    assert_eq!(outcome.moved_tracks, 1);
    assert_eq!(outcome.moved_vias, 0);
    assert!(outcome.partly_outside.contains(&tr_straddle), "straddling track should be reported");
    assert!(outcome.partly_outside.contains(&via_straddle), "straddling via should be reported");
    assert!(!outcome.partly_outside.contains(&tr_out), "wholly outside track should not be reported");
    let desc = outcome.describe();
    assert!(desc.contains("partly outside"), "describe should mention partly outside: {desc}");

    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    assert_eq!(
        b.tracks[b.tracks.by_uuid(&tr_in).unwrap()].geom,
        TrackGeom::Segment { a: Point::mm(17.0, 12.0), b: Point::mm(25.0, 20.0) }
    );
    assert_eq!(
        b.tracks[b.tracks.by_uuid(&tr_straddle).unwrap()].geom,
        TrackGeom::Segment { a: Point::mm(25.0, 20.0), b: Point::mm(35.0, 20.0) }
    );
    assert_eq!(
        b.tracks[b.tracks.by_uuid(&tr_out).unwrap()].geom,
        TrackGeom::Segment { a: Point::mm(50.0, 50.0), b: Point::mm(60.0, 50.0) }
    );
    assert_eq!(b.vias[b.vias.by_uuid(&via_straddle).unwrap()].pos, Point::mm(30.0, 15.0));
}

#[test]
fn undo_restores_all() {
    let (_dir, path, mut e) = new_engine("undo");
    add_class_room(&mut e, "Power", "PowerClass", 10.0, 10.0, 30.0, 30.0);
    add_footprint(&mut e, "U1", Point::mm(15.0, 15.0), Some("PowerClass"));
    add_track(&mut e, Point::mm(12.0, 12.0), Point::mm(25.0, 25.0), LayerId::F_CU);
    add_via(&mut e, Point::mm(18.0, 18.0));

    e.save(None).unwrap();
    let before = std::fs::read(&path).unwrap();

    let snap = e.snapshot().unwrap();
    let outcome = move_room(&snap, "Power", Point::mm(8.0, -4.0)).unwrap();
    e.apply(outcome.ops).unwrap();
    e.save(None).unwrap();
    assert_ne!(std::fs::read(&path).unwrap(), before);

    e.undo().unwrap();
    e.save(None).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_room_move_leaves_mechanically_owned_contents() {
    let (_dir, _path, mut e) = new_engine("owned");
    add_class_room(&mut e, "Power", "PowerClass", 10.0, 10.0, 30.0, 30.0);
    let fixed = add_footprint(&mut e, "J1", Point::mm(15.0, 15.0), Some("PowerClass"));
    add_footprint(&mut e, "U1", Point::mm(20.0, 20.0), Some("PowerClass"));
    let item = ticad_core::ops::ItemRef::new(ticad_model::item::ItemKind::Footprint, &fixed);
    let op = ticad_core::mech_owner::set_owned_op(e.board().unwrap(), &[item], true).unwrap().unwrap();
    e.apply(vec![op]).unwrap();

    let outcome = move_room(&e.snapshot().unwrap(), "Power", Point::mm(5.0, 0.0)).unwrap();
    assert_eq!(outcome.moved_components, 1);
    assert_eq!(outcome.owned.len(), 1);
    assert!(outcome.describe().contains("mechanically owned stayed: footprint J1"), "{}", outcome.describe());
    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.footprint("J1").unwrap().pos, Point::mm(15.0, 15.0));
    assert_eq!(b.footprint("U1").unwrap().pos, Point::mm(25.0, 20.0));
}
