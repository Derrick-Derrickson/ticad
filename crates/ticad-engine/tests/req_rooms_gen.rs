//! Acceptance tests for `place.rooms_generate` (T3.027, REQ_BRD_143).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::place_auto::pack::{
    arrange_components, ArrangeGroupBy, ArrangeOptions, ArrangeTarget,
};
use ticad_engine::place_auto::rooms::{generate_rooms, parse_rooms_by, RoomsBy, RoomsOutcome};
use ticad_engine::structure::{AreaMark, Outline, ZoneSettings};
use ticad_engine::{courtyard, Engine};
use ticad_model::area::{RoomBinding, RuleArea};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
use ticad_model::footprint::{
    Attrs, Field, FieldStyle, Footprint, FootprintOverrides, Heights, MountType,
};
use ticad_model::layer::LayerId;
use ticad_model::pad::MaskPaste;
use ticad_model::units::{mm_f64, Nm, Point, Rect};
use ticad_model::Item;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_rooms_gen_{}_{tag}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let mut e = Engine::new();
    e.new_board(&dir.0.join("board.kicad_pcb"), 2, &[], None).unwrap();
    (dir, e)
}

fn rect_graphic(uuid: &str, layer: LayerId, a: Point, b: Point) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a, b }),
        width: 0,
        filled: false,
        layer,
        net: NetId::NONE,
        uuid: uuid.into(),
    }
}

/// A footprint with a rectangular courtyard of `w` x `h` mm centred on (`x`, `y`) mm.
#[allow(clippy::too_many_arguments)]
fn add_fp(e: &mut Engine, reference: &str, sheet: &str, classes: &[&str], x: f64, y: f64, w: f64, h: f64) {
    let pos = Point::new(mm_f64(x), mm_f64(y));
    let half = Point::new(mm_f64(w / 2.0), mm_f64(h / 2.0));
    let courtyard = rect_graphic(
        &format!("{reference}-crtyd"),
        LayerId::F_CRTYD,
        Point::new(pos.x - half.x, pos.y - half.y),
        Point::new(pos.x + half.x, pos.y + half.y),
    );
    let fp = Footprint {
        lib_id: "Test:Part".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: Vec::new(),
        graphics: vec![courtyard],
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount: MountType::Smd, ..Attrs::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        // The reference is saved with the board, so a reload finds it.
        fields: vec![Field {
            name: "Reference".into(),
            text: reference.into(),
            layer: LayerId::F_SILKS,
            position: Point::ZERO,
            size: (mm_f64(1.0), mm_f64(1.0)),
            style: FieldStyle::default(),
            visible: true,
        }],
        component_class: classes.iter().map(|c| c.to_string()).collect(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: sheet.into(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
}

/// A square board outline from (0, 0) to (100, 100) mm.
fn add_outline(e: &mut Engine) {
    let far = Point::new(mm_f64(100.0), mm_f64(100.0));
    let g = rect_graphic("outline", LayerId::EDGE_CUTS, Point::ZERO, far);
    e.apply(vec![Op::Add(Item::Graphic(g))]).unwrap();
}

fn run(e: &mut Engine, by: RoomsBy, margin: Nm) -> RoomsOutcome {
    let snap = e.snapshot().unwrap();
    let out = generate_rooms(&snap, by, margin).unwrap();
    if !out.ops.is_empty() {
        e.apply(out.ops.clone()).unwrap();
    }
    out
}

fn rooms(e: &Engine) -> Vec<RuleArea> {
    e.board().unwrap().areas().into_iter().filter(|a| a.room.is_some()).collect()
}

fn room(e: &Engine, name: &str) -> RuleArea {
    let found: Vec<_> = rooms(e).into_iter().filter(|a| a.name == name).collect();
    assert_eq!(found.len(), 1, "rooms named {name}: {found:?}");
    found[0].clone()
}

fn bbox(a: &RuleArea) -> Rect {
    let mut r = Rect::EMPTY;
    a.outline.iter().flatten().for_each(|&p| r.add_point(p));
    r
}

fn mm_rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect::from_points(Point::new(mm_f64(x0), mm_f64(y0)), Point::new(mm_f64(x1), mm_f64(y1)))
}

fn members(e: &Engine, a: &RuleArea) -> Vec<String> {
    let b = e.board().unwrap();
    let ids = a.components(b);
    b.footprints.iter().filter(|f| ids.contains(&f.uuid)).map(|f| f.reference.clone()).collect()
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_one_room_per_sheet_bound_to_components() {
    let (dir, mut e) = new_engine("per_sheet");
    add_fp(&mut e, "R1", "/Power/", &["hv"], 10.0, 10.0, 4.0, 2.0);
    add_fp(&mut e, "R2", "/Power/", &[], 20.0, 10.0, 4.0, 2.0);
    add_fp(&mut e, "U1", "/Mcu/", &["hv", "digital"], 50.0, 50.0, 8.0, 8.0);
    add_fp(&mut e, "H1", "", &[], 70.0, 70.0, 3.0, 3.0);

    let out = run(&mut e, RoomsBy::Sheet, mm_f64(1.0));
    assert_eq!(out.created, ["/Mcu/", "/Power/"]);
    assert_eq!(out.unbound, 1, "H1 has no sheet path");
    assert_eq!(rooms(&e).len(), 2);
    assert_eq!(room(&e, "/Power/").room, Some(RoomBinding::Sheet("/Power/".into())));
    assert_eq!(members(&e, &room(&e, "/Power/")), ["R1", "R2"]);
    assert_eq!(members(&e, &room(&e, "/Mcu/")), ["U1"]);
    let f = room(&e, "/Mcu/").forbids;
    assert!(!(f.track || f.via || f.pad || f.zone || f.footprint), "a room forbids nothing");

    let out = run(&mut e, RoomsBy::Class, mm_f64(1.0));
    assert_eq!(out.created, ["digital", "hv"]);
    assert_eq!(members(&e, &room(&e, "hv")), ["R1", "U1"]);
    assert_eq!(members(&e, &room(&e, "digital")), ["U1"]);
    assert_eq!(rooms(&e).len(), 4);

    // The rooms are ordinary stage 1 rooms: they survive a save and reload.
    let path = dir.0.join("saved.kicad_pcb");
    std::fs::write(&path, e.s().unwrap().to_kicad_string()).unwrap();
    let mut back = Engine::new();
    back.open(&path).unwrap();
    assert_eq!(rooms(&back), rooms(&e));
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_room_sized_to_contents() {
    let (_dir, mut e) = new_engine("sized");
    add_outline(&mut e);
    add_fp(&mut e, "R1", "/Placed/", &[], 10.0, 10.0, 4.0, 2.0);
    add_fp(&mut e, "R2", "/Placed/", &[], 20.0, 30.0, 6.0, 2.0);
    // Two sheets of components that are still off the board.
    for (i, (w, h)) in [(10.0, 6.0), (4.0, 2.0), (4.0, 2.0), (3.0, 3.0), (5.0, 1.0)].iter().enumerate() {
        add_fp(&mut e, &format!("C{i}"), "/A/", &[], 200.0 + 30.0 * i as f64, 200.0, *w, *h);
    }
    add_fp(&mut e, "D1", "/B/", &[], -50.0, -50.0, 2.0, 2.0);
    let positions = |e: &Engine| -> Vec<Point> { e.board().unwrap().footprints.iter().map(|f| f.pos).collect() };
    let before = positions(&e);

    run(&mut e, RoomsBy::Sheet, mm_f64(0.5));

    assert_eq!(bbox(&room(&e, "/Placed/")), mm_rect(7.5, 8.5, 23.5, 31.5));
    assert_eq!(positions(&e), before, "no component moves");

    let board = mm_rect(0.0, 0.0, 100.0, 100.0);
    let (a, b) = (bbox(&room(&e, "/A/")), bbox(&room(&e, "/B/")));
    for r in [a, b] {
        assert!(r.min.x > board.max.x, "{r:?} is not beside the board");
    }
    assert!(a.max.y < b.min.y || b.max.y < a.min.y, "rooms overlap: {a:?} {b:?}");
    assert_eq!(b.max.x - b.min.x, mm_f64(3.0));
    assert_eq!(b.max.y - b.min.y, mm_f64(3.0));
    // Packed, not spread as the components are now.
    assert!(a.max.x - a.min.x < mm_f64(30.0) && a.max.y - a.min.y < mm_f64(30.0), "{a:?}");

    // The rooms beside the board stay where they are on a rerun.
    assert!(run(&mut e, RoomsBy::Sheet, mm_f64(0.5)).ops.is_empty());

    // The room holds its components: arranging into it places every one of them.
    let ids = room(&e, "/A/").components(e.board().unwrap());
    let snap = e.snapshot().unwrap();
    let opts = ArrangeOptions { target: ArrangeTarget::Room, spacing: mm_f64(1.0), group_by: ArrangeGroupBy::Auto };
    let arranged = arrange_components(&snap, &ids, opts).unwrap();
    assert_eq!(arranged.unplaced, Vec::<String>::new());
    e.apply(arranged.ops).unwrap();

    // Once gathered, a rerun keeps them inside their room, and the next changes nothing.
    run(&mut e, RoomsBy::Sheet, mm_f64(0.5));
    let r = bbox(&room(&e, "/A/"));
    for f in e.board().unwrap().footprints.iter().filter(|f| f.sheet_path == "/A/") {
        let c = courtyard(f);
        assert!(r.contains(c.min) && r.contains(c.max), "{} {c:?} outside {r:?}", f.reference);
    }
    assert!(run(&mut e, RoomsBy::Sheet, mm_f64(0.5)).ops.is_empty());
}

// req: REQ_BRD_143
#[test]
fn req_brd_143_rerun_updates_rooms_not_duplicates() {
    let (_dir, mut e) = new_engine("rerun");
    add_fp(&mut e, "R1", "/Power/", &[], 10.0, 10.0, 4.0, 2.0);
    add_fp(&mut e, "U1", "/Mcu/", &[], 50.0, 50.0, 8.0, 8.0);
    // A room the user made for the MCU sheet.
    let settings = ZoneSettings { name: Some("Mine".into()), ..Default::default() };
    let mark = AreaMark { room: Some(RoomBinding::Sheet("/Mcu/".into())), ..Default::default() };
    let outline = Outline::Rect { x0: 1.0, y0: 2.0, x1: 3.0, y1: 4.0, r: 0.0 };
    e.add_area(&["F.Cu".into()], Some(outline), &settings, &mark).unwrap();
    let hand = room(&e, "Mine");

    let first = run(&mut e, RoomsBy::Sheet, mm_f64(1.0));
    assert_eq!(first.created, ["/Power/"]);
    assert_eq!(first.hand_made, ["/Mcu/"]);
    let uuid = room(&e, "/Power/").uuid;

    let again = run(&mut e, RoomsBy::Sheet, mm_f64(1.0));
    assert!(again.ops.is_empty(), "nothing changed: {:?}", again.ops);

    add_fp(&mut e, "R2", "/Power/", &[], 30.0, 10.0, 4.0, 2.0);
    let third = run(&mut e, RoomsBy::Sheet, mm_f64(2.0));
    assert_eq!(third.updated, ["/Power/"]);
    assert!(third.created.is_empty());
    assert_eq!(rooms(&e).len(), 2);
    let power = room(&e, "/Power/");
    assert_eq!(power.uuid, uuid);
    assert_eq!(bbox(&power), mm_rect(6.0, 7.0, 34.0, 13.0));
    assert_eq!(room(&e, "Mine"), hand, "the hand-made room is not altered");

    e.undo().unwrap();
    assert_eq!(bbox(&room(&e, "/Power/")), mm_rect(7.0, 8.0, 13.0, 12.0));
}

#[test]
fn generate_refuses_bad_input() {
    let (_dir, mut e) = new_engine("bad");
    add_fp(&mut e, "R1", "", &[], 10.0, 10.0, 4.0, 2.0);
    let snap = e.snapshot().unwrap();
    assert!(generate_rooms(&snap, RoomsBy::Sheet, 0).is_err(), "no sheet paths");
    assert!(generate_rooms(&snap, RoomsBy::Class, 0).is_err(), "no classes");
    for margin in [-1, Nm::MAX] {
        let err = generate_rooms(&snap, RoomsBy::Sheet, margin).unwrap_err();
        assert!(err.0.contains("margin"), "{margin}: {}", err.0);
    }
    assert!(parse_rooms_by("value").is_err());
}
