//! Acceptance tests for `place.arrange` (T3.022, REQ_BRD_124, REQ_BRD_125, REQ_BRD_126).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::place_auto::pack::{
    arrange_components, ArrangeGroupBy, ArrangeOptions, ArrangeTarget,
};
use ticad_engine::{courtyard, courtyard_overlaps, Engine};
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
            "ticad_req_arrange_{}_{}",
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
    value: &str,
    sheet_path: &str,
    pos: Point,
    angle: f64,
    layer: LayerId,
    half_w: Nm,
    half_h: Nm,
    locked: bool,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle,
        size: (mm_f64(0.8), mm_f64(0.8)),
        drill: None,
        layers: LayerSet::single(layer),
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
        fab_property: FabProperty::None,
        uuid: format!("{uuid}-pad1"),
    };

    let crtyd_layer = if layer == LayerId::B_CU {
        LayerId::B_CRTYD
    } else {
        LayerId::F_CRTYD
    };
    let a = Point::new(pos.x - half_w, pos.y - half_h);
    let b = Point::new(pos.x + half_w, pos.y + half_h);
    let graphics = vec![Graphic {
        geom: GraphicGeom::Simple(Shape::Rect { a, b }),
        width: 50_000,
        filled: false,
        layer: crtyd_layer,
        net: NetId::NONE,
        uuid: format!("{uuid}-crtyd"),
    }];

    Footprint {
        lib_id: "Test:Part".into(),
        reference: reference.into(),
        value: value.into(),
        pos,
        angle,
        layer,
        locked,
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
                text: value.into(),
                layer: LayerId::F_FAB,
                position: Point::ZERO,
                size: (mm_f64(1.0), mm_f64(1.0)),
                style: FieldStyle::default(),
                visible: true,
            },
        ],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: sheet_path.into(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

fn add_fp(e: &mut Engine, fp: Footprint) -> String {
    let uuid = fp.uuid.clone();
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
    uuid
}

fn rect_corners(r: Rect) -> [Point; 4] {
    [
        Point::new(r.min.x, r.min.y),
        Point::new(r.max.x, r.min.y),
        Point::new(r.max.x, r.max.y),
        Point::new(r.min.x, r.max.y),
    ]
}

// req: REQ_BRD_124
#[test]
fn req_brd_124_arrange_in_rectangle_no_overlap() {
    let (_dir, mut e) = new_engine("rect");
    let u1 = add_fp(
        &mut e,
        make_footprint(
            "R1",
            "fp-r1",
            "10k",
            "/Power/",
            Point::new(mm_f64(5.0), mm_f64(5.0)),
            90.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );
    let u2 = add_fp(
        &mut e,
        make_footprint(
            "R2",
            "fp-r2",
            "10k",
            "/Power/",
            Point::new(mm_f64(6.0), mm_f64(6.0)),
            0.0,
            LayerId::B_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );
    let u3 = add_fp(
        &mut e,
        make_footprint(
            "C1",
            "fp-c1",
            "100n",
            "/Digital/",
            Point::new(mm_f64(7.0), mm_f64(7.0)),
            45.0,
            LayerId::F_CU,
            mm_f64(1.5),
            mm_f64(1.5),
            false,
        ),
    );
    let u_locked = add_fp(
        &mut e,
        make_footprint(
            "U_LOCK",
            "fp-lock",
            "MCU",
            "/Digital/",
            Point::new(mm_f64(80.0), mm_f64(80.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(2.0),
            true,
        ),
    );
    let u_huge = add_fp(
        &mut e,
        make_footprint(
            "U_HUGE",
            "fp-huge",
            "BIG",
            "/Digital/",
            Point::new(mm_f64(150.0), mm_f64(150.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(25.0),
            mm_f64(25.0),
            false,
        ),
    );

    let target_rect = Rect::from_points(
        Point::new(mm_f64(20.0), mm_f64(20.0)),
        Point::new(mm_f64(35.0), mm_f64(32.0)),
    );
    let uuids = vec![
        u1.clone(),
        u2.clone(),
        u3.clone(),
        u_locked.clone(),
        u_huge.clone(),
    ];
    let snap = e.snapshot().unwrap();
    let outcome = arrange_components(
        &snap,
        &uuids,
        ArrangeOptions {
            target: ArrangeTarget::Rect(target_rect),
            spacing: mm_f64(1.0),
            group_by: ArrangeGroupBy::Sheet,
        },
    )
    .unwrap();

    assert!(outcome.unplaced.contains(&"U_HUGE".to_string()));
    assert!(outcome.locked.contains(&"U_LOCK".to_string()));
    assert_eq!(outcome.moved.len(), 3);

    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();

    let overlaps = courtyard_overlaps(b);
    assert!(overlaps.is_empty(), "courtyards must not overlap: {overlaps:?}");

    for u in [&u1, &u2, &u3] {
        let f = &b.footprints[b.footprints.by_uuid(u).unwrap()];
        let cy = courtyard(f);
        assert!(
            target_rect.contains(cy.min) && target_rect.contains(cy.max),
            "{} courtyard {:?} outside target rect {:?}",
            f.reference,
            cy,
            target_rect
        );
    }

    let r1 = &b.footprints[b.footprints.by_uuid(&u1).unwrap()];
    let r2 = &b.footprints[b.footprints.by_uuid(&u2).unwrap()];
    let c1 = &b.footprints[b.footprints.by_uuid(&u3).unwrap()];
    assert_eq!(r1.angle, 90.0);
    assert_eq!(r2.layer, LayerId::B_CU);
    assert_eq!(c1.angle, 45.0);

    let locked_fp = &b.footprints[b.footprints.by_uuid(&u_locked).unwrap()];
    assert_eq!(locked_fp.pos, Point::new(mm_f64(80.0), mm_f64(80.0)));

    let huge_fp = &b.footprints[b.footprints.by_uuid(&u_huge).unwrap()];
    assert_eq!(huge_fp.pos, Point::new(mm_f64(150.0), mm_f64(150.0)));
}

// req: REQ_BRD_125
#[test]
fn req_brd_125_arrange_in_room_stays_inside() {
    let (_dir, mut e) = new_engine("room");

    let z = ticad_engine::structure::ZoneSettings {
        name: Some("PowerRoom".into()),
        allow_tracks: Some(true),
        allow_vias: Some(true),
        allow_pads: Some(true),
        allow_pour: Some(true),
        allow_footprints: Some(true),
        ..Default::default()
    };
    let mark = ticad_engine::structure::AreaMark {
        room: Some(RoomBinding::Sheet("/Power/".into())),
        ..Default::default()
    };
    let outline = ticad_engine::structure::Outline::Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 30.0,
        y1: 25.0,
        r: 0.0,
    };
    e.add_area(&["F.Cu".into()], Some(outline), &z, &mark).unwrap();

    let u1 = add_fp(
        &mut e,
        make_footprint(
            "R1",
            "fp-r1",
            "10k",
            "/Power/",
            Point::new(mm_f64(50.0), mm_f64(50.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.5),
            false,
        ),
    );
    let u2 = add_fp(
        &mut e,
        make_footprint(
            "R2",
            "fp-r2",
            "10k",
            "/Power/",
            Point::new(mm_f64(60.0), mm_f64(50.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.5),
            false,
        ),
    );
    let u_other = add_fp(
        &mut e,
        make_footprint(
            "R3",
            "fp-r3",
            "1k",
            "/Other/",
            Point::new(mm_f64(70.0), mm_f64(70.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.5),
            false,
        ),
    );

    let snap = e.snapshot().unwrap();
    let outcome = arrange_components(
        &snap,
        &[u1.clone(), u2.clone(), u_other.clone()],
        ArrangeOptions {
            target: ArrangeTarget::Room,
            spacing: mm_f64(1.0),
            group_by: ArrangeGroupBy::Auto,
        },
    )
    .unwrap();

    assert_eq!(outcome.moved.len(), 2);
    assert!(outcome.unplaced.contains(&"R3".to_string()));

    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    assert!(courtyard_overlaps(b).is_empty());

    let room = b.areas().into_iter().find(|a| a.name == "PowerRoom").unwrap();
    for u in [&u1, &u2] {
        let f = &b.footprints[b.footprints.by_uuid(u).unwrap()];
        let cy = courtyard(f);
        assert!(
            within(&room.outline, &rect_corners(cy)),
            "{} courtyard {:?} must stay inside room",
            f.reference,
            cy
        );
    }

    let r3 = &b.footprints[b.footprints.by_uuid(&u_other).unwrap()];
    assert_eq!(r3.pos, Point::new(mm_f64(70.0), mm_f64(70.0)));
}

// req: REQ_BRD_126
#[test]
fn req_brd_126_arrange_outside_outline() {
    let (_dir, mut e) = new_engine("outside");
    e.set_outline(ticad_engine::structure::Outline::Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 50.0,
        y1: 40.0,
        r: 0.0,
    })
    .unwrap();

    let u1 = add_fp(
        &mut e,
        make_footprint(
            "R1",
            "fp-r1",
            "10k",
            "",
            Point::new(mm_f64(10.0), mm_f64(10.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );
    let u2 = add_fp(
        &mut e,
        make_footprint(
            "R2",
            "fp-r2",
            "10k",
            "",
            Point::new(mm_f64(15.0), mm_f64(10.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );
    let u3 = add_fp(
        &mut e,
        make_footprint(
            "C1",
            "fp-c1",
            "100n",
            "",
            Point::new(mm_f64(20.0), mm_f64(10.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(1.5),
            mm_f64(1.5),
            false,
        ),
    );

    let snap = e.snapshot().unwrap();
    let outcome = arrange_components(
        &snap,
        &[u1.clone(), u2.clone(), u3.clone()],
        ArrangeOptions {
            target: ArrangeTarget::Outside,
            spacing: mm_f64(1.0),
            group_by: ArrangeGroupBy::Value,
        },
    )
    .unwrap();

    assert_eq!(outcome.moved.len(), 3);
    assert!(outcome.unplaced.is_empty());

    e.apply(outcome.ops).unwrap();
    let b = e.board().unwrap();
    assert!(courtyard_overlaps(b).is_empty());

    let board_box = b.bbox();
    for u in [&u1, &u2, &u3] {
        let f = &b.footprints[b.footprints.by_uuid(u).unwrap()];
        let cy = courtyard(f);
        assert!(
            cy.min.x > board_box.max.x,
            "{} courtyard {:?} should be outside board outline {:?}",
            f.reference,
            cy,
            board_box
        );
    }
}

#[test]
fn arrange_is_deterministic_and_one_undo_step() {
    let (_dir, mut e) = new_engine("undo");
    let u1 = add_fp(
        &mut e,
        make_footprint(
            "R1",
            "fp-r1",
            "10k",
            "",
            Point::new(mm_f64(10.0), mm_f64(10.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );
    let u2 = add_fp(
        &mut e,
        make_footprint(
            "R2",
            "fp-r2",
            "22k",
            "",
            Point::new(mm_f64(11.0), mm_f64(11.0)),
            0.0,
            LayerId::F_CU,
            mm_f64(2.0),
            mm_f64(1.0),
            false,
        ),
    );

    let before = e.s().unwrap().to_kicad_string();
    let opts = ArrangeOptions {
        target: ArrangeTarget::Rect(Rect::from_points(
            Point::new(mm_f64(30.0), mm_f64(30.0)),
            Point::new(mm_f64(60.0), mm_f64(50.0)),
        )),
        spacing: mm_f64(1.0),
        group_by: ArrangeGroupBy::Auto,
    };

    let snap = e.snapshot().unwrap();
    let out1 = arrange_components(&snap, &[u1.clone(), u2.clone()], opts.clone()).unwrap();
    let out2 = arrange_components(&snap, &[u2.clone(), u1.clone()], opts).unwrap();
    assert_eq!(out1.ops, out2.ops, "arrange must be deterministic regardless of input order");

    e.apply(out1.ops).unwrap();
    let after = e.s().unwrap().to_kicad_string();
    assert_ne!(before, after);

    e.undo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), before);

    e.redo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), after);
}
