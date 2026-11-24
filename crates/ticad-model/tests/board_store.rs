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
fn board_clone_after_track_edit_shares_chunks() {
    let mut a = Board::default();
    for i in 0..5000 {
        a.tracks.push(track(i));
    }
    let mut b = a.clone();
    assert_eq!(a.tracks.shared_chunks(&b.tracks), a.tracks.chunk_count());
    let id = b.tracks.by_uuid("t4321").unwrap();
    b.tracks.get_mut(id).unwrap().locked = true;
    assert_eq!(a.tracks.shared_chunks(&b.tracks), a.tracks.chunk_count() - 1);
    assert!(!a.tracks[id].locked && b.tracks[id].locked);
}
