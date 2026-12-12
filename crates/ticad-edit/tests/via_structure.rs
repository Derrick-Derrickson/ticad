//! Registry command-line tests for T2.543: reusable via structures (`via.structure_define`,
//! `route.via ... structure=...`, and whole-unit removal via `edit.delete_at`).

use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_edit::commands::registry;
use ticad_edit::tl::parse_line;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{Keepout, Zone};
use ticad_model::padstack::{LayerExtra, LayerShape, Padstack};
use ticad_model::units::{mm_f64, Point};
use ticad_model::{LayerId, LayerSet, NetId, PadShape, Track, TrackGeom, Via};

const SEED: u64 = 0x7669_615f_7374_7276;

struct TempFile(std::path::PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn run_cmd(reg: &ticad_edit::Registry, engine: &mut Engine, line: &str) -> ticad_engine::Reply {
    let (id, params) = parse_line(reg, line)
        .unwrap_or_else(|e| panic!("parse_line({line:?}) failed: {e}"))
        .unwrap_or_else(|| panic!("parse_line({line:?}) returned None"));
    reg.invoke(engine, &id, params)
}

#[test]
fn registry_command_line_places_and_removes_via_structure_as_one_unit() {
    let reg = registry();
    let (mut engine, _tmp, sel_uuids) = with_uuid_sequence((SEED, 0), || {
        let path = std::env::temp_dir().join(format!(
            "ticad_edit_via_structure_{}.kicad_pcb",
            std::process::id()
        ));
        let tmp = TempFile(path.clone());
        let mut engine = Engine::new();
        engine
            .new_board(
                &path,
                4,
                &[],
                Some(Outline::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 60.0,
                    y1: 60.0,
                    r: 0.0,
                }),
            )
            .expect("create board");

        for (net_name, y) in [("SIG", 2.0), ("GND", 4.0)] {
            let uuid = new_uuid();
            let t = Track {
                geom: TrackGeom::Segment {
                    a: Point::mm(2.0, y),
                    b: Point::mm(4.0, y),
                },
                width: mm_f64(0.25),
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: uuid.clone(),
            };
            engine
                .apply(vec![
                    Op::AddTrack(t),
                    Op::SetNet {
                        uuid,
                        net: net_name.into(),
                    },
                ])
                .expect("intern net");
        }

        let b = engine.board().unwrap();
        let sig_net = b.net("SIG").unwrap();
        let gnd_net = b.net("GND").unwrap();
        let in1 = LayerId::from_name("In1.Cu").unwrap();
        let mut sig_padstack = Padstack::default();
        sig_padstack.extra.push((
            in1,
            LayerExtra {
                anti_pad: Some(LayerShape {
                    shape: PadShape::Circle,
                    size: (mm_f64(1.4), mm_f64(1.4)),
                }),
                ..Default::default()
            },
        ));

        let sig_uuid = new_uuid();
        let ret1_uuid = new_uuid();
        let trk_uuid = new_uuid();
        let void_uuid = new_uuid();

        let sig_via = Via {
            pos: Point::mm(10.0, 10.0),
            size: mm_f64(0.6),
            drill: mm_f64(0.3),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: sig_net,
            locked: false,
            unused: Default::default(),
            padstack: sig_padstack,
            uuid: sig_uuid.clone(),
            drill_info: Default::default(),
        };
        let ret1 = Via {
            pos: Point::mm(11.5, 10.0),
            size: mm_f64(0.5),
            drill: mm_f64(0.25),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: gnd_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: ret1_uuid.clone(),
            drill_info: Default::default(),
        };
        let short_track = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(11.5, 10.0),
                b: Point::mm(11.5, 11.0),
            },
            width: mm_f64(0.2),
            layer: LayerId::F_CU,
            net: gnd_net,
            locked: false,
            uuid: trk_uuid.clone(),
        };
        let void_zone = Zone {
            net: NetId::NONE,
            layers: LayerSet::single(in1),
            name: String::new(),
            priority: 0,
            outline: vec![vec![
                Point::mm(9.2, 9.2),
                Point::mm(10.8, 9.2),
                Point::mm(10.8, 10.8),
                Point::mm(9.2, 10.8),
            ]],
            fills: Default::default(),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: Some(Keepout {
                copperpour: true,
                ..Default::default()
            }),
            pad_connection: Default::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: void_uuid.clone(),
        };
        engine
            .apply(vec![
                Op::AddVia(sig_via),
                Op::AddVia(ret1),
                Op::AddTrack(short_track),
                Op::Add(ticad_model::item::Item::Zone(void_zone)),
            ])
            .expect("add sample items");

        (engine, tmp, vec![sig_uuid, ret1_uuid, trk_uuid, void_uuid])
    });

    reg.selection().replace(sel_uuids);
    let r = run_cmd(&reg, &mut engine, "via.structure_define HS_VIA");
    assert!(!r.is_error, "via.structure_define failed: {}", r.text);

    let vias_before = engine.board().unwrap().vias.len();
    let tracks_before = engine.board().unwrap().tracks.len();
    let zones_before = engine.board().unwrap().zones.len();
    let groups_before = engine.board().unwrap().groups.len();

    let r = run_cmd(&reg, &mut engine, "route.begin 25,25 layer=F.Cu net=SIG");
    assert!(!r.is_error, "route.begin failed: {}", r.text);
    let r = run_cmd(&reg, &mut engine, "route.to 30 30");
    assert!(!r.is_error && r.text.starts_with("ACCEPT"), "route.to failed: {}", r.text);
    let r = run_cmd(&reg, &mut engine, "route.via B.Cu structure=HS_VIA");
    assert!(!r.is_error && r.text.starts_with("ACCEPT"), "route.via structure= failed: {}", r.text);
    let r = run_cmd(&reg, &mut engine, "route.commit");
    assert!(!r.is_error, "route.commit failed: {}", r.text);

    {
        let b = engine.board().unwrap();
        assert_eq!(b.vias.len(), vias_before + 2);
        assert_eq!(b.tracks.len(), tracks_before + 2);
        assert_eq!(b.zones.len(), zones_before + 1);
        assert_eq!(b.groups.len(), groups_before + 1);
    }

    // Delete via the user-facing `edit.delete_at` command at the placed return via (31.5, 30):
    // the entire structure (signal via, return via, short track, anti-pad void, and group)
    // must be removed together in one commit, leaving the routed track intact, and the reply
    // must list every removed item.
    let r = run_cmd(&reg, &mut engine, "edit.delete_at 31.5 30 layer=all");
    assert!(!r.is_error, "edit.delete_at failed: {}", r.text);
    assert!(
        r.text.starts_with("deleted 5 item(s) at "),
        "expected 5 deleted items in reply, got: {}",
        r.text
    );
    for expected in ["via [SIG]", "via [GND]", "track F.Cu [GND]", "zone []", "group HS_VIA_1"] {
        assert!(
            r.text.contains(expected),
            "reply missing removed item {expected:?}: {}",
            r.text
        );
    }
    {
        let b = engine.board().unwrap();
        assert_eq!(b.vias.len(), vias_before, "all structure vias removed");
        assert_eq!(b.tracks.len(), tracks_before + 1, "only routed track remains");
        assert_eq!(b.zones.len(), zones_before, "void zone removed");
        assert_eq!(b.groups.len(), groups_before, "group removed");
    }

    // Undoing restores the whole structure together.
    engine.undo().expect("undo delete");
    {
        let b = engine.board().unwrap();
        assert_eq!(b.vias.len(), vias_before + 2);
        assert_eq!(b.tracks.len(), tracks_before + 2);
        assert_eq!(b.zones.len(), zones_before + 1);
        assert_eq!(b.groups.len(), groups_before + 1);
    }

    // Entering the via-structure group scopes `edit.delete_at` to only the hit item(s),
    // leaving the rest of the structure and the group itself intact.
    let r = run_cmd(&reg, &mut engine, "group.enter HS_VIA_1");
    assert!(!r.is_error, "group.enter failed: {}", r.text);
    let r = run_cmd(&reg, &mut engine, "edit.delete_at 31.5 29.8 layer=all");
    assert!(!r.is_error, "scoped edit.delete_at failed: {}", r.text);
    assert!(
        r.text.starts_with("deleted 1 item(s) at "),
        "entered group should delete only the hit via, got: {}",
        r.text
    );
    {
        let b = engine.board().unwrap();
        assert_eq!(b.vias.len(), vias_before + 1, "only return via removed");
        assert_eq!(b.tracks.len(), tracks_before + 2, "short track remains");
        assert_eq!(b.zones.len(), zones_before + 1, "void zone remains");
        assert_eq!(b.groups.len(), groups_before + 1, "group remains");
    }
}

#[test]
fn delete_at_does_not_expand_plain_user_group_with_footprint() {
    use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
    use ticad_model::item::Item;
    use ticad_model::pad::MaskPaste;

    let reg = registry();
    let path = std::env::temp_dir().join(format!(
        "ticad_edit_plain_group_delete_{}.kicad_pcb",
        std::process::id()
    ));
    let _tmp = TempFile(path.clone());
    let mut engine = Engine::new();
    engine
        .new_board(
            &path,
            4,
            &[],
            Some(Outline::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 60.0,
                y1: 60.0,
                r: 0.0,
            }),
        )
        .expect("create board");

    let (fp_uuid, t1_uuid, t2_uuid) = with_uuid_sequence((SEED + 1, 0), || {
        let fp_uuid = new_uuid();
        let t1_uuid = new_uuid();
        let t2_uuid = new_uuid();
        let fp = Footprint {
            lib_id: "Test:IC".into(),
            reference: "U1".into(),
            value: "IC".into(),
            pos: Point::mm(15.0, 20.0),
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
            uuid: fp_uuid.clone(),
        };
        let t1 = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(20.0, 20.0),
                b: Point::mm(25.0, 20.0),
            },
            width: mm_f64(0.25),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: t1_uuid.clone(),
        };
        let t2 = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(20.0, 22.0),
                b: Point::mm(25.0, 22.0),
            },
            width: mm_f64(0.25),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: t2_uuid.clone(),
        };
        engine
            .apply(vec![
                Op::Add(Item::Footprint(fp)),
                Op::AddTrack(t1),
                Op::AddTrack(t2),
            ])
            .expect("add footprint and fanout tracks");
        (fp_uuid, t1_uuid, t2_uuid)
    });

    let r = run_cmd(
        &reg,
        &mut engine,
        &format!("group.create name=U1_FANOUT items=\"{fp_uuid} {t1_uuid} {t2_uuid}\""),
    );
    assert!(!r.is_error, "group.create failed: {}", r.text);

    // Deleting one grouped track must delete only that track, leaving U1, the other track, and
    // the plain user group intact.
    let r = run_cmd(&reg, &mut engine, "edit.delete_at 22 20 layer=F.Cu");
    assert!(!r.is_error, "edit.delete_at failed: {}", r.text);
    assert!(
        r.text.starts_with("deleted 1 item(s) at "),
        "expected 1 deleted item, got: {}",
        r.text
    );

    let b = engine.board().unwrap();
    assert_eq!(b.footprints.len(), 1, "footprint U1 must remain");
    assert_eq!(b.footprints[0].uuid, fp_uuid);
    assert_eq!(b.tracks.len(), 1, "second fanout track must remain");
    assert_eq!(b.tracks.iter().next().unwrap().uuid, t2_uuid);
    assert_eq!(b.groups.len(), 1, "plain user group must remain");
    assert_eq!(b.groups[0].members.len(), 2, "group still holds U1 and remaining track");
}
