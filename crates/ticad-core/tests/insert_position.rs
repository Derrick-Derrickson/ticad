//! `Op::Insert` on a kind kept in a persistent store has no list position: a position is refused
//! with an error, and a plain append is accepted.

use ticad_core::ops::{apply, Op, OpError};
use ticad_model::*;

fn track(uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(1000, 0) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: uuid.into(),
    }
}

#[test]
fn insert_after_a_uuid_is_refused_for_a_store_kind() {
    let mut b = Board::new();
    let op = Op::Insert { item: Item::Track(track("t1")), parent: None, after: Some("t0".into()), skip_unnamed: 0, slot: None, group: None };
    let err: OpError = apply(&mut b, op).expect_err("a position in a store is refused");
    assert!(err.0.contains("only appended"), "{err}");
    assert!(b.tracks.is_empty(), "nothing was inserted");
}

#[test]
fn insert_without_a_position_appends_a_store_kind() {
    let mut b = Board::new();
    apply(&mut b, Op::Insert { item: Item::Track(track("t1")), parent: None, after: None, skip_unnamed: 0, slot: None, group: None }).unwrap();
    apply(&mut b, Op::Insert { item: Item::Track(track("t2")), parent: None, after: None, skip_unnamed: 0, slot: None, group: None }).unwrap();
    let order: Vec<&str> = b.tracks.iter().map(|t| t.uuid.as_str()).collect();
    assert_eq!(order, ["t1", "t2"]);
}
