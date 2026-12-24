//! Mechanical ownership flag and lock (T4.026).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::mech_owner::{is_owned, set_owned_op};
use ticad_core::ops::{ItemRef, Op};
use ticad_core::Session;
use ticad_engine::place_auto::pack::{arrange_components, ArrangeGroupBy, ArrangeOptions, ArrangeTarget};
use ticad_engine::transform::{move_items, move_items_skipping_owned, rotate_items_skipping_owned, MoveTarget, RotatePivot};
use ticad_model::board::{Track, TrackGeom};
use ticad_model::group::Group;
use ticad_model::item::{Item, ItemKind};
use ticad_model::layer::LayerId;
use ticad_model::units::{Point, Rect};

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
  (footprint "Test:Conn" (layer "F.Cu") (uuid "00000000-0000-0000-0000-0000000000a1") (at 20 20)
    (property "Reference" "J1" (at 0 -3 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-0000000000a2"))
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "00000000-0000-0000-0000-0000000000a3"))
    (pad "2" thru_hole circle (at 2.54 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "00000000-0000-0000-0000-0000000000a4")))
  (footprint "Test:Hole" (layer "F.Cu") (uuid "00000000-0000-0000-0000-0000000000b1") (at 40 20)
    (property "Reference" "H1" (at 0 -3 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-0000000000b2"))
    (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu") (uuid "00000000-0000-0000-0000-0000000000b3")))
  (footprint "Test:R" (layer "F.Cu") (uuid "00000000-0000-0000-0000-0000000000c1") (at 30 30)
    (property "Reference" "R1" (at 0 -3 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-0000000000c2"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "00000000-0000-0000-0000-0000000000c3")))
  (segment (start 0 50) (end 30 50) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-0000000000d1"))
)
"#;

const J1: &str = "00000000-0000-0000-0000-0000000000a1";
const H1: &str = "00000000-0000-0000-0000-0000000000b1";
const R1: &str = "00000000-0000-0000-0000-0000000000c1";
const TRACK: &str = "00000000-0000-0000-0000-0000000000d1";

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ticad_mech_owner_{}_{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.kicad_pcb"), BOARD).unwrap();
        Temp(dir)
    }
    fn board(&self) -> PathBuf {
        self.0.join("m.kicad_pcb")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn flag(s: &mut Session, items: &[(ItemKind, &str)], owned: bool) {
    let items: Vec<ItemRef> = items.iter().map(|(k, u)| ItemRef::new(*k, *u)).collect();
    let op = set_owned_op(&s.board, &items, owned).unwrap().expect("a change");
    s.apply(vec![op]).unwrap();
}

fn pos(s: &Session, reference: &str) -> Point {
    s.board.footprint(reference).unwrap().pos
}

// req: REQ_LIB_151
#[test]
fn req_lib_151_objects_can_be_flagged_mechanically_owned_and_flag_round_trips() {
    let t = Temp::new();
    let mut s = Session::open(t.board()).unwrap();
    assert!(!is_owned(&s.board, J1));

    flag(&mut s, &[(ItemKind::Footprint, J1), (ItemKind::Footprint, H1), (ItemKind::Track, TRACK)], true);
    s.save(None).unwrap();
    assert!(std::fs::read_to_string(t.board()).unwrap().contains("ticad:mechanical_owner"));

    let mut s = Session::open(t.board()).unwrap();
    for uuid in [J1, H1, TRACK] {
        assert!(is_owned(&s.board, uuid), "{uuid}");
    }
    assert!(!is_owned(&s.board, R1));

    // The flag is one undo step.
    flag(&mut s, &[(ItemKind::Footprint, J1)], false);
    assert!(!is_owned(&s.board, J1));
    assert!(s.undo());
    assert!(is_owned(&s.board, J1));

    flag(&mut s, &[(ItemKind::Footprint, J1), (ItemKind::Footprint, H1), (ItemKind::Track, TRACK)], false);
    s.save(None).unwrap();
    assert!(!std::fs::read_to_string(t.board()).unwrap().contains("mechanical_owner"));

    // A pad follows its footprint and takes no flag of its own.
    let pad = ItemRef::new(ItemKind::Pad, "00000000-0000-0000-0000-0000000000a3");
    assert!(set_owned_op(&s.board, &[pad], true).is_err());
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_owned_objects_do_not_move_in_electrical_edits() {
    let t = Temp::new();
    let mut s = Session::open(t.board()).unwrap();
    flag(&mut s, &[(ItemKind::Footprint, J1), (ItemKind::Footprint, H1), (ItemKind::Track, TRACK)], true);
    let (j1, h1, r1) = (pos(&s, "J1"), pos(&s, "H1"), pos(&s, "R1"));
    let by = MoveTarget::Relative(Point::mm(5.0, 0.0));

    // Move, rotation and deletion are refused, naming the object and the way out.
    for uuid in [J1, H1] {
        let ops = move_items(&s.snapshot(), &[uuid.into()], by).unwrap();
        let err = s.apply(ops).unwrap_err().0;
        assert!(err.contains(uuid) && err.contains("mechanically owned") && err.contains("mech.release"), "{err}");
        assert!(s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, uuid))]).is_err());
    }
    let err = s.apply(vec![Op::PlaceFootprint { reference: "J1".into(), pos: j1, angle: 90.0 }]).unwrap_err().0;
    assert!(err.contains("J1"), "{err}");
    // A lock override (a netlist update) is still an electrical edit.
    assert!(s.apply_with_lock_override(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, J1))]).is_err());
    assert!(s.apply(vec![Op::RemoveTrack { uuid: TRACK.into() }]).is_err());
    let pad = ItemRef::new(ItemKind::Pad, "00000000-0000-0000-0000-0000000000a4");
    assert!(s.apply(vec![Op::Remove(pad)]).is_err());

    // Rotating a pad inside a replaced footprint is a move of that pad.
    let mut turned = s.board.footprint("J1").unwrap().clone();
    turned.pads[0].angle += 90.0;
    let err = s.apply(vec![Op::Replace(Item::Footprint(turned))]).unwrap_err().0;
    assert!(err.contains("J1") && err.contains("mechanically owned"), "{err}");

    // Changes that do not move the object stay allowed.
    let mut fp = s.board.footprint("J1").unwrap().clone();
    fp.value = "USB".into();
    s.apply(vec![Op::Replace(Item::Footprint(fp))]).unwrap();
    let mut track = s.board.tracks[0].clone();
    track.width = 400_000;
    s.apply(vec![Op::Replace(Item::Track(track))]).unwrap();

    // Group move of a selection, and of a group object: owned members stay and are reported.
    let group = Group { name: "g".into(), uuid: "00000000-0000-0000-0000-0000000000e1".into(), members: vec![J1.into(), H1.into(), R1.into()] };
    s.apply(vec![Op::Add(Item::Group(group.clone()))]).unwrap();
    for selection in [vec![J1.into(), H1.into(), R1.into()], vec![group.uuid.clone()]] {
        let before = pos(&s, "R1");
        let plan = move_items_skipping_owned(&s.snapshot(), &selection, by).unwrap();
        assert_eq!(plan.owned.len(), 2, "{:?}", plan.owned);
        assert!(plan.owned.iter().any(|n| n.contains("J1")) && plan.owned.iter().any(|n| n.contains("H1")));
        s.apply(plan.ops).unwrap();
        assert_eq!((pos(&s, "J1"), pos(&s, "H1")), (j1, h1));
        assert_eq!(pos(&s, "R1"), before + Point::mm(5.0, 0.0));
    }
    let plan = rotate_items_skipping_owned(&s.snapshot(), std::slice::from_ref(&group.uuid), 90.0, RotatePivot::Centre).unwrap();
    assert_eq!(plan.owned.len(), 2);
    s.apply(plan.ops).unwrap();
    assert_eq!((pos(&s, "J1"), pos(&s, "H1")), (j1, h1));
    assert_ne!(pos(&s, "R1"), r1);

    // Auto-placement leaves them where they are and says so.
    let options = ArrangeOptions {
        target: ArrangeTarget::Rect(Rect::from_points(Point::mm(60.0, 60.0), Point::mm(90.0, 90.0))),
        spacing: 1_000_000,
        group_by: ArrangeGroupBy::Auto,
    };
    let outcome = arrange_components(&s.snapshot(), &[J1.into(), H1.into(), R1.into()], options).unwrap();
    assert_eq!(outcome.owned, ["H1", "J1"]);
    assert!(outcome.describe().contains("mechanically owned stayed: H1, J1"), "{}", outcome.describe());
    s.apply(outcome.ops).unwrap();
    assert_eq!((pos(&s, "J1"), pos(&s, "H1")), (j1, h1));

    // The shove router does not push owned copper or through an owned connector or hole.
    let net = s.board.tracks[0].net;
    let other = s.board.nets.iter().position(|n| n == "B").unwrap();
    let other = ticad_model::board::NetId(other as u32);
    assert_ne!(net, other);
    let seg = |a: Point, b: Point| Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net: other,
        locked: false,
        uuid: "00000000-0000-0000-0000-0000000000f1".into(),
    };
    let beside_track = seg(Point::mm(10.0, 50.2), Point::mm(20.0, 50.2));
    let Err(err) = ticad_route::shove::push(&s.board, &[], &[], &beside_track, 6) else {
        panic!("pushed through an owned track");
    };
    assert!(err.contains("mechanically owned"), "{err}");
    for hole in [j1, h1] {
        let through = seg(hole + Point::mm(-5.0, 0.0), hole + Point::mm(5.0, 0.0));
        let Err(err) = ticad_route::shove::push(&s.board, &[], &[], &through, 6) else {
            panic!("pushed through an owned pad");
        };
        assert!(err.contains("mechanically owned"), "{err}");
    }

    // A mechanical-exchange commit may move them.
    let ops = move_items(&s.snapshot(), &[J1.into()], by).unwrap();
    s.apply_mechanical_exchange("Accept mechanical change", ops).unwrap();
    assert_eq!(pos(&s, "J1"), j1 + Point::mm(5.0, 0.0));
    assert!(is_owned(&s.board, J1));
    assert!(s.undo());
    assert_eq!(pos(&s, "J1"), j1);

    // And so may an electrical edit once the flag is cleared.
    flag(&mut s, &[(ItemKind::Footprint, H1)], false);
    let ops = move_items(&s.snapshot(), &[H1.into()], by).unwrap();
    s.apply(ops).unwrap();
    assert_eq!(pos(&s, "H1"), h1 + Point::mm(5.0, 0.0));

    // A review commit is not a way round the flag.
    let ops = move_items(&s.snapshot(), &[J1.into()], by).unwrap();
    let err = s.apply_review("Review", ops.clone()).unwrap_err().0;
    assert!(err.contains("J1") && err.contains("mechanically owned"), "{err}");

    // A read-only session refuses a mechanical exchange too.
    s.set_read_only();
    let err = s.apply_mechanical_exchange("Accept mechanical change", ops).unwrap_err().0;
    assert!(err.contains("Board is open read-only"), "{err}");
    assert_eq!(pos(&s, "J1"), j1);
}
