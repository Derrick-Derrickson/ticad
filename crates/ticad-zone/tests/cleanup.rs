//! Island removal (REQ_RTE_140) and minimum-width opening (REQ_RTE_141) in zone fills.

use std::path::PathBuf;
use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::CopperIndex;
use ticad_model::board::{
    Board, Graphic, GraphicGeom, Keepout, LayerDef, NetId, Shape, Via, Zone, ZoneConnection,
};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{Nm, Point};
use ticad_zone::cleanup::{island_removal_mode, is_island, IslandRemovalMode};

const MM: i64 = 1_000_000;

fn rect_pts(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point> {
    let p = |x: i64, y: i64| Point { x, y };
    vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
}

fn make_zone(
    net: NetId,
    outline: Vec<Vec<Point>>,
    keepout: Option<Keepout>,
    min_thickness: Nm,
    island_removal: u8,
    min_island_area: f64,
    uuid: &str,
) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: uuid.into(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout,
        pad_connection: ZoneConnection::Full,
        island_removal,
        min_island_area,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

fn add_outline(b: &mut Board, x0: i64, y0: i64, x1: i64, y1: i64) {
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point { x: x0, y: y0 },
            b: Point { x: x1, y: y1 },
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "edge".into(),
    });
}

fn copper_keepout() -> Keepout {
    Keepout { copperpour: true, ..Default::default() }
}

fn via_at(net: NetId, x: i64, y: i64, uuid: &str) -> Via {
    Via {
        pos: Point { x, y },
        size: 800_000,
        drill: 400_000,
        net,
        layers: (LayerId::F_CU, LayerId::B_CU),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
        uuid: uuid.into(),
    }
}

fn fill_polys(fills: &[(LayerId, Vec<Point>)]) -> Polys {
    let rings: Vec<Vec<P>> = fills
        .iter()
        .filter(|(l, _)| *l == LayerId::F_CU)
        .map(|(_, pts)| pts.iter().map(|q| P::from(*q)).collect())
        .collect();
    Polys::from(rings)
}

fn poly_area_mm2(p: &Polys) -> f64 {
    p.rings().iter().map(|r| poly::ring_area(r)).sum::<f64>().abs() / 1e12
}

/// Board with one 20x10 mm zone split by two copper-pour keepouts into three isolated regions:
/// - left:  [0..8, 0..10]   (80 mm2) — connected to a VCC via at (4, 5)
/// - mid:   [10..15, 0..5]  (25 mm2) — isolated island (large)
/// - right: [17..19, 0..2]  (4 mm2)  — isolated island (small)
fn island_board(island_removal: u8, min_island_area: f64) -> Board {
    let mut b = Board::new();
    add_outline(&mut b, -2 * MM, -2 * MM, 22 * MM, 12 * MM);
    let vcc = b.intern_net("VCC");
    b.vias.push(via_at(vcc, 4 * MM, 5 * MM, "via-vcc"));
    b.zones.push(make_zone(
        vcc,
        vec![rect_pts(0, 0, 20 * MM, 10 * MM)],
        None,
        0,
        island_removal,
        min_island_area,
        "z-vcc",
    ));
    // Keepout 1 splits [0..8] from [10..20].
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(8 * MM, -MM, 10 * MM, 11 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-1",
    ));
    // Keepout 2 carves [10..20, 5..10] and [15..17, 0..5] and [19..20, 0..5] and [17..19, 2..5],
    // leaving [10..15, 0..5] (25 mm2) and [17..19, 0..2] (4 mm2).
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(10 * MM, 5 * MM, 21 * MM, 11 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-2",
    ));
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(15 * MM, -MM, 17 * MM, 6 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-3",
    ));
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(17 * MM, 2 * MM, 21 * MM, 6 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-4",
    ));
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(19 * MM, -MM, 21 * MM, 3 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-5",
    ));
    b
}

fn region_area_in(fill: &Polys, x0: i64, y0: i64, x1: i64, y1: i64) -> f64 {
    let box_p = Polys::ring(&rect_pts(x0, y0, x1, y1).into_iter().map(P::from).collect::<Vec<_>>());
    let inter = poly::intersection(fill.clone(), box_p, Rule::NonZero);
    poly_area_mm2(&inter)
}

// req: REQ_RTE_140
#[test]
fn req_rte_140_islands_removed_always_never_and_below_area_threshold() {
    // 1. Mode mapping matches Always (0), Never (1), BelowArea (2).
    assert_eq!(island_removal_mode(&island_board(0, 10.0).zones[0]), IslandRemovalMode::Always);
    assert_eq!(island_removal_mode(&island_board(1, 10.0).zones[0]), IslandRemovalMode::Never);
    assert_eq!(
        island_removal_mode(&island_board(2, 10.0).zones[0]),
        IslandRemovalMode::BelowArea(10.0)
    );

    // 2. Always (0): only the connected left region remains; both isolated islands are removed.
    let b_always = island_board(0, 0.0);
    let (fills_always, _) = ticad_zone::fill_all(&b_always);
    let p_always = fill_polys(&fills_always[0]);
    assert!(region_area_in(&p_always, 0, 0, 8 * MM, 10 * MM) > 70.0);
    assert_eq!(region_area_in(&p_always, 10 * MM, 0, 15 * MM, 5 * MM), 0.0);
    assert_eq!(region_area_in(&p_always, 17 * MM, 0, 19 * MM, 2 * MM), 0.0);

    // 3. Never (1): all 3 regions remain, and `is_island` identifies the two isolated ones.
    let b_never = island_board(1, 0.0);
    let (fills_never, _) = ticad_zone::fill_all(&b_never);
    let p_never = fill_polys(&fills_never[0]);
    assert!(region_area_in(&p_never, 0, 0, 8 * MM, 10 * MM) > 70.0);
    assert!((region_area_in(&p_never, 10 * MM, 0, 15 * MM, 5 * MM) - 25.0).abs() < 0.1);
    assert!((region_area_in(&p_never, 17 * MM, 0, 19 * MM, 2 * MM) - 4.0).abs() < 0.1);

    let idx = CopperIndex::build(&b_never);
    let islands = poly::islands(&p_never);
    assert_eq!(islands.len(), 3);
    let mut island_count = 0;
    let mut connected_count = 0;
    for (outer, holes) in &islands {
        if is_island(&idx, &b_never.zones[0], LayerId::F_CU, (outer, holes)) {
            island_count += 1;
        } else {
            connected_count += 1;
        }
    }
    assert_eq!(connected_count, 1);
    assert_eq!(island_count, 2);

    // 4. BelowArea (2) with 10 mm2 threshold: 25 mm2 island stays, 4 mm2 island is removed.
    let b_area = island_board(2, 10.0);
    let (fills_area, _) = ticad_zone::fill_all(&b_area);
    let p_area = fill_polys(&fills_area[0]);
    assert!(region_area_in(&p_area, 0, 0, 8 * MM, 10 * MM) > 70.0);
    assert!((region_area_in(&p_area, 10 * MM, 0, 15 * MM, 5 * MM) - 25.0).abs() < 0.1);
    assert_eq!(region_area_in(&p_area, 17 * MM, 0, 19 * MM, 2 * MM), 0.0);
}

#[test]
fn filler_islands_with_mode_1_match_drc_isolated_copper() {
    let mut b = island_board(1, 0.0);
    let (fills, _) = ticad_zone::fill_all(&b);
    b.zones[0].fills = std::sync::Arc::new(fills[0].clone());
    assert_eq!(b.zones[0].fills.len(), 3, "expected 1 connected region and 2 kept islands");

    let idx = CopperIndex::build(&b);
    let expected_island_fills: Vec<u32> = b.zones[0]
        .fills
        .iter()
        .enumerate()
        .filter_map(|(k, (l, pts))| {
            let outer: Vec<P> = pts.iter().copied().map(P::from).collect();
            is_island(&idx, &b.zones[0], *l, (&outer, &[])).then_some(k as u32)
        })
        .collect();
    assert_eq!(expected_island_fills.len(), 2);

    let opts = ticad_drc::DrcOptions::default();
    let viols = ticad_drc::check::Registry::default_checks()
        .run(&ticad_drc::check::Ctx::new(&b, &idx, &opts), None);
    let drc_island_fills: Vec<u32> = viols
        .iter()
        .filter(|v| v.kind == "isolated_copper")
        .flat_map(|v| v.items.iter())
        .filter_map(|it| match *it {
            ticad_geom::ItemRef::ZoneFill { zone: 0, fill } => Some(fill),
            _ => None,
        })
        .collect();
    assert_eq!(drc_island_fills, expected_island_fills);
}

/// Board with a 20x10 mm zone (island_removal = Never) and keepouts forming:
/// - a narrow neck at x in [6, 8] mm of height 0.30 mm (y in [4.85, 5.15] mm)
/// - a wide corridor at x in [12, 14] mm of height 0.90 mm (y in [4.55, 5.45] mm)
fn neck_board(min_thickness: Nm) -> Board {
    let mut b = Board::new();
    add_outline(&mut b, -2 * MM, -2 * MM, 22 * MM, 12 * MM);
    let net = b.intern_net("GND");
    b.zones.push(make_zone(
        net,
        vec![rect_pts(0, 0, 20 * MM, 10 * MM)],
        None,
        min_thickness,
        1,
        0.0,
        "z-neck",
    ));
    // Narrow neck at x in [6, 8] mm: keepouts above y = 5.15 mm and below y = 4.85 mm.
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(6 * MM, 5_150_000, 8 * MM, 11 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-narrow-top",
    ));
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(6 * MM, -MM, 8 * MM, 4_850_000)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-narrow-bot",
    ));
    // Wide corridor at x in [12, 14] mm: keepouts above y = 5.45 mm and below y = 4.55 mm (0.90 mm gap).
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(12 * MM, 5_450_000, 14 * MM, 11 * MM)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-wide-top",
    ));
    b.zones.push(make_zone(
        NetId::NONE,
        vec![rect_pts(12 * MM, -MM, 14 * MM, 4_550_000)],
        Some(copper_keepout()),
        0,
        1,
        0.0,
        "ko-wide-bot",
    ));
    b
}

// req: REQ_RTE_141
#[test]
fn req_rte_141_no_fill_narrower_than_minimum_width_remains() {
    let min_w: Nm = 500_000; // 0.50 mm

    // Baseline with min_thickness = 0: both the 0.30 mm neck and 0.90 mm corridor are filled.
    let (fills_0, _) = ticad_zone::fill_all(&neck_board(0));
    let p_0 = fill_polys(&fills_0[0]);
    assert!(region_area_in(&p_0, 6_500_000, 4 * MM, 7_500_000, 6 * MM) > 0.25);
    assert!(region_area_in(&p_0, 12_500_000, 4 * MM, 13_500_000, 6 * MM) > 0.85);

    // With min_thickness = 0.50 mm:
    let (fills, _) = ticad_zone::fill_all(&neck_board(min_w));
    let p = fill_polys(&fills[0]);

    // 1. Measured: the 0.30 mm narrow neck is completely removed (0.0 mm2).
    let narrow_area = region_area_in(&p, 6_500_000, 4 * MM, 7_500_000, 6 * MM);
    assert_eq!(narrow_area, 0.0, "0.30 mm neck must be removed when min_thickness = 0.50 mm");

    // 2. Measured: the 0.90 mm corridor remains intact (area >= 0.85 mm2 across the 1 mm slice).
    let wide_area = region_area_in(&p, 12_500_000, 4 * MM, 13_500_000, 6 * MM);
    assert!(wide_area > 0.85, "0.90 mm corridor must remain, got {wide_area} mm2");

    // 3. Measured: deflating the remaining fill by (min_w / 2 - 1 um) leaves every surviving region
    // non-empty (no thin slivers narrower than min_w remain anywhere).
    let half_minus_tol = (min_w as f64 / 2.0) - 1_000.0;
    let deflated = poly::offset(p.clone(), -half_minus_tol, Join::Round);
    let survived_after_deflate = poly::islands(&deflated).len();
    let total_regions = poly::islands(&p).len();
    assert_eq!(
        survived_after_deflate, total_regions,
        "every surviving fill region must be at least min_thickness wide"
    );
}

fn corpus(rel: &str) -> Option<PathBuf> {
    let mut d = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    loop {
        let c = d.join("corpus/boards").join(rel);
        if c.exists() {
            return Some(c);
        }
        if !d.pop() {
            return None;
        }
    }
}

fn fnv(h: &mut u64, v: i64) {
    for b in v.to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

fn fill_hash(rel: &str) -> (u64, usize) {
    let path = corpus(rel).unwrap_or_else(|| panic!("corpus board {rel} not found"));
    let (b, _) = ticad_model::load(&path).unwrap();
    let (fills, _) = ticad_zone::fill_all(&b);
    let mut h = 0xcbf29ce484222325u64;
    let mut n = 0;
    for (zi, z) in fills.iter().enumerate() {
        fnv(&mut h, zi as i64);
        for (l, pts) in z {
            fnv(&mut h, l.0 as i64);
            fnv(&mut h, pts.len() as i64);
            n += pts.len();
            for p in pts {
                fnv(&mut h, p.x);
                fnv(&mut h, p.y);
            }
        }
    }
    (h, n)
}

#[test]
fn corpus_fills_unchanged() {
    const GOLDEN: &[(&str, u64, usize)] = &[
        ("ecc83/ecc83-pp.kicad_pcb", 0x504059470f438959, 3390),
        ("interf_u/interf_u.kicad_pcb", 0xbe70e449068a1121, 19955),
        ("pic_programmer/pic_programmer.kicad_pcb", 0x85f925bfce1daf91, 26108),
        // T2.427: StickHub's oval NPTH mounting hole (drill oval 4 1.5) is now knocked out as a capsule.
        ("stickhub/StickHub.kicad_pcb", 0x418463db289056e8, 17729),
        ("multichannel/multichannel_mixer-unrouted.kicad_pcb", 0x4685831979b6ee5c, 52017),
    ];
    for (rel, hash, n) in GOLDEN {
        let got = fill_hash(rel);
        assert_eq!((got.0, got.1), (*hash, *n), "{rel}");
    }
}
