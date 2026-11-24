//! T1.044: groups and the generated-object container.
use ticad_model::group::{Generated, Group, GroupError};
use ticad_model::*;
use ticad_sexpr::Sexpr;

fn track(uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point { x: 0, y: 0 }, b: Point { x: 1_000_000, y: 0 } },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.into(),
    }
}

fn group(uuid: &str, members: &[&str]) -> Group {
    Group { name: uuid.into(), uuid: uuid.into(), members: members.iter().map(|m| m.to_string()).collect() }
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_named_nested_groups() {
    let mut b = Board::new();
    for u in ["t0", "t1", "t2"] {
        b.tracks.push(track(u));
    }
    // Two levels: inner {t0, t1}, outer {inner, t2}.
    let inner = b.add_group(Group { name: "inner".into(), uuid: "g-inner".into(), members: vec!["t0".into(), "t1".into()] });
    assert_eq!(inner, Ok(0));
    let outer = b.add_group(group("g-outer", &["g-inner", "t2"]));
    assert_eq!(outer, Ok(1));
    assert_eq!(b.groups[0].name, "inner");

    let t0 = ItemId::new(ItemKind::Track, 0);
    let t2 = ItemId::new(ItemKind::Track, 2);
    assert_eq!(b.group_of(t0), Some(0));
    assert_eq!(b.group_of(t2), Some(1));
    assert_eq!(b.outermost_group(t0), Some(1));
    assert_eq!(b.outermost_group(t2), Some(1));
    assert_eq!(b.outermost_group(ItemId::new(ItemKind::Track, 0)), Some(1));
    assert_eq!(b.members_deep(1), vec!["t0", "t1", "t2"]);
    assert_eq!(b.members_deep(0), vec!["t0", "t1"]);

    // An item is in at most one group.
    assert_eq!(b.add_group(group("g-x", &["t2"])), Err(GroupError::AlreadyGrouped { member: "t2".into() }));
    assert_eq!(b.groups.len(), 2);

    // A cycle is rejected and leaves the board unchanged.
    assert!(matches!(b.set_group_members(0, vec!["g-outer".into(), "t0".into()]), Err(GroupError::Cycle { .. })));
    assert!(matches!(b.set_group_members(1, vec!["g-inner".into(), "g-outer".into()]), Err(GroupError::Cycle { .. })));
    assert_eq!(b.groups[0].members, vec!["t0", "t1"]);
    assert!(b.check_groups().is_ok());

    // Save and reload: the group nodes come back with the same names, members and nesting.
    let mut root = ticad_sexpr::parse(r#"(kicad_pcb (version 20240108) (generator "test"))"#).unwrap();
    for g in &b.groups {
        root.as_list_mut().unwrap().push(g.to_node());
    }
    let text = ticad_sexpr::to_kicad_string(&root, ticad_sexpr::FormatMode::Normal);
    assert!(text.contains("(group \"inner\""), "{text}");
    let reloaded = read::from_sexpr(&ticad_sexpr::parse(&text).unwrap()).unwrap();
    assert_eq!(reloaded.groups, b.groups);
    assert_eq!(reloaded.members_deep(1), vec!["t0", "t1", "t2"]);
    assert_eq!(reloaded.group_index_of_uuid("g-inner"), Some(0));
    assert_eq!(reloaded.group_index_of_uuid("g-outer"), Some(1));
    assert_eq!(reloaded.check_groups(), Ok(()));
}

#[test]
fn generated_container_round_trips() {
    let g = Generated {
        uuid: "gen-1".into(),
        kind: "tuning".into(),
        params: vec![("amplitude".into(), "1.5".into()), ("pitch".into(), "0.8".into())],
        members: vec!["t0".into(), "t1".into()],
    };
    let node = g.to_node();
    assert!(node.is("generated"));
    let back = Generated::from_node(&node).expect("node reads back");
    assert_eq!(back, g);
    // Text form too: the node survives the s-expression writer and parser.
    let text = ticad_sexpr::to_kicad_string(&node, ticad_sexpr::FormatMode::Normal);
    let parsed = ticad_sexpr::parse(&text).unwrap();
    assert_eq!(Generated::from_node(&parsed), Some(g));
    assert!(Generated::from_node(&Sexpr::atom("track")).is_none());
}
