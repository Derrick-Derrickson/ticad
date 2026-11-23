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
    // Undo re-adds it, at the end like the Vec did.
    apply(&mut b, inv).unwrap();
    assert_eq!(b.tracks.len(), 5000);
    assert_eq!(b.tracks.iter().last().unwrap().uuid, "t4321");
    assert!(apply(&mut b, Op::RemoveTrack { uuid: "nope".into() }).is_err());
}
