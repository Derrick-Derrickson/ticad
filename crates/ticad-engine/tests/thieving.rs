//! T2.467: Copper thieving (`thieving.add`) and zone degassing (`degassing=...`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::FlipAxis;
use ticad_core::Op;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, Outline};
use ticad_model::board::{
    DrillInfo, Footprint, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via,
};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_thieving_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn new_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        2,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    (dir, e)
}

fn add_connected_track(e: &mut Engine, x0: f64, y0: f64, x1: f64, y1: f64, net: &str) {
    let v0 = ticad_core::new_uuid();
    let v1 = ticad_core::new_uuid();
    let tu = ticad_core::new_uuid();
    let tu_b = ticad_core::new_uuid();
    let make_via = |uuid: String, x: f64, y: f64| Via {
        pos: Point::mm(x, y),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid,
        drill_info: DrillInfo::default(),
    };
    let make_track = |uuid: String, layer: LayerId| Track {
        geom: TrackGeom::Segment {
            a: Point::mm(x0, y0),
            b: Point::mm(x1, y1),
        },
        width: mm_f64(0.3),
        layer,
        net: NetId::NONE,
        locked: false,
        uuid,
    };
    e.apply(vec![
        Op::AddVia(make_via(v0.clone(), x0, y0)),
        Op::AddVia(make_via(v1.clone(), x1, y1)),
        Op::Add(Item::Track(make_track(tu.clone(), LayerId::F_CU))),
        Op::Add(Item::Track(make_track(tu_b.clone(), LayerId::B_CU))),
        Op::SetNet { uuid: v0, net: net.into() },
        Op::SetNet { uuid: v1, net: net.into() },
        Op::SetNet { uuid: tu, net: net.into() },
        Op::SetNet { uuid: tu_b, net: net.into() },
    ])
    .unwrap();
}

fn add_smd_footprint_on_back(e: &mut Engine, reference: &str, x_mm: f64, y_mm: f64) {
    let pos = Point::mm(x_mm, y_mm);
    let fp = Footprint {
        lib_id: "Device:R_0805".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos,
        angle: 0.0,
        layer: LayerId::B_CU,
        locked: false,
        pads: vec![Pad {
            number: "1".to_owned(),
            kind: PadKind::Smd,
            pos,
            angle: 0.0,
            size: (mm_f64(1.2), mm_f64(1.4)),
            shape: PadShape::Rect,
            drill: None,
            layers: {
                let mut s = LayerSet::single(LayerId::B_CU);
                s.insert(LayerId::B_MASK);
                s.insert(LayerId::B_PASTE);
                s
            },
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
            uuid: ticad_core::new_uuid(),
        }],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: MaskPaste::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Heights::default(),
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: ticad_core::new_uuid(),
    };
    e.apply(vec![Op::Add(Item::Footprint(fp))]).unwrap();
}

fn poly_area_mm2(pts: &[Point]) -> f64 {
    let mut sum = 0.0f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        sum += (a.x as f64 / 1e6) * (b.y as f64 / 1e6) - (b.x as f64 / 1e6) * (a.y as f64 / 1e6);
    }
    sum.abs() * 0.5
}

// req: REQ_RTE_147
#[test]
fn req_rte_147_dots_squares_and_lines_generated_within_boundary_and_clearance() {
    for pattern in ["dots", "squares", "lines"] {
        let (dir, mut e) = new_board(pattern, 30.0, 20.0);
        // Place a connected track across the middle of the board, two CLK tracks/vias to route between,
        // and an SMD footprint on B.Cu so flipping it brings pads onto F.Cu.
        add_connected_track(&mut e, 5.0, 10.0, 25.0, 10.0, "SIG");
        add_connected_track(&mut e, 15.0, 3.0, 15.0, 8.0, "CLK");
        add_smd_footprint_on_back(&mut e, "R1", 22.0, 6.0);

        e.save(None).unwrap();
        let before_bytes = std::fs::read(dir.0.join("board.kicad_pcb")).unwrap();
        let msg = e
            .add_thieving(
                "2,2,28,18",
                "F.Cu",
                pattern,
                mm_f64(0.6),
                mm_f64(2.0),
                mm_f64(0.4),
            )
            .unwrap_or_else(|err| panic!("add_thieving({pattern}) failed: {err}"));
        assert!(msg.contains("thieving"), "{pattern}: {msg}");

        let b = e.board().unwrap();
        let gen_obj = b
            .generated
            .iter()
            .find(|g| g.kind == "thieving")
            .expect("thieving generated object must exist");
        assert!(!gen_obj.members.is_empty(), "{pattern}: expected non-empty members");

        // Every member has no net and lies inside [2, 28] x [2, 18].
        for uuid in &gen_obj.members {
            if let Some(z) = b.zones.iter().find(|z| z.uuid == *uuid) {
                assert!(z.net.is_none(), "thieving zone must have no net");
                assert!(!z.fills.is_empty(), "thieving zone must have fills");
                for (l, ring) in z.fills.iter() {
                    assert_eq!(*l, LayerId::F_CU);
                    for pt in ring {
                        assert!(pt.x >= mm_f64(2.0) && pt.x <= mm_f64(28.0));
                        assert!(pt.y >= mm_f64(2.0) && pt.y <= mm_f64(18.0));
                    }
                }
            } else if let Some(t) = b.tracks.iter().find(|t| t.uuid == *uuid) {
                assert!(t.net.is_none(), "thieving track must have no net");
                assert_eq!(t.layer, LayerId::F_CU);
                let (a, c) = t.endpoints();
                let r = t.width / 2;
                assert!(a.x - r >= mm_f64(2.0) && c.x + r <= mm_f64(28.0));
                assert!(a.y - r >= mm_f64(2.0) && c.y + r <= mm_f64(18.0));
            } else {
                panic!("unknown thieving member {uuid}");
            }
        }

        // 0 DRC violations (clearance, edge clearance, isolated_copper, track_dangling, etc.).
        let idx = ticad_geom::CopperIndex::build(b);
        let drc = ticad_drc::run(b, &idx, &ticad_drc::DrcOptions::default());
        assert!(
            drc.is_empty(),
            "{pattern}: expected 0 DRC violations, got: {:?}",
            drc.iter().map(|v| (&v.kind, &v.rule)).collect::<Vec<_>>()
        );

        // 1) Route a second parallel track on F.Cu through the real route command path (emits Op::AddTrack).
        let existing_clk_tracks: std::collections::HashSet<String> = e
            .board()
            .unwrap()
            .tracks
            .iter()
            .filter(|t| t.layer == LayerId::F_CU)
            .map(|t| t.uuid.clone())
            .collect();
        let members_before = gen_obj.members.clone();
        e.route_begin("15,3", Some("F.Cu"), None, Some("CLK")).unwrap();
        e.route_to(15.5, 5.5).unwrap();
        e.route_to(15.0, 8.0).unwrap();
        e.route_commit().unwrap();
        let b2 = e.board().unwrap();
        let gen2 = b2
            .generated
            .iter()
            .find(|g| g.kind == "thieving")
            .expect("thieving generated object must still exist");
        assert_ne!(
            gen2.members, members_before,
            "{pattern}: thieving must regenerate when route_commit adds a track"
        );
        let idx2 = ticad_geom::CopperIndex::build(b2);
        let drc2 = ticad_drc::run(b2, &idx2, &ticad_drc::DrcOptions::default());
        assert!(
            drc2.is_empty(),
            "{pattern} after route_commit: expected 0 DRC violations, got: {:?}",
            drc2.iter().map(|v| (&v.kind, &v.rule)).collect::<Vec<_>>()
        );

        // 2) Flip footprint R1 from B.Cu onto F.Cu (emits Op::FlipFootprint).
        let members_before_flip = gen2.members.clone();
        e.apply(vec![Op::FlipFootprint {
            reference: "R1".into(),
            axis: FlipAxis::LeftRight,
        }])
        .unwrap();
        let b3 = e.board().unwrap();
        let gen3 = b3
            .generated
            .iter()
            .find(|g| g.kind == "thieving")
            .expect("thieving generated object must still exist");
        assert_ne!(
            gen3.members, members_before_flip,
            "{pattern}: thieving must regenerate when FlipFootprint moves SMD pad onto F.Cu"
        );
        let idx3 = ticad_geom::CopperIndex::build(b3);
        let drc3 = ticad_drc::run(b3, &idx3, &ticad_drc::DrcOptions::default());
        assert!(
            drc3.is_empty(),
            "{pattern} after FlipFootprint: expected 0 DRC violations, got: {:?}",
            drc3.iter().map(|v| (&v.kind, &v.rule)).collect::<Vec<_>>()
        );

        // 3) Rip up net CLK via Op::RemoveTrack / Op::RemoveVia (as rip_net does). Loop removal
        // may have replaced the old F.Cu CLK track with the routed one, so removing only the
        // routed tracks would leave the vias dangling; rip the whole net instead.
        assert!(
            b3.tracks.iter().any(|t| t.layer == LayerId::F_CU
                && b3.net_name(t.net) == "CLK"
                && !existing_clk_tracks.contains(&t.uuid)),
            "routed CLK tracks must exist"
        );
        let mut remove_ops: Vec<Op> = b3
            .tracks
            .iter()
            .filter(|t| b3.net_name(t.net) == "CLK")
            .map(|t| Op::RemoveTrack { uuid: t.uuid.clone() })
            .collect();
        remove_ops.extend(
            b3.vias
                .iter()
                .filter(|v| b3.net_name(v.net) == "CLK")
                .map(|v| Op::RemoveVia { uuid: v.uuid.clone() }),
        );
        let members_before_remove = gen3.members.clone();
        e.apply(remove_ops).unwrap();
        let b4 = e.board().unwrap();
        let gen4 = b4
            .generated
            .iter()
            .find(|g| g.kind == "thieving")
            .expect("thieving generated object must still exist");
        assert_ne!(
            gen4.members, members_before_remove,
            "{pattern}: thieving must regenerate when RemoveTrack deletes routed copper"
        );
        let idx4 = ticad_geom::CopperIndex::build(b4);
        let drc4 = ticad_drc::run(b4, &idx4, &ticad_drc::DrcOptions::default());
        assert!(
            drc4.is_empty(),
            "{pattern} after RemoveTrack: expected 0 DRC violations, got: {:?}",
            drc4.iter().map(|v| (&v.kind, &v.rule)).collect::<Vec<_>>()
        );

        // Undo back to before thieving restores byte-identical board.
        e.undo().unwrap();
        e.undo().unwrap();
        e.undo().unwrap();
        e.undo().unwrap();
        e.save(None).unwrap();
        assert_eq!(std::fs::read(dir.0.join("board.kicad_pcb")).unwrap(), before_bytes);
    }
}

#[test]
fn add_zone_over_thieving_refills_cleanly_without_pockmarks() {
    let (_dir, mut e) = new_board("zone_over_thiev", 30.0, 20.0);
    add_connected_track(&mut e, 14.0, 10.0, 16.0, 10.0, "GND");

    e.add_thieving(
        "2,2,28,18",
        "F.Cu",
        "dots",
        mm_f64(0.6),
        mm_f64(2.0),
        mm_f64(0.4),
    )
    .unwrap();

    let zone_settings = ZoneSettings::parse(&["name=GND_POUR", "connect=solid"]).unwrap();
    e.add_zone(
        Some("GND"),
        &["F.Cu".into()],
        Some(Outline::Rect {
            x0: 10.0,
            y0: 4.0,
            x1: 26.0,
            y1: 16.0,
            r: 0.0,
        }),
        &zone_settings,
    )
    .unwrap();

    let b = e.board().unwrap();
    let pour = b
        .zones
        .iter()
        .find(|z| z.name == "GND_POUR")
        .expect("GND_POUR zone must exist");
    assert_eq!(
        pour.fills.len(),
        1,
        "GND_POUR must fill as a single solid polygon without pockmark holes from removed thieving dots, got {} polygons",
        pour.fills.len()
    );
    assert!(
        pour.fills[0].1.len() < 100,
        "GND_POUR must not contain keyhole pockmark vertices from removed thieving dots, got {} vertices",
        pour.fills[0].1.len()
    );

    let idx = ticad_geom::CopperIndex::build(b);
    let drc = ticad_drc::run(b, &idx, &ticad_drc::DrcOptions::default());
    assert!(
        drc.is_empty(),
        "expected 0 DRC violations, got: {:?}",
        drc.iter().take(5).map(|v| (&v.kind, &v.rule, &v.items, v.pos)).collect::<Vec<_>>()
    );
}

// req: REQ_RTE_149
#[test]
fn req_rte_149_degassing_voids_added_and_zone_stays_connected() {
    for degas_spec in ["circle,0.8,2.5", "square,0.8,2.5"] {
        let (dir, mut e) = new_board("degas", 30.0, 20.0);
        // Add a via on GND inside the zone so the zone is connected.
        add_connected_track(&mut e, 5.0, 10.0, 8.0, 10.0, "GND");

        // First add a solid zone without degassing to measure solid area.
        let solid_settings = ZoneSettings::parse(&["name=Z", "connect=solid"]).unwrap();
        e.add_zone(
            Some("GND"),
            &["F.Cu".into()],
            Some(Outline::Rect { x0: 2.0, y0: 2.0, x1: 28.0, y1: 18.0, r: 0.0 }),
            &solid_settings,
        )
        .unwrap();
        let solid_area: f64 = e.board().unwrap().zones[0]
            .fills
            .iter()
            .map(|(_, pts)| poly_area_mm2(pts))
            .sum();

        // Now enable degassing via zone.set / ZoneSettings.
        let degas_arg = format!("degassing={degas_spec}");
        let degas_settings = ZoneSettings::parse(&[&degas_arg]).unwrap();
        e.set_zone("Z", &degas_settings).unwrap();

        let b = e.board().unwrap();
        let z = &b.zones[0];
        assert!(b.zone_degassing.contains_key(&z.uuid), "zone_degassing must be recorded");
        assert!(!z.fills.is_empty(), "degassed zone must still be filled");

        let degas_area: f64 = z.fills.iter().map(|(_, pts)| poly_area_mm2(pts)).sum();
        assert!(
            degas_area < solid_area - 1.0,
            "{degas_spec}: degassing voids must reduce filled copper area (solid={solid_area:.2}, degas={degas_area:.2})"
        );

        // Save and reload preserves zone_degassing.
        let degas_saved = b.zone_degassing.clone();
        e.save(None).unwrap();
        let path = dir.0.join("board.kicad_pcb");
        let mut e2 = Engine::new();
        e2.open(&path).unwrap();
        assert_eq!(e2.board().unwrap().zone_degassing, degas_saved);

        // Zone stays connected with 0 DRC violations (0 isolated_copper, 0 clearance).
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let drc = ticad_drc::run(b, &idx, &ticad_drc::DrcOptions::default());
        assert!(
            drc.is_empty(),
            "{degas_spec}: expected 0 DRC violations, got: {:?}",
            drc.iter().map(|v| (&v.kind, &v.rule)).collect::<Vec<_>>()
        );
    }
}
