use ticad_core::ops::{apply, Op};
use ticad_model::*;

fn track(n: i64) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point::new(n, 0), b: Point::new(n, 1000) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: format!("t{n}"),
    }
}

#[test]
fn ops_find_by_uuid_is_indexed() {
    use std::time::Instant;
    use ticad_core::Session;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    // Cost of removing and restoring tracks through the session, on a small and a 200x larger board.
    let run = |extra: i64| {
        let mut s = Session::open(&path).unwrap();
        for i in 0..extra {
            s.board.tracks.push(track(i));
        }
        let n = s.board.tracks.len();
        let ids: Vec<String> = (0..200).map(|k| s.board.tracks.nth(n - 1 - k * 7 % n).unwrap().uuid.clone()).collect();
        let t = Instant::now();
        for _ in 0..3 {
            for u in &ids {
                s.apply(vec![Op::RemoveTrack { uuid: u.clone() }]).unwrap();
                s.undo();
            }
        }
        (t.elapsed().as_secs_f64(), n)
    };
    let (small, n_small) = run(0);
    let (large, n_large) = run(200_000);
    assert!(n_large > 100 * n_small);
    // A scan would make the large board hundreds of times slower; an index keeps it near 1.
    assert!(large < small * 30.0 + 0.05, "removal cost grew with board size: {small:.4}s vs {large:.4}s");
}

#[test]
fn ops_remove_copies_one_chunk() {
    let mut b = Board::default();
    for i in 0..5000 {
        b.tracks.push(track(i));
    }
    let before = b.tracks.clone();
    let inv = apply(&mut b, Op::RemoveTrack { uuid: "t4321".into() }).unwrap();
    // Only the chunk holding the track was copied: the lookup did not touch the others.
    assert_eq!(before.shared_chunks(&b.tracks), before.chunk_count() - 1);
    assert_eq!(b.tracks.len(), 4999);
    assert!(b.tracks.by_uuid("t4321").is_none());
    // Undo re-adds it at its original slot, so board order (and ratsnest tie-breaking) is unchanged.
    apply(&mut b, inv).unwrap();
    assert_eq!(b.tracks.len(), 5000);
    assert_eq!(b.tracks.nth(4321).unwrap().uuid, "t4321");
    assert!(b.tracks.iter().map(|t| t.uuid.clone()).eq(before.iter().map(|t| t.uuid.clone())));
    assert!(apply(&mut b, Op::RemoveTrack { uuid: "nope".into() }).is_err());
}
