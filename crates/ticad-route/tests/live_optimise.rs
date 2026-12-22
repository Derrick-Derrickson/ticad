//! Acceptance and unit tests for live route optimisation (T2.540, REQ_RTE_030).

use std::sync::Arc;
use std::time::Instant;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Nm, Pad, PadKind, PadShape, Point,
    Track, TrackGeom, Via,
};
use ticad_route::{ConflictMode, CornerStyle, OptimiserEffort, Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let conn = Arc::new(ticad_conn::compute(&b, &idx));
    let snap = Snapshot::new(1, Arc::new(b))
        .with_part(1, Part::Index(idx))
        .with_part(1, Part::Connectivity(conn));
    Arc::new(snap)
}

fn smd_pad(number: &str, pos: Point, net: NetId, layer: LayerId, uuid: &str) -> Pad {
    let mut layers = LayerSet::single(layer);
    if layer == LayerId::F_CU {
        layers.insert(LayerId::F_MASK);
        layers.insert(LayerId::F_PASTE);
    }
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (800_000, 800_000),
        drill: None,
        layers,
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: uuid.into(),
    }
}

fn base_board() -> (Board, NetId, NetId) {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.min_via_diameter = 600_000;
        r.min_through_hole = 300_000;
        r.min_annular_ring = 150_000;
    }

    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: "U1".into(),
        value: "R".into(),
        pos: Point::new(0, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            smd_pad("1", Point::new(0, 0), net_a, LayerId::F_CU, "u1-1"),
            smd_pad("2", Point::new(20 * MM, 0), net_a, LayerId::F_CU, "u1-2"),
        ],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-u1".into(),
    });

    (b, net_a, net_b)
}

fn total_track_len(tracks: &[Track]) -> f64 {
    tracks
        .iter()
        .map(|t| match t.geom {
            TrackGeom::Segment { a, b } => a.dist(b),
            TrackGeom::Arc { start, mid, end } => start.dist(mid) + mid.dist(end),
        })
        .sum()
}

fn assert_no_new_drc_violations(board: &Board, tracks: &[Track], vias: &[Via]) {
    let mut b = board.clone();
    for t in tracks {
        b.tracks.push(t.clone());
    }
    for v in vias {
        b.vias.push(v.clone());
    }
    let idx = CopperIndex::build(&b);
    let drc: Vec<_> = ticad_drc::run(&b, &idx, &ticad_drc::DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == "clearance" || v.kind == "edge_clearance" || v.kind == "shorting")
        .collect();
    assert!(drc.is_empty(), "expected 0 clearance/edge DRC violations, got: {drc:?}");
}

// req: REQ_RTE_030
#[test]
fn req_rte_030_pending_route_shortened_and_corners_removed_at_each_effort_level() {
    let (mut b, _net_a, net_b) = base_board();
    // Committed copper of another route that must never be touched.
    let committed_track = Track {
        geom: TrackGeom::Segment { a: Point::new(0, -5 * MM), b: Point::new(10 * MM, -5 * MM) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_b,
        locked: false,
        uuid: "committed-b-1".into(),
    };
    b.tracks.push(committed_track.clone());
    // Blocking pad on net B at (5mm, 0) to test obstacle smoothing at High effort.
    b.footprints.push(Footprint {
        lib_id: "Test:Obs".into(),
        reference: "U2".into(),
        value: "Obs".into(),
        pos: Point::new(5 * MM, 0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![smd_pad("1", Point::new(5 * MM, 0), net_b, LayerId::F_CU, "u2-1")],
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-u2".into(),
    });

    let snap = make_snapshot(b.clone());

    // 1. Low effort: local shortcut drops redundant corner on a staircase.
    {
        let settings = RouteSettings {
            optimiser_effort: OptimiserEffort::Low,
            corner_style: CornerStyle::Deg45,
            ..Default::default()
        };
        let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
        assert!(matches!(r.step(Point::new(0, 3 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.step(Point::new(3 * MM, 3 * MM)), Outcome::Accepted { .. }));
        assert_eq!(r.start, Point::new(0, 0));
        assert_eq!(r.head, Point::new(3 * MM, 3 * MM));
        assert!(
            total_track_len(&r.tracks) < 6.0 * MM as f64 - 100_000.0,
            "Low effort should shorten 6mm L-bend; got {} tracks, len {}",
            r.tracks.len(),
            total_track_len(&r.tracks)
        );
        assert_eq!(r.tracks.len(), 1, "Low effort should drop the redundant corner");
        assert_no_new_drc_violations(&snap.board, &r.tracks, &r.vias);
    }

    // 2. Medium effort: greedy shortcut drops multiple corners across a wide U-detour and preserves vias.
    {
        let settings = RouteSettings {
            optimiser_effort: OptimiserEffort::Medium,
            corner_style: CornerStyle::AnyAngle,
            ..Default::default()
        };
        let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
        // Place a via at (0, 2mm) to B.Cu, then route a multi-corner detour on B.Cu.
        assert!(matches!(r.step(Point::new(0, 2 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.via(&snap.board, snap.index().unwrap(), LayerId::B_CU), Outcome::Accepted { .. }));
        let via_pos = r.vias[0].pos;
        assert!(matches!(r.step(Point::new(0, 6 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.step(Point::new(4 * MM, 6 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.step(Point::new(4 * MM, 2 * MM)), Outcome::Accepted { .. }));

        assert_eq!(r.start, Point::new(0, 0));
        assert_eq!(r.vias.len(), 1);
        assert_eq!(r.vias[0].pos, via_pos, "via fixed point must not move");
        assert_eq!(r.head, Point::new(4 * MM, 2 * MM), "head fixed point must not move");
        // Drawn B.Cu detour is 4 + 4 + 4 = 12mm; greedy shortcut goes straight (0,2mm)->(4mm,2mm) = 4mm.
        let b_cu_tracks: Vec<Track> = r.tracks.iter().filter(|t| t.layer == LayerId::B_CU).cloned().collect();
        assert_eq!(b_cu_tracks.len(), 1, "Medium effort should collapse the 3-segment U-detour to 1 segment");
        assert!(total_track_len(&b_cu_tracks) <= 4.0 * MM as f64 + 1.0);
        assert_no_new_drc_violations(&snap.board, &r.tracks, &r.vias);
    }

    // 3. High effort: smooths a wide detour tightly around the blocking pad at (5mm, 0).
    {
        let settings = RouteSettings {
            optimiser_effort: OptimiserEffort::High,
            corner_style: CornerStyle::AnyAngle,
            ..Default::default()
        };
        let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
        // Wide detour around U2.1 at (5mm, 0): (0,0) -> (0,5mm) -> (10mm,5mm) -> (10mm,0). Drawn length = 20mm.
        assert!(matches!(r.step(Point::new(0, 5 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.step(Point::new(10 * MM, 5 * MM)), Outcome::Accepted { .. }));
        assert!(matches!(r.step(Point::new(10 * MM, 0)), Outcome::Accepted { .. }));

        assert_eq!(r.start, Point::new(0, 0));
        assert_eq!(r.head, Point::new(10 * MM, 0));
        let len = total_track_len(&r.tracks);
        assert!(
            len < 17.0 * MM as f64,
            "High effort should smooth wide 20mm detour around obstacle to < 17mm, got {len}"
        );
        assert_no_new_drc_violations(&snap.board, &r.tracks, &r.vias);
        // Committed copper of other routes is never touched.
        assert_eq!(snap.board.tracks.len(), 1);
        assert_eq!(snap.board.tracks[0], committed_track);
    }
}

#[test]
fn effort_off_leaves_route_as_drawn() {
    let (b, _, _) = base_board();
    let snap = make_snapshot(b);
    let settings = RouteSettings {
        optimiser_effort: OptimiserEffort::Off,
        corner_style: CornerStyle::AnyAngle,
        conflict_mode: ConflictMode::Reject,
        ..Default::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let p1 = Point::new(0, 4 * MM);
    let p2 = Point::new(4 * MM, 4 * MM);
    let p3 = Point::new(4 * MM, 8 * MM);

    assert!(matches!(r.step(p1), Outcome::Accepted { .. }));
    assert!(matches!(r.step(p2), Outcome::Accepted { .. }));
    assert!(matches!(r.step(p3), Outcome::Accepted { .. }));

    assert_eq!(r.tracks.len(), 3, "Off effort must leave all 3 drawn segments intact");
    assert_eq!(r.tracks[0].endpoints(), (Point::new(0, 0), p1));
    assert_eq!(r.tracks[1].endpoints(), (p1, p2));
    assert_eq!(r.tracks[2].endpoints(), (p2, p3));
}

#[test]
fn step_time_bounded_at_high_effort() {
    let (mut b, _, net_b) = base_board();
    // Add 40 obstacle pads in a dense field.
    for ix in 1..=8 {
        for iy in 1..=5 {
            let pos = Point::new(ix * 3 * MM, iy * 3 * MM);
            b.footprints.push(Footprint {
                lib_id: "Test:Obs".into(),
                reference: format!("R{ix}_{iy}"),
                value: "Obs".into(),
                pos,
                angle: 0.0,
                layer: LayerId::F_CU,
                locked: false,
                pads: vec![smd_pad("1", pos, net_b, LayerId::F_CU, &format!("obs-{ix}-{iy}"))],
                graphics: vec![],
                barcodes: vec![],
                mask_paste: Default::default(),
                zones: vec![],
                private_layers: vec![],
                net_tie_groups: vec![],
                jumper_groups: vec![],
                attrs: Default::default(),
                description: String::new(),
                keywords: String::new(),
                datasheet: String::new(),
                fields: vec![],
                component_class: vec![],
                heights: Default::default(),
                embed_orientation: None,
                overrides: Default::default(),
                sheet_path: String::new(),
                symbol_path: String::new(),
                uuid: format!("fp-obs-{ix}-{iy}"),
            });
        }
    }
    let snap = make_snapshot(b);
    let settings = RouteSettings {
        optimiser_effort: OptimiserEffort::High,
        corner_style: CornerStyle::AnyAngle,
        ..Default::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();

    // Route 30 steps in a clear corridor along y = -2mm with small zig-zags so every step is accepted
    // and triggers live optimisation at High effort.
    let mut max_step_ms = 0.0f64;
    for k in 1..=30 {
        let y = if k % 2 == 0 { -2 * MM } else { -3 * MM };
        let target = Point::new(k * MM, y);
        let t0 = Instant::now();
        let out = r.step(target);
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if dt_ms > max_step_ms {
            max_step_ms = dt_ms;
        }
        assert!(matches!(out, Outcome::Accepted { .. }), "step {k} rejected: {out:?}");
    }

    assert!(
        max_step_ms < 1000.0,
        "High-effort live optimisation step exceeded 1000 ms bound: {max_step_ms:.2} ms"
    );
}
