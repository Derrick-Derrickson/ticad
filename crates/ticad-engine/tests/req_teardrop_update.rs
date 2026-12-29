//! Acceptance tests for T3.069: teardrops follow routing changes (REQ_RTE_100).

use std::path::PathBuf;

use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::board::{Track, TrackGeom, Zone};
use ticad_model::group::Generated;
use ticad_model::units::{mm_f64 as mm, Point};
use ticad_model::{Board, Item, ItemKind};
use ticad_route::edit::teardrop::{teardrops_with_report, TeardropParams, TeardropScope};

const VIA: &str = "00000000-0000-0000-0000-000000000001";
const VIA_TRACK: &str = "00000000-0000-0000-0000-000000000002";
const FP: &str = "00000000-0000-0000-0000-000000000003";
const PAD: &str = "00000000-0000-0000-0000-000000000004";
const PAD_TRACK: &str = "00000000-0000-0000-0000-000000000005";

/// A via at (10, 10) and a pad at (10, 30), each with a 10 mm track leaving to the right.
fn board_text() -> String {
    format!(
        r#"(kicad_pcb
	(version 20241229)
	(generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "SIG")
	(footprint "test:P" (layer "F.Cu") (uuid "{FP}") (at 10 30)
		(property "Reference" "U1" (at 0 -2 0) (layer "F.SilkS"))
		(pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu") (net 1 "SIG") (uuid "{PAD}")))
	(via (at 10 10) (size 1.2) (drill 0.6) (layers "F.Cu" "B.Cu") (net 1) (uuid "{VIA}"))
	(segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "{VIA_TRACK}"))
	(segment (start 10 30) (end 20 30) (width 0.25) (layer "F.Cu") (net 1) (uuid "{PAD_TRACK}"))
)
"#
    )
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ticad-tdupd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }

    fn board_path(&self) -> PathBuf {
        self.0.join("board.kicad_pcb")
    }

    /// The test board, open, with a teardrop at the via and one at the pad.
    fn engine(&self) -> Engine {
        std::fs::write(self.board_path(), board_text()).unwrap();
        let mut e = Engine::new();
        e.open(&self.board_path()).unwrap();
        let snap = e.snapshot().unwrap();
        let (ops, report) = teardrops_with_report(&snap, &TeardropScope::Board, &params());
        assert_eq!(report.added, 2, "{report:?}");
        e.apply(ops).unwrap();
        e
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Not the defaults, so a regeneration that ignores the stored parameters shows.
fn params() -> TeardropParams {
    TeardropParams { best_length_ratio: 1.5, max_length: mm(3.0), best_width_ratio: 0.8, ..TeardropParams::default() }
}

fn board(e: &Engine) -> Board {
    (*e.snapshot().unwrap().board).clone()
}

fn param<'a>(g: &'a Generated, name: &str) -> &'a str {
    g.params.iter().find(|p| p.is(name)).and_then(|p| p.args().first()).and_then(|a| a.as_str()).unwrap()
}

/// The teardrop that joins `target`, with its zone.
fn teardrop(b: &Board, target: &str) -> Option<(Generated, Zone)> {
    let g = b.generated.iter().find(|g| g.kind == "teardrop" && param(g, "target") == target)?;
    let z = b.zones.iter().find(|z| z.uuid == g.members[0]).expect("a teardrop keeps its zone");
    Some((g.clone(), z.clone()))
}

/// The outline a fresh generation would give the teardrop at `target` on `b` as it is now.
fn fresh_outline(e: &Engine, target: &str) -> Vec<Vec<Point>> {
    let mut b = board(e);
    let gens: Vec<String> = b.generated.iter().map(|g| g.uuid.clone()).collect();
    let zones: Vec<String> = b.zones.iter().filter(|z| z.teardrop).map(|z| z.uuid.clone()).collect();
    for u in gens {
        ticad_core::ops::apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Generated, u))).unwrap();
    }
    for u in zones {
        ticad_core::ops::apply(&mut b, Op::Remove(ItemRef::new(ItemKind::Zone, u))).unwrap();
    }
    let snap = ticad_core::Snapshot::new(0, std::sync::Arc::new(b));
    let (ops, _) = teardrops_with_report(&snap, &TeardropScope::Board, &params());
    let mut outline = None;
    let mut last_zone = None;
    for op in ops {
        match op {
            Op::Add(Item::Zone(z)) => last_zone = Some(z.outline),
            Op::Add(Item::Generated(g)) if param(&g, "target") == target => outline = last_zone.take(),
            _ => {}
        }
    }
    outline.expect("a fresh generation makes this teardrop")
}

fn drag(e: &mut Engine, item: &str, delta: &str) {
    let r = e.route_drag_reply(item, delta, true, None);
    assert!(!r.is_error, "{}", r.text);
}

// req: REQ_RTE_100
#[test]
fn req_rte_100_teardrop_follows_dragged_track() {
    let dir = Scratch::new("follow");
    let mut e = dir.engine();
    let (g0, z0) = teardrop(&board(&e), VIA).unwrap();
    let pad0 = teardrop(&board(&e), PAD).unwrap();

    // Drag the far end of the via's track: the teardrop turns with it.
    drag(&mut e, "20,10", "0,6");
    let (g1, z1) = teardrop(&board(&e), VIA).expect("the teardrop stays");
    assert_ne!(z1.outline, z0.outline, "the teardrop did not follow the track");
    assert_eq!((g1.uuid.as_str(), z1.uuid.as_str()), (g0.uuid.as_str(), z0.uuid.as_str()));
    assert_eq!(z1.outline, fresh_outline(&e, VIA));
    assert_eq!(z1.fills[0].1, z1.outline[0]);
    assert_eq!(teardrop(&board(&e), PAD).unwrap(), pad0, "a teardrop elsewhere was touched");

    // Move the via with its track.
    drag(&mut e, VIA, "-3,-2");
    let (_, z2) = teardrop(&board(&e), VIA).expect("the teardrop moves with the via");
    assert_ne!(z2.outline, z1.outline);
    assert_eq!(z2.outline, fresh_outline(&e, VIA));

    // Resize the via.
    let mut via = board(&e).vias.iter().next().unwrap().clone();
    via.size = mm(1.6);
    e.apply(vec![Op::Replace(Item::Via(via.clone()))]).unwrap();
    let (_, z3) = teardrop(&board(&e), VIA).unwrap();
    assert_ne!(z3.outline, z2.outline);
    assert_eq!(z3.outline, fresh_outline(&e, VIA));

    // A reroute replaces the track with another on the same via.
    let old: Vec<String> = board(&e)
        .tracks
        .iter()
        .filter(|t| t.endpoints().0 == via.pos || t.endpoints().1 == via.pos)
        .map(|t| t.uuid.clone())
        .collect();
    let mut ops: Vec<Op> = old.iter().map(|u| Op::RemoveTrack { uuid: u.clone() }).collect();
    let new = Track {
        geom: TrackGeom::Segment { a: via.pos, b: Point::new(via.pos.x, via.pos.y - mm(8.0)) },
        uuid: "00000000-0000-0000-0000-000000000009".into(),
        ..board(&e).tracks.iter().next().unwrap().clone()
    };
    ops.push(Op::AddTrack(new.clone()));
    e.apply(ops).unwrap();
    let (g4, z4) = teardrop(&board(&e), VIA).expect("the junction is still there");
    assert_eq!(param(&g4, "track"), new.uuid);
    assert_eq!(g4.uuid, g0.uuid);
    assert_eq!(z4.outline, fresh_outline(&e, VIA));
    assert_eq!(teardrop(&board(&e), PAD).unwrap(), pad0);

    // The stored parameters come back from the file: move the pad with its track after a reopen.
    e.save(None).unwrap();
    let mut e = Engine::new();
    e.open(&dir.board_path()).unwrap();
    let mut fp = board(&e).footprints.iter().next().unwrap().clone();
    let step = Point::new(0, mm(2.0));
    fp.pos = Point::new(fp.pos.x, fp.pos.y + step.y);
    for pad in &mut fp.pads {
        pad.pos = Point::new(pad.pos.x, pad.pos.y + step.y);
    }
    let mut track = board(&e).tracks.iter().find(|t| t.uuid == PAD_TRACK).unwrap().clone();
    track.geom = TrackGeom::Segment { a: Point::mm(10.0, 32.0), b: Point::mm(20.0, 34.0) };
    e.apply(vec![Op::Replace(Item::Footprint(fp)), Op::Replace(Item::Track(track))]).unwrap();
    let (_, moved) = teardrop(&board(&e), PAD).expect("the teardrop moves with the pad");
    assert_ne!(moved.outline, pad0.1.outline);
    assert_eq!(moved.outline, fresh_outline(&e, PAD));
}

// req: REQ_RTE_100
#[test]
fn req_rte_100_teardrop_removed_with_its_track() {
    let dir = Scratch::new("removed");
    let mut e = dir.engine();
    let (g, z) = teardrop(&board(&e), VIA).unwrap();
    let pad0 = teardrop(&board(&e), PAD).unwrap();

    e.delete_track_at(Point::mm(15.0, 10.0), None).unwrap();
    let b = board(&e);
    assert!(teardrop(&b, VIA).is_none());
    assert!(!b.generated.iter().any(|x| x.uuid == g.uuid));
    assert!(!b.zones.iter().any(|x| x.uuid == z.uuid));
    assert_eq!(teardrop(&b, PAD).unwrap(), pad0);

    // The pad goes and the track stays: the junction is gone.
    e.apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, FP))]).unwrap();
    let b = board(&e);
    assert_eq!(b.generated.iter().count(), 0);
    assert_eq!(b.zones.iter().count(), 0);
    assert_eq!(b.tracks.iter().count(), 1);
}

// req: REQ_RTE_100
#[test]
fn req_rte_100_regeneration_is_part_of_the_users_undo_step() {
    let dir = Scratch::new("undo");
    let mut e = dir.engine();
    let before = board(&e);
    let via0 = teardrop(&before, VIA).unwrap();
    let pad0 = teardrop(&before, PAD).unwrap();

    drag(&mut e, "20,10", "0,6");
    let after = board(&e);
    let via1 = teardrop(&after, VIA).unwrap();
    assert_ne!(via1.1.outline, via0.1.outline);

    // One undo takes back the drag and the regeneration together.
    e.undo().unwrap();
    let b = board(&e);
    assert_eq!(teardrop(&b, VIA).unwrap(), via0);
    let geoms = |b: &Board| b.tracks.iter().map(|t| (t.uuid.clone(), t.geom.clone())).collect::<Vec<_>>();
    assert_eq!(geoms(&b), geoms(&before));
    assert_eq!(teardrop(&b, PAD).unwrap(), pad0);

    e.redo().unwrap();
    assert_eq!(teardrop(&board(&e), VIA).unwrap(), via1);
    assert_eq!(geoms(&board(&e)), geoms(&after));

    // A removal is in the user's step too, and so is one inside a command's commit scope.
    e.undo().unwrap();
    let mark = e.s_mut().unwrap().begin_scope();
    assert_eq!(mark, 0);
    e.delete_track_at(Point::mm(15.0, 10.0), None).unwrap();
    e.s_mut().unwrap().end_scope("delete");
    assert!(teardrop(&board(&e), VIA).is_none());
    e.undo().unwrap();
    assert_eq!(teardrop(&board(&e), VIA).unwrap(), via0);
    assert_eq!(geoms(&board(&e)), geoms(&before));
}

// req: REQ_RTE_100
#[test]
fn req_rte_100_off_setting_leaves_teardrops() {
    let dir = Scratch::new("off");
    let mut e = dir.engine();
    assert_eq!(e.setup_get("teardrops.auto_update").unwrap(), "true");
    let via0 = teardrop(&board(&e), VIA).unwrap();
    e.setup_set("teardrops.auto_update", "false").unwrap();

    drag(&mut e, "20,10", "0,6");
    assert_eq!(teardrop(&board(&e), VIA).unwrap(), via0);
    e.delete_track_at(Point::mm(15.0, 30.0), None).unwrap();
    assert!(teardrop(&board(&e), PAD).is_some());

    // The setting is kept with the project.
    e.save(None).unwrap();
    let mut again = Engine::new();
    again.open(&dir.board_path()).unwrap();
    assert_eq!(again.setup_get("teardrops.auto_update").unwrap(), "false");

    e.setup_set("teardrops.auto_update", "true").unwrap();
    drag(&mut e, VIA, "-2,0");
    assert_ne!(teardrop(&board(&e), VIA).unwrap().1.outline, via0.1.outline);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_automatic_update_leaves_mechanically_owned_teardrops() {
    let dir = Scratch::new("owned");
    let mut e = dir.engine();
    let via0 = teardrop(&board(&e), VIA).unwrap();
    let pad0 = teardrop(&board(&e), PAD).unwrap();
    let zones = [&via0, &pad0].map(|(_, z)| ItemRef::new(ItemKind::Zone, z.uuid.clone()));
    let flag = ticad_core::mech_owner::set_owned_op(&board(&e), &zones, true).unwrap().unwrap();
    e.apply(vec![flag]).unwrap();

    // The drag goes through and the owned teardrop stays as it was.
    let tracks0 = board(&e).tracks.iter().map(|t| t.geom.clone()).collect::<Vec<_>>();
    drag(&mut e, "20,10", "0,6");
    assert_ne!(board(&e).tracks.iter().map(|t| t.geom.clone()).collect::<Vec<_>>(), tracks0);
    assert_eq!(teardrop(&board(&e), VIA).unwrap(), via0);

    // So does removing the track, which would otherwise remove its teardrop.
    e.delete_track_at(Point::mm(15.0, 30.0), None).unwrap();
    assert!(!board(&e).tracks.iter().any(|t| t.uuid == PAD_TRACK));
    assert_eq!(teardrop(&board(&e), PAD).expect("the owned teardrop stays"), pad0);
}
