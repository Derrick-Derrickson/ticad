//! T1.044 review fixes: removing an item leaves its group, undo puts it back, and the group rules
//! hold on the generic ops path.
use ticad_core::ops::{apply, find_item, Op, ItemRef};
use ticad_model::group::Group;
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

fn group(uuid: &str, members: &[&str]) -> Group {
    Group { name: uuid.into(), uuid: uuid.into(), members: members.iter().map(|m| m.to_string()).collect() }
}

fn board3() -> Board {
    let mut b = Board::new();
    for u in ["t0", "t1", "t2"] {
        apply(&mut b, Op::AddTrack(track(u))).unwrap();
    }
    b
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_removed_item_leaves_its_group_and_undo_restores_it() {
    let mut b = board3();
    apply(&mut b, Op::Add(Item::Group(group("g1", &["t0", "t1"])))).unwrap();

    let inv = apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Track, "t0"))).unwrap();
    assert!(find_item(&b, &ItemRef::new(ItemKind::Track, "t0")).is_none());
    assert_eq!(b.groups[0].members, vec!["t1"]);
    assert_eq!(b.members_deep(0), vec!["t1"]);
    assert!(b.check_groups().is_ok());

    // Undo: the track comes back at its old index in the group.
    apply(&mut b, inv).unwrap();
    assert!(find_item(&b, &ItemRef::new(ItemKind::Track, "t0")).is_some());
    assert_eq!(b.groups[0].members, vec!["t0", "t1"]);
    assert_eq!(b.members_deep(0), vec!["t0", "t1"]);
    assert!(b.check_groups().is_ok());
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_removed_track_via_legacy_op_leaves_and_rejoins_its_group() {
    let mut b = board3();
    apply(&mut b, Op::Add(Item::Group(group("g1", &["t0", "t1"])))).unwrap();

    let inv = apply(&mut b, Op::RemoveTrack { uuid: "t1".into() }).unwrap();
    assert_eq!(b.groups[0].members, vec!["t0"]);
    apply(&mut b, inv).unwrap();
    assert_eq!(b.groups[0].members, vec!["t0", "t1"]);
    assert!(find_item(&b, &ItemRef::new(ItemKind::Track, "t1")).is_some());
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_removed_nested_group_leaves_parent_and_undo_restores_both() {
    let mut b = board3();
    apply(&mut b, Op::Add(Item::Group(group("g-inner", &["t0", "t1"])))).unwrap();
    apply(&mut b, Op::Add(Item::Group(group("g-outer", &["g-inner", "t2"])))).unwrap();

    let inv = apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Group, "g-inner"))).unwrap();
    assert_eq!(b.groups.len(), 1);
    assert_eq!(b.groups[0].members, vec!["t2"], "parent must not keep a missing uuid");
    assert!(b.check_groups().is_ok());

    apply(&mut b, inv).unwrap();
    assert_eq!(b.groups.len(), 2);
    assert_eq!(b.groups[1].members, vec!["g-inner", "t2"]);
    assert_eq!(b.members_deep(1), vec!["t0", "t1", "t2"]);
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_undo_refused_when_item_joined_another_group_changes_nothing() {
    let mut b = board3();
    apply(&mut b, Op::Add(Item::Group(group("g1", &["t0", "t1"])))).unwrap();
    let inv = apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Track, "t0"))).unwrap();
    apply(&mut b, Op::Add(Item::Group(group("g2", &["t0"])))).unwrap();

    assert!(apply(&mut b, inv).is_err());
    assert!(find_item(&b, &ItemRef::new(ItemKind::Track, "t0")).is_none());
    assert_eq!(b.groups[0].members, vec!["t1"]);
    assert_eq!(b.groups[1].members, vec!["t0"], "the rollback must not detach t0 from g2");
    assert!(b.check_groups().is_ok());
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_generic_group_ops_keep_one_group_per_item_and_no_cycle() {
    let mut b = board3();
    apply(&mut b, Op::Add(Item::Group(group("g1", &["t0"])))).unwrap();

    // An item in two groups is refused by Add.
    assert!(apply(&mut b, Op::Add(Item::Group(group("g2", &["t0"])))).is_err());
    // A group that contains itself is refused.
    assert!(apply(&mut b, Op::Add(Item::Group(group("g3", &["g3"])))).is_err());
    assert_eq!(b.groups.len(), 1);

    // A two-group cycle is refused by Replace, and the old group stays.
    apply(&mut b, Op::Add(Item::Group(group("ga", &["t1"])))).unwrap();
    apply(&mut b, Op::Add(Item::Group(group("gb", &["ga"])))).unwrap();
    assert!(apply(&mut b, Op::Replace(Item::Group(group("ga", &["gb"])))).is_err());
    assert_eq!(b.groups[1].members, vec!["t1"]);
    assert!(b.check_groups().is_ok());
    assert_eq!(b.outermost_group(ItemId::new(ItemKind::Track, 1)), Some(2));

    // A valid replace is applied.
    apply(&mut b, Op::Replace(Item::Group(group("ga", &["t1", "t2"])))).unwrap();
    assert_eq!(b.groups[1].members, vec!["t1", "t2"]);
}
