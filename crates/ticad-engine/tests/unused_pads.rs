//! T2.487: Unused-layer pad removal (REQ_RTE_105, REQ_LIB_030).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_geom::prim::pt_in_poly;
use ticad_geom::{ItemRef, P};
use ticad_model::board::{NetId, Pad, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection};
use ticad_model::font::FontDb;
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights, MountType};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Drill, DrillInfo, Item};
use ticad_render::scene::{build_layers, SceneLayer};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_unused_pads_{}_{}_{}",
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

fn new_4layer_board(tag: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(&path, 4, &[], None).unwrap();
    (dir, e)
}

fn make_via(pos: Point, unused: UnusedLayers, uuid: &str) -> Via {
    Via {
        pos,
        size: mm_f64(1.0),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused,
        padstack: Padstack::default(),
        uuid: uuid.into(),
        drill_info: DrillInfo::default(),
    }
}

fn make_thru_pad(pos: Point, unused: UnusedLayers, uuid: &str) -> Pad {
    Pad {
        number: "1".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (mm_f64(1.6), mm_f64(1.6)),
        drill: Some(Drill {
            size: (mm_f64(0.8), mm_f64(0.8)),
            offset: Point::ZERO,
            info: DrillInfo::default(),
        }),
        layers: {
            let mut s = LayerSet::all_copper();
            s.insert(LayerId::F_MASK);
            s.insert(LayerId::B_MASK);
            s
        },
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused,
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
        uuid: uuid.into(),
    }
}

fn make_fp(pos: Point, pads: Vec<Pad>, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:FP".into(),
        reference: "U1".into(),
        value: "VAL".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs { mount: MountType::ThroughHole, ..Default::default() },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        overrides: FootprintOverrides::default(),
        heights: Heights::default(),
        embed_orientation: None,
        component_class: Vec::new(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: uuid.into(),
    }
}

fn make_track(a: Point, b: Point, layer: LayerId, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: mm_f64(0.25),
        layer,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.into(),
    }
}

// req: REQ_RTE_105
#[test]
fn req_rte_105_unconnected_inner_pad_removed_in_each_of_three_modes() {
    let (_dir, mut e) = new_4layer_board("three_modes");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let pad_pos = Point::new(mm_f64(20.0), mm_f64(10.0));

    // Connected on F.Cu and In2.Cu; unconnected on In1.Cu and B.Cu.
    e.apply(vec![
        Op::Add(Item::Via(make_via(via_pos, UnusedLayers::default(), "via-1"))),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Footprint(make_fp(
            Point::ZERO,
            vec![make_thru_pad(pad_pos, UnusedLayers::default(), "pad-1")],
            "fp-1",
        ))),
        Op::SetPadNet { reference: "U1".into(), pad: "1".into(), net: "SIG".into() },
        Op::Add(Item::Track(make_track(via_pos, Point::new(mm_f64(15.0), mm_f64(10.0)), LayerId::F_CU, "t-via-f"))),
        Op::SetNet { uuid: "t-via-f".into(), net: "SIG".into() },
        Op::Add(Item::Track(make_track(via_pos, Point::new(mm_f64(15.0), mm_f64(10.0)), LayerId::inner(2), "t-via-in2"))),
        Op::SetNet { uuid: "t-via-in2".into(), net: "SIG".into() },
        Op::Add(Item::Track(make_track(pad_pos, Point::new(mm_f64(25.0), mm_f64(10.0)), LayerId::F_CU, "t-pad-f"))),
        Op::SetNet { uuid: "t-pad-f".into(), net: "SIG".into() },
        Op::Add(Item::Track(make_track(pad_pos, Point::new(mm_f64(25.0), mm_f64(10.0)), LayerId::inner(2), "t-pad-in2"))),
        Op::SetNet { uuid: "t-pad-in2".into(), net: "SIG".into() },
    ])
    .unwrap();

    let all_cu = [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU];

    // Mode 1: keep all (remove = false, keep_end_layers = false)
    {
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        for &l in &all_cu {
            assert!(ticad_conn::copper_on(b, ItemRef::Via(0), l, Some(&conn)), "keep_all via on {l:?}");
            assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, l, Some(&conn)), "keep_all pad on {l:?}");
        }
    }

    // Mode 2: keep start and end layers (remove = true, keep_end_layers = true)
    {
        let b = e.board().unwrap();
        let mut v = b.vias[0].clone();
        v.unused = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
        let mut p = b.footprints[0].pads[0].clone();
        p.unused = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
        e.apply(vec![Op::Replace(Item::Via(v)), Op::Replace(Item::Pad(p))]).unwrap();

        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::F_CU, Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(2), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::B_CU, Some(&conn)));

        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::F_CU, Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::inner(2), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::B_CU, Some(&conn)));

        // Verify renderer and Gerber writer reflect copper_on (In1.Cu has no via/pad copper; B.Cu does).
        let fonts = FontDb::none();
        let only: BTreeSet<SceneLayer> = [SceneLayer::Board(LayerId::inner(1)), SceneLayer::Board(LayerId::B_CU)].into_iter().collect();
        let layers = build_layers(b, &fonts, Some(&only));
        assert!(layers.get(&SceneLayer::Board(LayerId::inner(1))).is_none_or(|g| g.caps.is_empty() && g.tris.is_empty()));
        assert!(!layers.get(&SceneLayer::Board(LayerId::B_CU)).unwrap().caps.is_empty());

        let g_in1 = ticad_fab::gerber_layer(b, LayerId::inner(1), "in1");
        let g_b = ticad_fab::gerber_layer(b, LayerId::B_CU, "b");
        assert!(!g_in1.contains("D03*"), "In1.Cu Gerber must not flash unconnected removed pads/vias");
        assert!(g_b.contains("D03*"), "B.Cu Gerber must flash kept end-layer pads/vias");
    }

    // Mode 3: remove all (remove = true, keep_end_layers = false)
    {
        let b = e.board().unwrap();
        let mut v = b.vias[0].clone();
        v.unused = UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY };
        let mut p = b.footprints[0].pads[0].clone();
        p.unused = UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY };
        e.apply(vec![Op::Replace(Item::Via(v)), Op::Replace(Item::Pad(p))]).unwrap();

        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::F_CU, Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(2), Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::B_CU, Some(&conn)));

        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::F_CU, Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::inner(2), Some(&conn)));
        assert!(!ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::B_CU, Some(&conn)));

        let g_b = ticad_fab::gerber_layer(b, LayerId::B_CU, "b");
        assert!(!g_b.contains("D03*"), "B.Cu Gerber must not flash unconnected pad/via in remove_all mode");
    }
}

// req: REQ_LIB_030
#[test]
fn req_lib_030_mode_selectable_per_pad_and_globally() {
    let (_dir, mut e) = new_4layer_board("per_pad_and_global");
    let v1_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let v2_pos = Point::new(mm_f64(15.0), mm_f64(10.0));
    let p1_pos = Point::new(mm_f64(20.0), mm_f64(10.0));
    let p2_pos = Point::new(mm_f64(25.0), mm_f64(10.0));

    let mut p2 = make_thru_pad(p2_pos, UnusedLayers::default(), "pad-2");
    p2.number = "2".into();
    e.apply(vec![
        Op::Add(Item::Via(make_via(v1_pos, UnusedLayers::default(), "via-1"))),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Via(make_via(v2_pos, UnusedLayers::default(), "via-2"))),
        Op::SetNet { uuid: "via-2".into(), net: "SIG".into() },
        Op::Add(Item::Footprint(make_fp(
            Point::ZERO,
            vec![
                make_thru_pad(p1_pos, UnusedLayers::default(), "pad-1"),
                p2,
            ],
            "fp-1",
        ))),
        Op::SetPadNet { reference: "U1".into(), pad: "1".into(), net: "SIG".into() },
        Op::SetPadNet { reference: "U1".into(), pad: "2".into(), net: "SIG".into() },
    ])
    .unwrap();

    // Per-pad selection: set only pad-1 to remove_all.
    let mut p1 = e.board().unwrap().footprints[0].pads[0].clone();
    p1.unused = UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY };
    e.apply(vec![Op::Replace(Item::Pad(p1))]).unwrap();

    {
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        assert!(!ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 1 }, LayerId::inner(1), Some(&conn)));
        assert!(ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)));
    }

    // Global selection: set all vias and through-hole pads to keep_end_layers.
    let ops: Vec<Op> = {
        let b = e.board().unwrap();
        let mut out = Vec::new();
        for v in b.vias.iter() {
            let mut next = v.clone();
            next.unused.remove = true;
            next.unused.keep_end_layers = true;
            out.push(Op::Replace(Item::Via(next)));
        }
        for f in b.footprints.iter() {
            for p in &f.pads {
                if p.kind == PadKind::ThruHole {
                    let mut next = p.clone();
                    next.unused.remove = true;
                    next.unused.keep_end_layers = true;
                    out.push(Op::Replace(Item::Pad(next)));
                }
            }
        }
        out
    };
    e.apply(ops).unwrap();

    {
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let conn = ticad_conn::compute(b, &idx);
        for vi in 0..2 {
            assert!(!ticad_conn::copper_on(b, ItemRef::Via(vi), LayerId::inner(1), Some(&conn)));
            assert!(ticad_conn::copper_on(b, ItemRef::Via(vi), LayerId::F_CU, Some(&conn)));
        }
        for pi in 0..2 {
            assert!(!ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: pi }, LayerId::inner(1), Some(&conn)));
            assert!(ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: pi }, LayerId::B_CU, Some(&conn)));
        }
    }

    // Undo restores the per-pad state in one step.
    e.undo().unwrap();
    let b = e.board().unwrap();
    assert!(b.footprints[0].pads[0].unused.remove);
    assert!(!b.footprints[0].pads[1].unused.remove);
    assert!(!b.vias[0].unused.remove);
}

#[test]
fn clearance_measured_to_hole_where_annulus_removed() {
    let (_dir, mut e) = new_4layer_board("clearance_to_hole");
    // Via at (10, 10): 1.0mm pad (r=0.5mm), 0.4mm drill (r=0.2mm).
    // Track of OTHER net on In1.Cu passes at y = 10.60mm with width 0.20mm (edge at y = 10.50mm).
    // - To annulus (r=0.50mm): gap is 0.00mm -> clearance violation (< 0.20mm).
    // - To hole (r=0.20mm): gap is 0.30mm -> clean (>= 0.20mm)!
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.60)),
        Point::new(mm_f64(15.0), mm_f64(10.60)),
        LayerId::inner(1),
        "t-other",
    );
    let mut track = track;
    track.width = mm_f64(0.20);
    e.apply(vec![
        Op::Add(Item::Via(make_via(via_pos, UnusedLayers::default(), "via-1"))),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(track)),
        Op::SetNet { uuid: "t-other".into(), net: "OTHER".into() },
    ])
    .unwrap();

    // With keep_all, In1.Cu has the 1.0mm annulus -> clearance violation on In1.Cu.
    {
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let vs: Vec<_> = ticad_drc::copper_clearance(b, &idx, &Default::default())
            .into_iter()
            .filter(|v| v.layer == Some(LayerId::inner(1)))
            .collect();
        assert!(!vs.is_empty(), "expected clearance violation against kept annulus on In1.Cu");
    }

    // With remove_all (or keep_end_layers), In1.Cu annulus is removed -> clean!
    let mut v = e.board().unwrap().vias[0].clone();
    v.unused = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    e.apply(vec![Op::Replace(Item::Via(v))]).unwrap();

    {
        let b = e.board().unwrap();
        let idx = ticad_geom::CopperIndex::build(b);
        let vs: Vec<_> = ticad_drc::copper_clearance(b, &idx, &Default::default())
            .into_iter()
            .filter(|v| v.layer == Some(LayerId::inner(1)))
            .collect();
        assert!(vs.is_empty(), "expected no clearance violation on In1.Cu when annulus is removed, got {vs:?}");
    }

    // Also verify zone fill knocks out around the hole (not the removed annulus) on In1.Cu.
    let other_net = e.board().unwrap().net("OTHER").unwrap();
    let z = Zone {
        net: other_net,
        layers: LayerSet::single(LayerId::inner(1)),
        name: "Z1".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(mm_f64(8.0), mm_f64(8.0)),
            Point::new(mm_f64(12.0), mm_f64(8.0)),
            Point::new(mm_f64(12.0), mm_f64(12.0)),
            Point::new(mm_f64(8.0), mm_f64(12.0)),
        ]],
        fills: Default::default(),
        clearance: mm_f64(0.2),
        min_thickness: mm_f64(0.1),
        thermal_gap: mm_f64(0.2),
        thermal_bridge_width: mm_f64(0.2),
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "zone-1".into(),
    };
    e.apply(vec![Op::Add(Item::Zone(z))]).unwrap();
    let b = e.board().unwrap();
    let (fills, _) = ticad_zone::fill_all(b);
    // Point at (10.48, 10.0) is inside the 0.50mm annulus radius, but outside hole_radius (0.20mm) + hole_clearance (0.25mm) = 0.45mm.
    // So the zone fill must cover (10.48, 10.0) when the annulus is removed!
    let probe = P::from(Point::new(mm_f64(10.48), mm_f64(10.0)));
    let in_fill = fills[0].iter().any(|(l, pts)| {
        let p_pts: Vec<P> = pts.iter().map(|pt| P::from(*pt)).collect();
        *l == LayerId::inner(1) && pt_in_poly(probe, &p_pts)
    });
    assert!(in_fill, "zone fill should extend to hole clearance when inner annulus is removed");
}

#[test]
fn split_flash_and_copper_on_agree_when_track_overlaps_annulus() {
    let (_dir, mut e) = new_4layer_board("split_flash_agree");
    // Via at (10, 10): 0.6mm pad (r=0.30mm), 0.3mm drill (r=0.15mm), remove_all.
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu ending 0.35mm from centre with width 0.25mm:
    // copper reaches 0.35 - 0.125 = 0.225mm (overlaps the 0.30mm annulus, but is clear of the
    // 0.15mm drill radius). Under KiCad 10's hole-contact rule, this does NOT flash the annulus.
    let mut sig_track = make_track(
        Point::new(mm_f64(10.35), mm_f64(10.0)),
        Point::new(mm_f64(15.0), mm_f64(10.0)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.25);

    // Other-net track on In1.Cu passing at y = 10.50mm with width 0.20mm (edge at 10.40mm):
    // gap to 0.15mm drill is 0.25mm (>= 0.25mm hole clearance), and no annulus is flashed -> no DRC violation.
    let mut other_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.50)),
        Point::new(mm_f64(15.0), mm_f64(10.50)),
        LayerId::inner(1),
        "t-other",
    );
    other_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
        Op::Add(Item::Track(other_track)),
        Op::SetNet { uuid: "t-other".into(), net: "OTHER".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        !ticad_conn::copper_on(b, ticad_geom::ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be false when same-net track overlaps only annulus and misses drill"
    );
    let via_in1_flash = idx
        .items
        .iter()
        .any(|it| it.item == ticad_geom::ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    let via_in1_hole = idx
        .items
        .iter()
        .any(|it| it.item == ticad_geom::ItemRef::Via(0) && it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(!via_in1_flash, "CopperIndex must not emit a flash item for Via(0) on In1.Cu");
    assert!(via_in1_hole, "CopperIndex must emit a hole_only item for Via(0) on In1.Cu");

    let vs: Vec<_> = ticad_drc::copper_clearance(b, &idx, &Default::default())
        .into_iter()
        .filter(|v| v.layer == Some(LayerId::inner(1)) && v.item_uuids.iter().any(|u| u == "via-1"))
        .collect();
    assert!(vs.is_empty(), "DRC must not report clearance violation against via-1 when annulus is not flashed, got {vs:?}");

    let gbr = ticad_fab::gerber_layer(b, LayerId::inner(1), "in1");
    assert!(!gbr.contains("X10000000Y-10000000D03*"), "Gerber must not flash the via annulus on In1.Cu");
}

#[test]
fn split_flash_and_copper_on_agree_when_track_reaches_drill() {
    let (_dir, mut e) = new_4layer_board("split_flash_reaches_drill");
    // Via at (10, 10): 0.6mm pad (r=0.30mm), 0.3mm drill (r=0.15mm), remove_all.
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu ending 0.25mm from centre with width 0.25mm:
    // copper reaches 0.25 - 0.125 = 0.125mm, inside the 0.15mm drill radius -> flashed.
    let mut sig_track = make_track(
        Point::new(mm_f64(10.25), mm_f64(10.0)),
        Point::new(mm_f64(15.0), mm_f64(10.0)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.25);

    // Other-net track on In1.Cu passing at y = 10.50mm with width 0.20mm (edge at 10.40mm):
    // gap to 0.30mm flashed annulus is 0.10mm < 0.20mm clearance -> must trigger DRC violation.
    let mut other_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.50)),
        Point::new(mm_f64(15.0), mm_f64(10.50)),
        LayerId::inner(1),
        "t-other",
    );
    other_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
        Op::Add(Item::Track(other_track)),
        Op::SetNet { uuid: "t-other".into(), net: "OTHER".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        ticad_conn::copper_on(b, ticad_geom::ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be true when same-net track copper reaches via drill"
    );
    let via_in1_flash = idx
        .items
        .iter()
        .any(|it| it.item == ticad_geom::ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    let via_in1_hole = idx
        .items
        .iter()
        .any(|it| it.item == ticad_geom::ItemRef::Via(0) && it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(via_in1_flash, "CopperIndex must emit a flash item for Via(0) on In1.Cu");
    assert!(!via_in1_hole, "CopperIndex must not emit a hole_only item for Via(0) on In1.Cu");

    let vs: Vec<_> = ticad_drc::copper_clearance(b, &idx, &Default::default())
        .into_iter()
        .filter(|v| v.layer == Some(LayerId::inner(1)) && v.item_uuids.iter().any(|u| u == "via-1"))
        .collect();
    assert!(!vs.is_empty(), "DRC must report clearance violation against the flashed annulus on In1.Cu");

    let gbr = ticad_fab::gerber_layer(b, LayerId::inner(1), "in1");
    assert!(gbr.contains("X10000000Y-10000000D03*"), "Gerber must flash the via annulus on In1.Cu");
}

#[test]
fn same_net_zone_on_inner_layer_connects_remove_all_via() {
    let (_dir, mut e) = new_4layer_board("same_net_zone_via");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-gnd");
    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-gnd".into(), net: "GND".into() },
    ])
    .unwrap();

    let gnd_net = e.board().unwrap().net("GND").unwrap();
    let z = Zone {
        net: gnd_net,
        layers: LayerSet::single(LayerId::inner(1)),
        name: "GND_IN1".into(),
        priority: 0,
        outline: vec![vec![
            Point::new(mm_f64(5.0), mm_f64(5.0)),
            Point::new(mm_f64(15.0), mm_f64(5.0)),
            Point::new(mm_f64(15.0), mm_f64(15.0)),
            Point::new(mm_f64(5.0), mm_f64(15.0)),
        ]],
        fills: Default::default(),
        clearance: mm_f64(0.2),
        min_thickness: mm_f64(0.1),
        thermal_gap: mm_f64(0.2),
        thermal_bridge_width: mm_f64(0.2),
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-gnd".into(),
    };
    e.apply(vec![Op::Add(Item::Zone(z))]).unwrap();

    let (fills, _) = ticad_zone::fill_all(e.board().unwrap());
    e.apply(vec![Op::SetZoneFills { uuid: "zone-gnd".into(), fills: std::sync::Arc::new(fills.into_iter().next().unwrap()) }])
        .unwrap();

    let b = e.board().unwrap();
    let probe = P::from(via_pos);
    let in_fill = b.zones[0].fills.iter().any(|(l, pts)| {
        let p_pts: Vec<P> = pts.iter().map(|pt| P::from(*pt)).collect();
        *l == LayerId::inner(1) && pt_in_poly(probe, &p_pts)
    });
    assert!(in_fill, "same-net zone fill on In1.Cu must cover the remove_all via (no hole knockout)");

    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);
    assert!(
        ticad_conn::copper_on(b, ticad_geom::ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be true when via sits inside a same-net zone fill"
    );

    let gbr = ticad_fab::gerber_layer(b, LayerId::inner(1), "in1");
    assert!(gbr.contains("X10000000Y-10000000D03*"), "Gerber must flash the via annulus when connected to same-net zone");
}

#[test]
fn passing_track_through_via_centre_keeps_flash_and_connects() {
    let (_dir, mut e) = new_4layer_board("passing_track_centre");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu running straight through the via's centre without ending there.
    let mut sig_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.0)),
        Point::new(mm_f64(15.0), mm_f64(10.0)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be true when same-net track runs through via centre on In1.Cu"
    );
    let via_in1_flash = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(via_in1_flash, "CopperIndex must keep flash for Via(0) on In1.Cu");
    assert!(conn.ratsnest.is_empty(), "ticad-conn must see the net as connected (no ratsnest)");
}

#[test]
fn passing_track_beside_via_does_not_keep_flash() {
    let (_dir, mut e) = new_4layer_board("passing_track_beside");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu passing beside the via (y=10.30, width=0.20):
    // copper edge is at 10.20mm, overlapping the annulus (10.30mm) but clear of the 0.15mm drill radius (10.15mm).
    let mut sig_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.30)),
        Point::new(mm_f64(15.0), mm_f64(10.30)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        !ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be false when passing track misses via drill"
    );
    let via_in1_flash = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    let via_in1_hole = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(!via_in1_flash, "CopperIndex must not keep flash for Via(0) on In1.Cu");
    assert!(via_in1_hole, "CopperIndex must emit hole_only for Via(0) on In1.Cu");
}

#[test]
fn passing_track_overlapping_drill_keeps_flash() {
    let (_dir, mut e) = new_4layer_board("passing_track_drill");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(via_pos, UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY }, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu passing at y=10.20 with width=0.20 (edge at 10.10mm < 10.15mm drill radius).
    let mut sig_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.20)),
        Point::new(mm_f64(15.0), mm_f64(10.20)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "copper_on must be true when passing track overlaps via drill on In1.Cu"
    );
    let via_in1_flash = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    let via_in1_hole = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(via_in1_flash, "CopperIndex must keep flash for Via(0) on In1.Cu");
    assert!(!via_in1_hole, "CopperIndex must not emit hole_only for Via(0) on In1.Cu");
    assert!(conn.ratsnest.is_empty(), "ticad-conn must see the net as connected (no ratsnest)");
}

#[test]
fn overlapping_same_net_vias_without_tracks_flash_inner_layers() {
    let (_dir, mut e) = new_4layer_board("overlapping_vias");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut v1 = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u.clone(), "via-1");
    v1.size = mm_f64(0.6);
    v1.drill = mm_f64(0.3);
    let mut v2 = make_via(Point::new(mm_f64(10.5), mm_f64(10.0)), u, "via-2");
    v2.size = mm_f64(0.6);
    v2.drill = mm_f64(0.3);

    e.apply(vec![
        Op::Add(Item::Via(v1)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Via(v2)),
        Op::SetNet { uuid: "via-2".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for vi in 0..2 {
        for l in [LayerId::inner(1), LayerId::inner(2)] {
            assert!(
                ticad_conn::copper_on(b, ItemRef::Via(vi), l, Some(&conn)),
                "overlapping same-net via {vi} must be flashed on {l:?}"
            );
        }
    }
}

#[test]
fn via_overlapping_pad_copper_on_fcu_flashes_inner_layers() {
    let (_dir, mut e) = new_4layer_board("via_pad_fcu_overlap");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut via = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u.clone(), "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    let mut pad = make_thru_pad(Point::new(mm_f64(10.7), mm_f64(10.0)), u, "pad-1");
    pad.size = (mm_f64(1.0), mm_f64(1.0));
    if let Some(d) = &mut pad.drill {
        d.size = (mm_f64(0.6), mm_f64(0.6));
    }
    let fp = make_fp(Point::ZERO, vec![pad], "fp-1");

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Footprint(fp)),
        Op::SetPadNet { reference: "U1".into(), pad: "1".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for l in [LayerId::inner(1), LayerId::inner(2)] {
        assert!(
            ticad_conn::copper_on(b, ItemRef::Via(0), l, Some(&conn)),
            "via overlapping pad on F.Cu must be flashed on {l:?}"
        );
        assert!(
            ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, l, Some(&conn)),
            "pad overlapping via on F.Cu must be flashed on {l:?}"
        );
    }
}

#[test]
fn pad_and_via_joined_only_by_fcu_track_do_not_flash_inner_layers() {
    let (_dir, mut e) = new_4layer_board("pad_via_fcu_track");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut via = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u.clone(), "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    let mut pad = make_thru_pad(Point::new(mm_f64(15.0), mm_f64(10.0)), u, "pad-1");
    pad.size = (mm_f64(1.0), mm_f64(1.0));
    if let Some(d) = &mut pad.drill {
        d.size = (mm_f64(0.6), mm_f64(0.6));
    }
    let fp = make_fp(Point::ZERO, vec![pad], "fp-1");

    let mut fcu_track = make_track(
        Point::new(mm_f64(10.0), mm_f64(10.0)),
        Point::new(mm_f64(15.0), mm_f64(10.0)),
        LayerId::F_CU,
        "t-fcu",
    );
    fcu_track.width = mm_f64(0.25);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Footprint(fp)),
        Op::SetPadNet { reference: "U1".into(), pad: "1".into(), net: "SIG".into() },
        Op::Add(Item::Track(fcu_track)),
        Op::SetNet { uuid: "t-fcu".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for l in [LayerId::inner(1), LayerId::inner(2)] {
        assert!(
            !ticad_conn::copper_on(b, ItemRef::Via(0), l, Some(&conn)),
            "via joined only by F.Cu track must not be flashed on {l:?}"
        );
        assert!(
            !ticad_conn::copper_on(b, ItemRef::Pad { fp: 0, pad: 0 }, l, Some(&conn)),
            "pad joined only by F.Cu track must not be flashed on {l:?}"
        );
    }
}

#[test]
fn smd_pad_on_fcu_with_via_inside_does_not_flash_inner_layers() {
    let (_dir, mut e) = new_4layer_board("smd_pad_via_inside");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut via = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u, "via-1");
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    let mut smd = make_thru_pad(Point::new(mm_f64(10.0), mm_f64(10.0)), UnusedLayers::default(), "smd-1");
    smd.kind = PadKind::Smd;
    smd.drill = None;
    smd.size = (mm_f64(2.0), mm_f64(2.0));
    smd.layers = {
        let mut s = LayerSet::EMPTY;
        s.insert(LayerId::F_CU);
        s.insert(LayerId::F_PASTE);
        s.insert(LayerId::F_MASK);
        s
    };
    let fp = make_fp(Point::ZERO, vec![smd], "fp-1");

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Footprint(fp)),
        Op::SetPadNet { reference: "U1".into(), pad: "1".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for l in [LayerId::inner(1), LayerId::inner(2)] {
        assert!(
            !ticad_conn::copper_on(b, ItemRef::Via(0), l, Some(&conn)),
            "via inside F.Cu SMD pad must not be flashed on {l:?}"
        );
        let has_flash = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && !it.hole_only && it.layers.contains(l));
        assert!(!has_flash, "CopperIndex must not emit flash for Via(0) on {l:?}");
    }
}

#[test]
fn zone_forced_via_does_not_flash_nearby_same_net_via() {
    let (_dir, mut e) = new_4layer_board("zone_forced_nearby_via");
    let mut zc = LayerSet::EMPTY;
    zc.insert(LayerId::inner(1));
    let mut via_a = make_via(
        Point::new(mm_f64(10.0), mm_f64(10.0)),
        UnusedLayers { remove: true, keep_end_layers: false, zone_connections: zc },
        "via-a",
    );
    via_a.size = mm_f64(0.6);
    via_a.drill = mm_f64(0.3);

    let mut via_b = make_via(
        Point::new(mm_f64(10.4), mm_f64(10.0)),
        UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY },
        "via-b",
    );
    via_b.size = mm_f64(0.6);
    via_b.drill = mm_f64(0.3);

    e.apply(vec![
        Op::Add(Item::Via(via_a)),
        Op::SetNet { uuid: "via-a".into(), net: "SIG".into() },
        Op::Add(Item::Via(via_b)),
        Op::SetNet { uuid: "via-b".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for l in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        let expect_a = l == LayerId::inner(1);
        assert_eq!(
            ticad_conn::copper_on(b, ItemRef::Via(0), l, Some(&conn)),
            expect_a,
            "via A flash mismatch on {l:?}"
        );
        assert!(
            !ticad_conn::copper_on(b, ItemRef::Via(1), l, Some(&conn)),
            "via B must not be flashed on {l:?}"
        );
    }
}

#[test]
fn touching_same_net_vias_do_not_flash_inner_layers() {
    let (_dir, mut e) = new_4layer_board("touching_vias");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut v1 = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u.clone(), "via-1");
    v1.size = mm_f64(0.6);
    v1.drill = mm_f64(0.3);
    // Exactly touching: centres 0.6 mm apart (gap = 0 nm).
    let mut v2 = make_via(Point::new(mm_f64(10.6), mm_f64(10.0)), u, "via-2");
    v2.size = mm_f64(0.6);
    v2.drill = mm_f64(0.3);

    e.apply(vec![
        Op::Add(Item::Via(v1)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Via(v2)),
        Op::SetNet { uuid: "via-2".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for vi in 0..2 {
        for l in [LayerId::inner(1), LayerId::inner(2)] {
            assert!(
                !ticad_conn::copper_on(b, ItemRef::Via(vi), l, Some(&conn)),
                "touching same-net via {vi} must not be flashed on {l:?}"
            );
        }
    }
}

#[test]
fn one_nm_overlapping_same_net_vias_flash_inner_layers() {
    let (_dir, mut e) = new_4layer_board("one_nm_overlap_vias");
    let u = UnusedLayers { remove: true, keep_end_layers: true, zone_connections: LayerSet::EMPTY };
    let mut v1 = make_via(Point::new(mm_f64(10.0), mm_f64(10.0)), u.clone(), "via-1");
    v1.size = mm_f64(0.6);
    v1.drill = mm_f64(0.3);
    // Overlapping by 1 nm: centres 0.6 mm - 1 nm apart.
    let mut v2 = make_via(Point::new(mm_f64(10.6) - 1, mm_f64(10.0)), u, "via-2");
    v2.size = mm_f64(0.6);
    v2.drill = mm_f64(0.3);

    e.apply(vec![
        Op::Add(Item::Via(v1)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Via(v2)),
        Op::SetNet { uuid: "via-2".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    for vi in 0..2 {
        for l in [LayerId::inner(1), LayerId::inner(2)] {
            assert!(
                ticad_conn::copper_on(b, ItemRef::Via(vi), l, Some(&conn)),
                "1 nm overlapping same-net via {vi} must be flashed on {l:?}"
            );
        }
    }
}

#[test]
fn track_edge_exactly_on_drill_radius_does_not_flash_inner_layer() {
    let (_dir, mut e) = new_4layer_board("track_touch_drill");
    let via_pos = Point::new(mm_f64(10.0), mm_f64(10.0));
    let mut via = make_via(
        via_pos,
        UnusedLayers { remove: true, keep_end_layers: false, zone_connections: LayerSet::EMPTY },
        "via-1",
    );
    via.size = mm_f64(0.6);
    via.drill = mm_f64(0.3);

    // Same-net track on In1.Cu at y = 10.25 mm with width = 0.20 mm:
    // bottom edge is at y = 10.15 mm = exact drill radius (0 nm overlap).
    let mut sig_track = make_track(
        Point::new(mm_f64(5.0), mm_f64(10.25)),
        Point::new(mm_f64(15.0), mm_f64(10.25)),
        LayerId::inner(1),
        "t-sig",
    );
    sig_track.width = mm_f64(0.20);

    e.apply(vec![
        Op::Add(Item::Via(via)),
        Op::SetNet { uuid: "via-1".into(), net: "SIG".into() },
        Op::Add(Item::Track(sig_track)),
        Op::SetNet { uuid: "t-sig".into(), net: "SIG".into() },
    ])
    .unwrap();

    let b = e.board().unwrap();
    let idx = ticad_geom::CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);

    assert!(
        !ticad_conn::copper_on(b, ItemRef::Via(0), LayerId::inner(1), Some(&conn)),
        "track whose edge lies exactly on the drill radius must not flash In1.Cu"
    );
    let via_in1_flash = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && !it.hole_only && it.layers.contains(LayerId::inner(1)));
    let via_in1_hole = idx.items.iter().any(|it| it.item == ItemRef::Via(0) && it.hole_only && it.layers.contains(LayerId::inner(1)));
    assert!(!via_in1_flash, "CopperIndex must not keep flash for Via(0) on In1.Cu");
    assert!(via_in1_hole, "CopperIndex must emit hole_only for Via(0) on In1.Cu");
}
