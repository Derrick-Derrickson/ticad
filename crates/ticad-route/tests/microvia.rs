//! Acceptance tests for T2.486: stacked and staggered microvia chains (REQ_RTE_102).

use std::sync::Arc;
use ticad_core::session::Session;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::*;
use ticad_route::{
    chain_members, microvia_chain, remove_chain_ops, MicroviaStyle, Outcome, Route, RouteSettings,
    Start,
};

const MM: Nm = 1_000_000;

fn six_layer_hdi_board() -> Board {
    let mut b = Board::new();
    for id in [
        LayerId::F_CU,
        LayerId::inner(1),
        LayerId::inner(2),
        LayerId::inner(3),
        LayerId::inner(4),
        LayerId::B_CU,
    ] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.layers.push(LayerDef { id: LayerId::EDGE_CUTS, kind: "user".into(), user_name: None, function: None });
    b.stack = LayerStack::default_for(
        &[
            "F.Cu".to_owned(),
            "In1.Cu".to_owned(),
            "In2.Cu".to_owned(),
            "In3.Cu".to_owned(),
            "In4.Cu".to_owned(),
            "B.Cu".to_owned(),
        ],
        1_600_000,
    );
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let (f, i2, i3, bcu) = (uid("F.Cu"), uid("In2.Cu"), uid("In3.Cu"), uid("B.Cu"));
    b.stack
        .add_span(ViaSpan {
            name: "stacked_top".into(),
            kind: ViaKind::StackedMicro,
            from: f,
            to: i2,
        })
        .unwrap();
    b.stack
        .add_span(ViaSpan {
            name: "staggered_bot".into(),
            kind: ViaKind::StaggeredMicro,
            from: bcu,
            to: i3,
        })
        .unwrap();
    b.intern_net("SIG");
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-50 * MM, -50 * MM),
            b: Point::new(150 * MM, 150 * MM),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    b
}

fn snapshot_of(b: &Board) -> Snapshot {
    let idx = Arc::new(CopperIndex::build(b));
    Snapshot::new(1, Arc::new(b.clone())).with_part(1, Part::Index(idx))
}

// req: REQ_RTE_102
#[test]
fn req_rte_102_microvias_placed_stacked_and_staggered_across_buildup_layers() {
    let mut sess = Session::from_snapshot(&Arc::new(snapshot_of(&six_layer_hdi_board())), None);
    let net = sess.board.net("SIG").unwrap();

    // 1. Place a stacked microvia chain across F.Cu -> In1.Cu -> In2.Cu.
    let stack_pos = Point::new(10 * MM, 10 * MM);
    let snap1 = snapshot_of(&sess.board);
    let stacked = microvia_chain(
        &snap1,
        net,
        LayerId::F_CU,
        LayerId::inner(2),
        stack_pos,
        MicroviaStyle::Stacked,
        Point::ZERO,
    )
    .expect("stacked microvia chain permitted on F.Cu..In2.Cu");

    assert_eq!(stacked.vias.len(), 2);
    assert!(stacked.tracks.is_empty(), "stacked chain has no link tracks");
    assert_eq!(stacked.vias[0].layers, (LayerId::F_CU, LayerId::inner(1)));
    assert_eq!(stacked.vias[1].layers, (LayerId::inner(1), LayerId::inner(2)));
    assert_eq!(stacked.vias[0].pos, stack_pos);
    assert_eq!(stacked.vias[1].pos, stack_pos);
    assert_eq!(stacked.end_pos, stack_pos);
    assert_eq!(stacked.group.members.len(), 2);

    sess.apply(stacked.to_ops()).expect("commit stacked chain");

    // 2. Place a staggered microvia chain across B.Cu -> In4.Cu -> In3.Cu.
    let stag_pos = Point::new(20 * MM, 10 * MM);
    let stag_offset = Point::new(650_000, 0);
    let snap2 = snapshot_of(&sess.board);
    let staggered = microvia_chain(
        &snap2,
        net,
        LayerId::B_CU,
        LayerId::inner(3),
        stag_pos,
        MicroviaStyle::Staggered,
        stag_offset,
    )
    .expect("staggered microvia chain permitted on B.Cu..In3.Cu");

    assert_eq!(staggered.vias.len(), 2);
    assert_eq!(staggered.tracks.len(), 1, "staggered chain has one link track");
    assert_eq!(staggered.vias[0].layers, (LayerId::inner(4), LayerId::B_CU));
    assert_eq!(staggered.vias[1].layers, (LayerId::inner(3), LayerId::inner(4)));
    assert_eq!(staggered.vias[0].pos, stag_pos);
    assert_eq!(staggered.vias[1].pos, stag_pos + stag_offset);
    assert_eq!(staggered.end_pos, stag_pos + stag_offset);
    assert_eq!(staggered.tracks[0].layer, LayerId::inner(4));
    assert_eq!(staggered.tracks[0].endpoints(), (stag_pos, stag_pos + stag_offset));
    assert_eq!(staggered.group.members.len(), 3);

    sess.apply(staggered.to_ops()).expect("commit staggered chain");

    // 3. Full DRC on the board with both chains placed: 0 violations.
    let idx = CopperIndex::build(&sess.board);
    let viols = ticad_drc::run(
        &sess.board,
        &idx,
        &DrcOptions { skip_unconnected: true, ..Default::default() },
    );
    assert!(
        viols.is_empty(),
        "expected 0 DRC violations for stacked and staggered microvia chains, got: {viols:?}"
    );

    // 4. via_for caller (Route::via_on_snapshot) uses microvia_chain when span needs >1 microvia.
    let snap_route = Arc::new(snapshot_of(&sess.board));
    let mut r_stack = Route::begin_on(
        snap_route.clone(),
        Start::Point { at: Point::new(30 * MM, 10 * MM), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_stack.via_on_snapshot(LayerId::inner(2)), Outcome::Accepted { .. }));
    assert_eq!(r_stack.vias.len(), 2);
    assert!(r_stack.tracks.is_empty());
    assert_eq!(r_stack.groups.len(), 1);

    let mut r_stag = Route::begin_on(
        snap_route.clone(),
        Start::Point { at: Point::new(40 * MM, 10 * MM), layer: LayerId::B_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_stag.via_on_snapshot(LayerId::inner(3)), Outcome::Accepted { .. }));
    assert_eq!(r_stag.vias.len(), 2);
    assert_eq!(r_stag.tracks.len(), 1);
    assert_eq!(r_stag.groups.len(), 1);
    assert_ne!(r_stag.head, Point::new(40 * MM, 10 * MM));

    let groups_before = snap_route.board.groups.len();
    let mut commit_sess = Session::from_snapshot(&snap_route, None);
    commit_sess
        .apply(r_stag.commit_ops())
        .expect("commit interactive staggered microvia chain");
    assert_eq!(commit_sess.board.groups.len(), groups_before + 1);
    let committed_group_idx = commit_sess.board.groups.len() - 1;
    let committed_group = &commit_sess.board.groups[committed_group_idx];
    assert_eq!(committed_group.uuid, r_stag.groups[0].uuid);
    let expected_uuids: Vec<String> = r_stag
        .vias
        .iter()
        .map(|v| v.uuid.clone())
        .chain(r_stag.tracks.iter().map(|t| t.uuid.clone()))
        .collect();
    assert_eq!(committed_group.members.len(), expected_uuids.len());
    for u in &expected_uuids {
        assert!(committed_group.members.contains(u), "missing member {u}");
    }
    for v in &r_stag.vias {
        let slot = commit_sess.board.vias.by_uuid(&v.uuid).expect("committed via");
        assert_eq!(
            commit_sess.board.outermost_group(ItemId::new(ItemKind::Via, slot.0)),
            Some(committed_group_idx)
        );
    }
    for t in &r_stag.tracks {
        let slot = commit_sess.board.tracks.by_uuid(&t.uuid).expect("committed track");
        assert_eq!(
            commit_sess.board.outermost_group(ItemId::new(ItemKind::Track, slot.0)),
            Some(committed_group_idx)
        );
    }

    // 5. Spans the stack does not permit are refused.
    let err_wrong_style = microvia_chain(
        &snap_route,
        net,
        LayerId::F_CU,
        LayerId::inner(2),
        Point::new(50 * MM, 10 * MM),
        MicroviaStyle::Staggered,
        stag_offset,
    )
    .unwrap_err();
    assert!(err_wrong_style.0.contains("not permitted"), "got: {}", err_wrong_style.0);

    let err_no_span = microvia_chain(
        &snap_route,
        net,
        LayerId::inner(1),
        LayerId::inner(3),
        Point::new(50 * MM, 10 * MM),
        MicroviaStyle::Stacked,
        Point::ZERO,
    )
    .unwrap_err();
    assert!(err_no_span.0.contains("not permitted"), "got: {}", err_no_span.0);

    let mut r_bad = Route::begin_on(
        snap_route,
        Start::Point { at: Point::new(50 * MM, 10 * MM), layer: LayerId::inner(1), net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r_bad.via_on_snapshot(LayerId::inner(3)), Outcome::Rejected { .. }));

    // 6. The chain is one group, selected and removed together.
    let stag_via_uuid = staggered.vias[0].uuid.clone();
    let stag_track_uuid = staggered.tracks[0].uuid.clone();
    let stag_group_uuid = staggered.group.uuid.clone();

    // Selecting by any single member resolves to the same group and all chain members.
    let via_slot = sess.board.vias.by_uuid(&stag_via_uuid).unwrap();
    let group_idx = sess
        .board
        .outermost_group(ItemId::new(ItemKind::Via, via_slot.0))
        .expect("via is in a group");
    assert_eq!(sess.board.groups[group_idx].uuid, stag_group_uuid);
    let selected_from_via = chain_members(&sess.board, &stag_via_uuid).unwrap();
    let selected_from_track = chain_members(&sess.board, &stag_track_uuid).unwrap();
    assert_eq!(selected_from_via, staggered.group.members);
    assert_eq!(selected_from_track, staggered.group.members);

    // Removing the chain removes all vias, link tracks, and the group together in one commit.
    let rm_ops = remove_chain_ops(&sess.board, &stag_via_uuid).unwrap();
    sess.apply(rm_ops).expect("remove staggered chain as one group");
    assert_eq!(sess.board.vias.len(), 2, "only the 2 stacked vias remain");
    assert_eq!(sess.board.tracks.len(), 0, "staggered link track removed");
    assert_eq!(sess.board.groups.len(), 1, "only the stacked group remains");
    assert!(sess.board.group_index_of_uuid(&stag_group_uuid).is_none());

    // Undo restores the entire staggered chain and its group in one step.
    assert!(sess.undo());
    assert_eq!(sess.board.vias.len(), 4);
    assert_eq!(sess.board.tracks.len(), 1);
    assert_eq!(sess.board.groups.len(), 2);
    assert!(sess.board.group_index_of_uuid(&stag_group_uuid).is_some());
}
