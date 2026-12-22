//! Command-level tests for `place.arrange` through the ticad-edit registry (T3.022).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::structure::{AreaMark, Outline, ZoneSettings};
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

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_place_arrange_{}_{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_engine(tag: &str) -> (Scratch, Engine) {
    let dir = Scratch::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 2, &[], None).unwrap();
    (dir, e)
}

fn add_fp(
    e: &mut Engine,
    reference: &str,
    uuid: &str,
    sheet_path: &str,
    pos: Point,
    half_w: Nm,
    half_h: Nm,
) {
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
    let fp = Footprint {
        lib_id: "Test:Part".into(),
        reference: reference.into(),
        value: "10k".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics: vec![Graphic {
            geom: GraphicGeom::Simple(Shape::Rect { a, b }),
            width: 50_000,
            filled: false,
            layer: LayerId::F_CRTYD,
            net: NetId::NONE,
            uuid: format!("{uuid}-crtyd"),
        }],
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
        fields: vec![Field {
            name: "Reference".into(),
            text: reference.into(),
            layer: LayerId::F_SILKS,
            position: Point::ZERO,
            size: (mm_f64(1.0), mm_f64(1.0)),
            style: FieldStyle::default(),
            visible: true,
        }],
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: sheet_path.into(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
}

#[test]
fn place_arrange_rect_command_one_commit_and_one_undo_step() {
    let (_dir, mut e) = new_engine("rect_cmd");
    let reg = registry();

    add_fp(
        &mut e,
        "R1",
        "fp-r1",
        "",
        Point::new(mm_f64(5.0), mm_f64(5.0)),
        mm_f64(2.0),
        mm_f64(1.0),
    );
    add_fp(
        &mut e,
        "R2",
        "fp-r2",
        "",
        Point::new(mm_f64(6.0), mm_f64(6.0)),
        mm_f64(2.0),
        mm_f64(1.0),
    );

    let before = e.s().unwrap().to_kicad_string();
    let reply = reg.invoke(
        &mut e,
        "place.arrange",
        Params::new()
            .text("target", "rect")
            .text("rect", "20,20,50,40")
            .text("spacing", "1")
            .text("items", "R1,R2"),
    );
    assert!(!reply.is_error, "place.arrange failed: {}", reply.text);

    let after = e.s().unwrap().to_kicad_string();
    assert_ne!(before, after);

    let target_rect = Rect::from_points(
        Point::new(mm_f64(20.0), mm_f64(20.0)),
        Point::new(mm_f64(50.0), mm_f64(40.0)),
    );
    let b = e.board().unwrap();
    assert!(courtyard_overlaps(b).is_empty());
    for r in ["R1", "R2"] {
        let f = b.footprints.iter().find(|f| f.reference == r).unwrap();
        let cy = courtyard(f);
        assert!(
            target_rect.contains(cy.min) && target_rect.contains(cy.max),
            "{r} courtyard {cy:?} outside {target_rect:?}"
        );
    }

    // One undo step restores the exact board before place.arrange.
    e.undo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), before);

    // One redo step restores the arranged board.
    e.redo().unwrap();
    assert_eq!(e.s().unwrap().to_kicad_string(), after);
}

#[test]
fn place_arrange_room_command() {
    let (_dir, mut e) = new_engine("room_cmd");
    let reg = registry();

    let z = ZoneSettings {
        name: Some("CmdRoom".into()),
        allow_footprints: Some(true),
        ..Default::default()
    };
    let mark = AreaMark {
        room: Some(RoomBinding::Sheet("/Power/".into())),
        ..Default::default()
    };
    let outline = Outline::Rect {
        x0: 10.0,
        y0: 10.0,
        x1: 35.0,
        y1: 30.0,
        r: 0.0,
    };
    e.add_area(&["F.Cu".into()], Some(outline), &z, &mark).unwrap();

    add_fp(
        &mut e,
        "R1",
        "fp-r1",
        "/Power/",
        Point::new(mm_f64(50.0), mm_f64(50.0)),
        mm_f64(2.0),
        mm_f64(1.0),
    );
    add_fp(
        &mut e,
        "R2",
        "fp-r2",
        "/Power/",
        Point::new(mm_f64(55.0), mm_f64(50.0)),
        mm_f64(2.0),
        mm_f64(1.0),
    );

    let reply = reg.invoke(
        &mut e,
        "place.arrange",
        Params::new().text("target", "room").text("items", "R1,R2"),
    );
    assert!(!reply.is_error, "place.arrange room failed: {}", reply.text);

    let b = e.board().unwrap();
    assert!(courtyard_overlaps(b).is_empty());
    let room = b.areas().into_iter().find(|a| a.name == "CmdRoom").unwrap();
    for r in ["R1", "R2"] {
        let f = b.footprints.iter().find(|f| f.reference == r).unwrap();
        let cy = courtyard(f);
        let corners = [
            Point::new(cy.min.x, cy.min.y),
            Point::new(cy.max.x, cy.min.y),
            Point::new(cy.max.x, cy.max.y),
            Point::new(cy.min.x, cy.max.y),
        ];
        assert!(within(&room.outline, &corners), "{r} not inside room");
    }
}
