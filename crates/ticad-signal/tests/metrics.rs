use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ticad_core::jobs::Jobs;
use ticad_core::ops::ItemRef;
use ticad_core::{Op, Session, Snapshot};
use ticad_geom::prim::ArcC;
use ticad_model::par::NoCtx;
use ticad_model::{Board, ItemKind, LayerId, NetId, Nm, Point, Track, TrackGeom};
use ticad_signal::{MetricsCache, NetMetrics, PinId};

fn load_corpus(name: &str) -> Board {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    ticad_model::load(root.join(name)).unwrap().0
}

fn integer_seg_len(a: Point, b: Point) -> Nm {
    let dx = (b.x - a.x).unsigned_abs() as u128;
    let dy = (b.y - a.y).unsigned_abs() as u128;
    let d2 = dx * dx + dy * dy;
    let r = d2.isqrt();
    let rem = d2 - r * r;
    (if rem > r { r + 1 } else { r }) as Nm
}

fn reference_track_len(t: &Track) -> Nm {
    match t.geom {
        TrackGeom::Segment { a, b } => integer_seg_len(a, b),
        TrackGeom::Arc { start, mid, end } => {
            match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                Some(arc) => (arc.r * arc.sweep.abs()).round() as Nm,
                None => integer_seg_len(start, end),
            }
        }
    }
}

#[test]
fn metrics_length_matches_segment_sum() {
    let mut saw_arc = false;
    for name in [
        "pic_programmer/pic_programmer.kicad_pcb",
        "multichannel/multichannel_mixer.kicad_pcb",
        "stickhub/StickHub.kicad_pcb",
    ] {
        let board = load_corpus(name);
        if board
            .tracks
            .iter()
            .any(|t| matches!(t.geom, TrackGeom::Arc { .. }))
        {
            saw_arc = true;
        }
        let snap = Snapshot::new(1, Arc::new(board));

        for net_idx in 1..snap.board.nets.len() {
            let net = NetId(net_idx as u32);
            let m = NetMetrics::of(&snap, net);

            let mut expected_by_layer: BTreeMap<LayerId, Nm> = BTreeMap::new();
            let mut expected_total: Nm = 0;
            for t in snap.board.tracks.iter() {
                if t.net == net {
                    let len = reference_track_len(t);
                    *expected_by_layer.entry(t.layer).or_insert(0) += len;
                    expected_total += len;
                }
            }
            let expected_pads: usize = snap
                .board
                .footprints
                .iter()
                .flat_map(|fp| fp.pads.iter())
                .filter(|p| p.net == net && !p.kind.is_aperture_only())
                .count();
            let expected_vias: usize = snap.board.vias.iter().filter(|v| v.net == net).count();

            assert_eq!(m.net, net, "{name} net {net_idx}");
            assert_eq!(m.total_length, expected_total, "{name} net {net_idx} total");
            assert_eq!(
                m.length_by_layer, expected_by_layer,
                "{name} net {net_idx} by_layer"
            );
            assert_eq!(
                m.length_by_layer.values().sum::<Nm>(),
                m.total_length,
                "{name} net {net_idx} layer sum"
            );
            assert_eq!(m.pad_count, expected_pads, "{name} net {net_idx} pads");
            assert_eq!(m.via_count, expected_vias, "{name} net {net_idx} vias");
        }
    }
    assert!(saw_arc, "expected at least one corpus board with arc tracks");
}

#[test]
fn metrics_arc_length_and_path() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-1") (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-1")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-2") (at 10 0)
    (property "Reference" "U2" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-2")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-3") (at 15 0)
    (property "Reference" "U3" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-3")))
  (arc (start 0 0) (mid 5 5) (end 10 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "arc-1"))
  (segment (start 10 0) (end 15 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "seg-1"))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad-sig-arc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("arc.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let (board, _) = ticad_model::load(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let net = board.net("SIG").unwrap();
    let u1 = PinId::from_ref(&board, "U1", "1").unwrap();
    let u2 = PinId::from_ref(&board, "U2", "1").unwrap();
    let u3 = PinId::from_ref(&board, "U3", "1").unwrap();

    let snap = Snapshot::new(1, Arc::new(board));
    let m = NetMetrics::of(&snap, net);

    // Semicircle of radius 5 mm: round(5e6 * pi) = 15_707_963 nm, plus 5 mm segment.
    let expected_arc: Nm = 15_707_963;
    let expected_seg: Nm = 5_000_000;
    assert_eq!(m.total_length, expected_arc + expected_seg);
    assert_eq!(
        m.length_by_layer.get(&LayerId::F_CU).copied(),
        Some(expected_arc + expected_seg)
    );
    assert_eq!(m.path(u1, u2), Some(expected_arc));
    assert_eq!(m.path(u2, u3), Some(expected_seg));
    assert_eq!(m.path(u1, u3), Some(expected_arc + expected_seg));
}

#[test]
fn metrics_path_between_pins() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-1") (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-1")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-2") (at 20 0)
    (property "Reference" "U2" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-2")))
  (footprint "Lib:Pad" (layer "B.Cu") (uuid "fp-3") (at 10 15)
    (property "Reference" "U3" (at 0 0) (layer "B.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net 1 "SIG") (uuid "pad-3")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-4") (at 50 50)
    (property "Reference" "U4" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-4")))
  (segment (start 0 0) (end 20 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "t-main"))
  (segment (start 10 0) (end 10 5) (width 0.25) (layer "F.Cu") (net 1) (uuid "t-br1"))
  (via (at 10 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v-1"))
  (segment (start 10 5) (end 10 15) (width 0.25) (layer "B.Cu") (net 1) (uuid "t-br2"))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad-sig-path-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("branch.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let (board, _) = ticad_model::load(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let net = board.net("SIG").unwrap();
    let u1 = PinId::from_ref(&board, "U1", "1").unwrap();
    let u2 = PinId::from_ref(&board, "U2", "1").unwrap();
    let u3 = PinId::from_ref(&board, "U3", "1").unwrap();
    let u4 = PinId::from_ref(&board, "U4", "1").unwrap();

    let snap = Snapshot::new(1, Arc::new(board));
    let m = NetMetrics::of(&snap, net);

    // Total copper length: 20 mm (main) + 5 mm (F.Cu branch) + 10 mm (B.Cu branch) = 35 mm.
    assert_eq!(m.total_length, 35_000_000);
    assert_eq!(m.via_count, 1);
    assert_eq!(m.pad_count, 4);
    assert_eq!(m.unrouted_count, 1);

    // Copper paths between connected pins must NOT equal the net total (35 mm).
    assert_eq!(m.path(u1, u2), Some(20_000_000));
    assert_eq!(m.path(u1, u3), Some(25_000_000));
    assert_eq!(m.path(u2, u3), Some(25_000_000));
    assert_eq!(m.path(u1, u1), Some(0));

    // Unrouted pin has no copper path.
    assert_eq!(m.path(u1, u4), None);
}

#[test]
fn metrics_cache_recomputes_only_touched_nets() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "NET_A")
  (net 2 "NET_B")
  (segment (start 0 0) (end 10 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "ta-1"))
  (segment (start 0 5) (end 20 5) (width 0.25) (layer "F.Cu") (net 2) (uuid "tb-1"))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad-sig-cache-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("cache.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let mut session = Session::open(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let rx = session.subscribe();
    let snap0 = session.snapshot();
    let net_a = snap0.board.net("NET_A").unwrap();
    let net_b = snap0.board.net("NET_B").unwrap();

    let mut cache = MetricsCache::build(&snap0, &NoCtx).unwrap();
    assert_eq!(cache.get(net_a).unwrap().total_length, 10_000_000);
    assert_eq!(cache.get(net_b).unwrap().total_length, 20_000_000);

    // Add a 5 mm track only on NET_A.
    session
        .apply(vec![Op::AddTrack(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 0.0),
                b: Point::mm(15.0, 0.0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: net_a,
            locked: false,
            uuid: "ta-2".into(),
        })])
        .unwrap();

    let dirty = rx.recv().unwrap();
    let snap1 = session.snapshot();
    let recomputed = cache.update(&snap1, &dirty, &NoCtx).unwrap();

    assert_eq!(recomputed, vec![net_a]);
    assert_eq!(cache.get(net_a).unwrap().total_length, 15_000_000);
    assert_eq!(cache.get(net_b).unwrap().total_length, 20_000_000);
}

#[test]
fn metrics_cache_handles_footprint_removal_and_undo() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "NET_A")
  (net 2 "NET_B")
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-u1") (at 0 0)
    (property "Reference" "U1" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "NET_A") (uuid "pad-u1")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-u2") (at 0 10)
    (property "Reference" "U2" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "NET_B") (uuid "pad-u2")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-u3") (at 10 10)
    (property "Reference" "U3" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "NET_B") (uuid "pad-u3")))
  (footprint "Lib:Pad" (layer "F.Cu") (uuid "fp-u4") (at 25 10)
    (property "Reference" "U4" (at 0 0) (layer "F.Cu"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "NET_B") (uuid "pad-u4")))
  (segment (start 0 10) (end 10 10) (width 0.25) (layer "F.Cu") (net 2) (uuid "tb-1"))
  (segment (start 10 10) (end 25 10) (width 0.25) (layer "F.Cu") (net 2) (uuid "tb-2"))
)
"#;
    let dir = std::env::temp_dir().join(format!("ticad-sig-fp-shift-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("fp_shift.kicad_pcb");
    std::fs::write(&p, pcb).unwrap();
    let mut session = Session::open(&p).unwrap();
    std::fs::remove_dir_all(&dir).ok();

    let rx = session.subscribe();
    let snap0 = session.snapshot();
    let net_b = snap0.board.net("NET_B").unwrap();

    let mut cache = MetricsCache::build(&snap0, &NoCtx).unwrap();
    let u2_0 = PinId::from_ref(&snap0.board, "U2", "1").unwrap();
    let u3_0 = PinId::from_ref(&snap0.board, "U3", "1").unwrap();
    assert_eq!(cache.get(net_b).unwrap().path(u2_0, u3_0), Some(10_000_000));

    // Remove U1 (NET_A), shifting U2, U3, U4 indices down by 1.
    session
        .apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, "fp-u1"))])
        .unwrap();
    let dirty1 = rx.recv().unwrap();
    let snap1 = session.snapshot();
    cache.update(&snap1, &dirty1, &NoCtx).unwrap();

    for idx in 1..snap1.board.nets.len() {
        let net = NetId(idx as u32);
        assert_eq!(cache.get(net), Some(&NetMetrics::of(&snap1, net)));
    }
    let u2_1 = PinId::from_ref(&snap1.board, "U2", "1").unwrap();
    let u3_1 = PinId::from_ref(&snap1.board, "U3", "1").unwrap();
    let u4_1 = PinId::from_ref(&snap1.board, "U4", "1").unwrap();
    assert_eq!(cache.get(net_b).unwrap().path(u2_1, u3_1), Some(10_000_000));
    assert_eq!(cache.get(net_b).unwrap().path(u2_1, u4_1), Some(25_000_000));

    // Undo restores U1, shifting U2, U3, U4 indices back up by 1.
    assert!(session.undo());
    let dirty2 = rx.recv().unwrap();
    let snap2 = session.snapshot();
    cache.update(&snap2, &dirty2, &NoCtx).unwrap();

    for idx in 1..snap2.board.nets.len() {
        let net = NetId(idx as u32);
        assert_eq!(cache.get(net), Some(&NetMetrics::of(&snap2, net)));
    }
    let u2_2 = PinId::from_ref(&snap2.board, "U2", "1").unwrap();
    let u3_2 = PinId::from_ref(&snap2.board, "U3", "1").unwrap();
    let u4_2 = PinId::from_ref(&snap2.board, "U4", "1").unwrap();
    assert_eq!(cache.get(net_b).unwrap().path(u2_2, u3_2), Some(10_000_000));
    assert_eq!(cache.get(net_b).unwrap().path(u2_2, u4_2), Some(25_000_000));
}

#[test]
fn metrics_identical_at_1_and_8_threads() {
    let board = load_corpus("multichannel/multichannel_mixer.kicad_pcb");
    let snap = Snapshot::new(1, Arc::new(board));

    let jobs_1 = Jobs::new(1);
    let jobs_8 = Jobs::new(8);

    let cache_1 = MetricsCache::build_on_pool(&jobs_1, &snap);
    let cache_8 = MetricsCache::build_on_pool(&jobs_8, &snap);

    assert_eq!(cache_1.nets().len(), cache_8.nets().len());
    for (net, m1) in cache_1.nets() {
        let m8 = cache_8.get(*net).expect("net missing in 8-thread cache");
        assert_eq!(m1, m8, "mismatch on net {:?}", net);
    }
}
