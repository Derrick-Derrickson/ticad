//! Per-user undo and redo: each user's latest edit is undone (or redone) on its own, and refused
//! when another user has since changed an object or setting it touches. With one user it is the
//! ordinary undo.
use ticad_core::ops::ItemRef;
use ticad_core::*;
use ticad_model::*;

/// A temporary directory, removed when the guard is dropped.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A board with one footprint R1 (two pads) and no tracks.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (5 "F.SilkS" user "F.Silkscreen") (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-r1") (at 10 10)
    (property "Reference" "R1" (at 0 -2 0) (layer "F.SilkS") (uuid "fp-r1-ref"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-r1-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-r1-2"))
  )
)
"#;

/// A session on a fresh copy of `BOARD` in a temp dir, removed when the guard is dropped.
fn open(name: &str) -> (Scratch, Session) {
    let d = Scratch(std::env::temp_dir().join(format!("ticad-undo-per-user-{}-{name}", std::process::id())));
    std::fs::create_dir_all(&d.0).unwrap();
    let src = d.0.join("b.kicad_pcb");
    std::fs::write(&src, BOARD).unwrap();
    let s = Session::open(&src).unwrap();
    (d, s)
}

/// A track at a place no other test track uses; `n` picks the place.
fn add_track(n: usize) -> Op {
    Op::AddTrack(Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0 + n as f64, 90.0), b: Point::mm(12.0 + n as f64, 90.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: String::new(),
    })
}

/// The uuid of the track added by `add_track(n)`.
fn uuid_of(s: &Session, n: usize) -> String {
    let a = Point::mm(10.0 + n as f64, 90.0);
    s.board.tracks.iter().find(|t| t.endpoints().0 == a).unwrap().uuid.clone()
}

fn has_track(s: &Session, n: usize) -> bool {
    let a = Point::mm(10.0 + n as f64, 90.0);
    s.board.tracks.iter().any(|t| t.endpoints().0 == a)
}

/// The net name of the track with this uuid.
fn net_of(s: &Session, uuid: &str) -> String {
    let t = s.board.tracks.iter().find(|t| t.uuid == uuid).unwrap();
    s.board.net_name(t.net).to_owned()
}

/// The first footprint of the board: its reference, uuid and first pad number.
fn first_footprint(s: &Session) -> (String, String, String) {
    let f = &s.board.footprints[0];
    (f.reference.clone(), f.uuid.clone(), f.pads[0].number.clone())
}

fn place(reference: &str, x: f64, y: f64) -> Op {
    Op::PlaceFootprint { reference: reference.to_owned(), pos: Point::mm(x, y), angle: 0.0 }
}

fn set_net(uuid: &str, net: &str) -> Op {
    Op::SetNet { uuid: uuid.to_owned(), net: net.to_owned() }
}

#[test]
fn undo_only_own_changes() {
    let (_d, mut s) = open("multi");
    // A adds track 0, B adds track 1, A adds track 2.
    s.set_user(1);
    s.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    s.set_user(2);
    s.apply_named("Add track 1", vec![add_track(1)]).unwrap();
    s.set_user(1);
    s.apply_named("Add track 2", vec![add_track(2)]).unwrap();

    // A's undo removes only A's last change, and B's track stays.
    assert!(s.undo_for(1).unwrap());
    assert!(has_track(&s, 0) && has_track(&s, 1) && !has_track(&s, 2));

    // A's earlier change is still undoable; B's is never A's to undo.
    assert!(s.undo_for(1).unwrap());
    assert!(!has_track(&s, 0) && has_track(&s, 1));
    assert!(!s.undo_for(1).unwrap(), "nothing left for user 1");
    assert!(has_track(&s, 1));
}

#[test]
fn refuse_when_other_user_changed_my_track_net() {
    let (_d, mut s) = open("track-net");
    s.set_user(1);
    s.apply_named("Add track 3", vec![add_track(3)]).unwrap();
    let uuid = uuid_of(&s, 3);
    s.set_user(2);
    s.apply_named("Net of track 3", vec![set_net(&uuid, "CHANGED")]).unwrap();
    let (rev, before) = (s.rev(), s.board.tracks.len());
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains(&uuid), "{err}");
    assert_eq!(s.board.tracks.len(), before, "a refused undo changes nothing");
    assert_eq!(s.rev(), rev, "a refused undo makes no commit");
    assert!(has_track(&s, 3));
}

#[test]
fn refuse_when_other_user_moved_the_footprint_i_moved() {
    let (_d, mut s) = open("move-move");
    let (reference, uuid, _) = first_footprint(&s);
    s.set_user(1);
    s.apply_named("Move A", vec![place(&reference, 50.0, 50.0)]).unwrap();
    s.set_user(2);
    s.apply_named("Move B", vec![place(&reference, 60.0, 60.0)]).unwrap();
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains(&uuid), "{err}");
    assert_eq!(s.board.footprint(&reference).unwrap().pos, Point::mm(60.0, 60.0), "B's move stays");
}

#[test]
fn refuse_when_other_user_moved_the_footprint_after_my_pad_edit() {
    let (_d, mut s) = open("pad-then-move");
    let (reference, uuid, pad) = first_footprint(&s);
    s.set_user(1);
    s.apply_named("Pad net A", vec![Op::SetPadNet { reference: reference.clone(), pad, net: "PADNET".into() }]).unwrap();
    // B only moves the footprint; A's pad edit belongs to the same footprint object.
    s.set_user(2);
    s.apply_named("Move B", vec![place(&reference, 60.0, 60.0)]).unwrap();
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains(&uuid), "{err}");
}

#[test]
fn refuse_when_other_user_changed_the_same_setting() {
    let (_d, mut s) = open("setting");
    s.set_user(1);
    s.apply_named("Clearance A", vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(150_000) }]).unwrap();
    s.set_user(2);
    s.apply_named("Clearance B", vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(200_000) }]).unwrap();
    let rev = s.rev();
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains("setting rules.clearance"), "{err}");
    assert_eq!(s.rev(), rev);
}

#[test]
fn undo_is_all_or_nothing_when_its_flip_cannot_apply() {
    let (_d, mut s) = open("all-or-nothing");
    let (reference, _, _) = first_footprint(&s);
    let pad_of = |s: &Session| s.board.footprint(&reference).unwrap().pads.iter().map(|p| p.uuid.clone()).collect::<Vec<_>>();
    let pads = pad_of(&s);
    assert_eq!(pads.len(), 2);
    // A adds a track and removes pad 2 in one edit. Its undo re-inserts the pad after pad 1
    // and removes the track, in that order.
    s.set_user(1);
    s.apply_named("Track and pad 2", vec![add_track(0), Op::Remove(ItemRef::new(ItemKind::Pad, pads[1].as_str()))]).unwrap();
    assert!(has_track(&s, 0));
    // B removes pad 1, the sibling the re-insert names. Pad 1 is not among A's objects, so the
    // conflict check passes, and the flip must fail as a whole.
    s.set_user(2);
    s.apply_named("Pad 1", vec![Op::Remove(ItemRef::new(ItemKind::Pad, pads[0].as_str()))]).unwrap();
    let (rev, len) = (s.rev(), s.entries().len());
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(!err.contains("has since changed"), "the conflict check must pass here: {err}");
    assert!(has_track(&s, 0), "the track removal that ran before the failed step is rolled back");
    assert_eq!((s.rev(), s.entries().len()), (rev, len), "a failed undo makes no commit");
    assert!(s.entries().iter().all(|e| e.applied || e.title != "Undo Track and pad 2"));
}

#[test]
fn redo_follows_the_same_rule() {
    let (_d, mut s) = open("redo");
    s.set_user(1);
    s.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    let uuid = uuid_of(&s, 0);
    s.apply_named("Net A", vec![set_net(&uuid, "NETA")]).unwrap();
    assert_eq!(net_of(&s, &uuid), "NETA");

    // Undo and redo the net change in turn, twice; nothing is left to redo afterwards.
    assert!(s.undo_for(1).unwrap());
    assert_eq!(net_of(&s, &uuid), "");
    assert!(s.redo_for(1).unwrap());
    assert_eq!(net_of(&s, &uuid), "NETA");
    assert!(s.undo_for(1).unwrap());
    assert!(s.redo_for(1).unwrap());
    assert_eq!(net_of(&s, &uuid), "NETA");
    assert!(!s.redo_for(1).unwrap(), "nothing left for user 1 to redo");
    assert!(has_track(&s, 0), "the track itself was never removed");
}

#[test]
fn refuse_redo_when_other_user_changed_the_object_since_my_undo() {
    let (_d, mut s) = open("redo-conflict");
    s.set_user(1);
    s.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    let uuid = uuid_of(&s, 0);
    s.apply_named("Net A", vec![set_net(&uuid, "NETA")]).unwrap();
    assert!(s.undo_for(1).unwrap());
    // B changes the track after A's undo, so A's redo would overwrite it.
    s.set_user(2);
    s.apply_named("Net B", vec![set_net(&uuid, "NETB")]).unwrap();
    let (rev, len) = (s.rev(), s.entries().len());
    let err = s.redo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains(&uuid), "{err}");
    assert_eq!(net_of(&s, &uuid), "NETB", "B's change stays");
    assert_eq!((s.rev(), s.entries().len()), (rev, len), "a refused redo makes no commit");
}

#[test]
fn undo_is_credited_to_the_user_it_undoes() {
    let (_d, mut s) = open("credit");
    s.set_user(1);
    s.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    // User 2 is current, but the undo is user 1's: it is not another user's change to user 1.
    s.set_user(2);
    assert!(s.undo_for(1).unwrap());
    let last = s.entries().last().unwrap().clone();
    assert_eq!(last.user, 1);
    assert!(last.title.starts_with("Undo "), "{}", last.title);
    assert!(s.redo_for(1).unwrap(), "user 2's session does not block user 1's redo");
    assert_eq!(s.entries().last().unwrap().user, 1);
}

#[test]
fn undo_and_redo_are_commits_with_change_sets() {
    let (_d, mut s) = open("change-set");
    s.set_user(1);
    let rx = s.subscribe();
    s.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    let uuid = uuid_of(&s, 0);
    assert!(s.undo_for(1).unwrap());
    assert!(s.redo_for(1).unwrap());
    let sets: Vec<_> = rx.try_iter().collect();
    assert_eq!(sets.len(), 3, "the edit, the undo and the redo each publish one change set");
    let is_track = |r: &ItemRef| r.kind == ItemKind::Track && r.uuid == uuid;
    assert!(sets[0].added.iter().any(is_track));
    assert!(sets[1].removed.iter().any(is_track), "the undo lists the track it removed");
    assert!(sets[2].added.iter().any(is_track), "the redo lists the track it restored");
    assert_eq!(sets[2].rev, s.rev());
}

#[test]
fn single_user_undo_unchanged() {
    let (_d, mut s) = open("single");
    for n in 0..3 {
        s.apply(vec![add_track(n)]).unwrap();
    }
    // Per-user undo with the only user removes the newest change, as undo does. The undo is a
    // commit, so the plain undo that follows undoes it (the track comes back) and the next one
    // removes track 2 again.
    assert!(s.undo_for(0).unwrap());
    assert!(!has_track(&s, 2) && has_track(&s, 1) && has_track(&s, 0));
    assert!(s.undo());
    assert!(has_track(&s, 2));
    assert!(s.undo());
    assert!(!has_track(&s, 2) && has_track(&s, 1));
    assert!(s.undo());
    assert!(!has_track(&s, 1) && has_track(&s, 0));
    assert!(s.undo());
    assert!(!has_track(&s, 0));
    assert!(!s.undo());
}

#[test]
fn whole_board_replacement_clashes_with_other_users_edits_both_ways() {
    // Case 1: user 1 replaces the whole board, user 2 then edits, user 1's undo_for is refused.
    let (_d1, mut s1) = open("whole-then-edit");
    let baseline = s1.board.clone();
    s1.set_user(1);
    s1.replace_board_undoable("Revert", baseline.clone());
    s1.set_user(2);
    s1.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    let rev1 = s1.rev();
    let err1 = s1.undo_for(1).unwrap_err().to_string();
    assert!(err1.contains("user 2"), "{err1}");
    assert!(err1.contains("whole board"), "{err1}");
    assert!(has_track(&s1, 0), "user 2's edit must not be overwritten");
    assert_eq!(s1.rev(), rev1);

    // Case 2: user 2 edits, user 1 then replaces the whole board, user 2's undo_for is refused.
    let (_d2, mut s2) = open("edit-then-whole");
    s2.set_user(2);
    s2.apply_named("Add track 0", vec![add_track(0)]).unwrap();
    s2.set_user(1);
    s2.replace_board_undoable("Revert", baseline);
    let rev2 = s2.rev();
    let err2 = s2.undo_for(2).unwrap_err().to_string();
    assert!(err2.contains("user 1"), "{err2}");
    assert!(err2.contains("whole board"), "{err2}");
    assert!(!has_track(&s2, 0), "board remains at user 1's replacement");
    assert_eq!(s2.rev(), rev2);
}
