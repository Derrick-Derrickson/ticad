//! T1.044: groups and the generated-object container.
use ticad_model::group::{Generated, Group, GroupError};
use ticad_model::*;
use ticad_sexpr::Sexpr;

/// A corpus test that found no corpus board (or no pcbnew): fails, unless `TICAD_NO_CORPUS=1`
/// is set, in which case the skip is printed. A test never passes silently without its input.
fn skip_or_fail(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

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

// req: REQ_BRD_160
#[test]
fn req_brd_160_group_node_token_follows_file_version() {
    let g = group("g-1", &["t0", "t1"]);
    // KiCad 8 (file version 20231231 and later) writes the id as `uuid`.
    let text = |v| ticad_sexpr::to_kicad_string(&g.to_node_for(v), ticad_sexpr::FormatMode::Normal);
    assert!(text(20250907).contains("(uuid \"g-1\")"));
    assert!(text(20231231).contains("(uuid \"g-1\")"));
    assert!(text(20240108).contains("(uuid \"g-1\")"));
    // Older files keep `id`; a board not read from a file (version 0) gets the current form.
    assert!(text(20221018).contains("(id \"g-1\")"), "{}", text(20221018));
    assert!(text(0).contains("(uuid \"g-1\")"));
    // Both tokens read back.
    assert_eq!(Group::from_node(&g.to_node_for(20221018)), g);
    assert_eq!(Group::from_node(&g.to_node_for(20250907)), g);
}

// req: REQ_BRD_160
#[test]
fn req_brd_160_edit_group_in_uuid_board_reloads() {
    // A board written in KiCad 8/9 form: groups carry `(uuid ..)`.
    let src = r#"(kicad_pcb (version 20250907) (generator "test")
  (group "" (uuid "g-a") (members "t0" "t1"))
  (group "" (uuid "g-b") (members "t2"))
)"#;
    let mut b = read::from_sexpr(&ticad_sexpr::parse(src).unwrap()).unwrap();
    assert_eq!(b.groups[0].uuid, "g-a");
    assert_eq!(b.groups[1].members, vec!["t2"]);
    // Edit one group only.
    b.set_group_members(0, vec!["t0".into(), "t1".into(), "t3".into()]).unwrap();

    let mut root = ticad_sexpr::parse(r#"(kicad_pcb (version 20250907) (generator "test"))"#).unwrap();
    for g in &b.groups {
        root.as_list_mut().unwrap().push(g.to_node_for(b.version));
    }
    let text = ticad_sexpr::to_kicad_string(&root, ticad_sexpr::FormatMode::Normal);
    assert!(text.contains("(uuid \"g-a\")") && text.contains("(uuid \"g-b\")"), "{text}");
    assert!(!text.contains("(id "), "{text}");

    let back = read::from_sexpr(&ticad_sexpr::parse(&text).unwrap()).unwrap();
    assert_eq!(back.groups, b.groups);
    assert_eq!(back.groups[0].members, vec!["t0", "t1", "t3"]);
    assert_eq!(back.groups[1].members, vec!["t2"]);
    assert_eq!(back.check_groups(), Ok(()));
}

// req: REQ_BRD_160
#[test]
fn generated_container_round_trips() {
    let g = Generated {
        uuid: "gen-1".into(),
        kind: "tuning_pattern".into(),
        name: "Tuning Pattern".into(),
        params: vec![
            Sexpr::List(vec![Sexpr::atom("layer"), Sexpr::string("B.Cu")]),
            Sexpr::List(vec![Sexpr::atom("target_length"), Sexpr::atom("38.2")]),
        ],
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

// req: REQ_BRD_160
#[test]
fn corpus_generated_node_round_trips() {
    // The corpus is not checked out inside linked worktrees; look in the main checkout too.
    let rel = "corpus/boards/openair-max/One-Air-Max.kicad_pcb";
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let Some(src) = [root.join("../..").join(rel), root.join("../../../../..").join(rel)].into_iter().find(|p| p.exists()) else {
        skip_or_fail("corpus_generated_node_round_trips", "corpus board not available");
        return;
    };
    let text = std::fs::read_to_string(src).unwrap();
    let file = ticad_sexpr::parse(&text).unwrap();
    let nodes: Vec<&Sexpr> = file.args().iter().filter(|c| c.is("generated")).collect();
    assert!(!nodes.is_empty());
    for node in nodes {
        let g = Generated::from_node(node).expect("KiCad generated node reads");
        assert_eq!(g.kind, "tuning_pattern");
        assert_eq!(g.name, "Tuning Pattern");
        assert!(!g.uuid.is_empty());
        assert!(!g.members.is_empty());
        // Every node is written back exactly as KiCad wrote it.
        assert_eq!(&g.to_node(), node);
    }
}
