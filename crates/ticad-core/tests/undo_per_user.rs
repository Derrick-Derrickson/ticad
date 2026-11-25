//! Per-user undo: each user's latest change is undone on its own, and refused when another user
//! has since changed an object it touches. With one user it is the ordinary undo.
use ticad_core::*;
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test") (generator_version "8.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
)
"#;

/// A temporary directory, removed when the guard is dropped.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

#[test]
fn undo_only_own_changes_and_refuse_on_conflict() {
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

    // Conflict: A adds track 3, then B changes that track's net; A's undo is refused and names
    // B and the track.
    s.set_user(1);
    s.apply_named("Add track 3", vec![add_track(3)]).unwrap();
    let uuid = uuid_of(&s, 3);
    s.set_user(2);
    s.apply_named("Net of track 3", vec![Op::SetNet { uuid: uuid.clone(), net: "CHANGED".into() }]).unwrap();
    let before = s.board.tracks.len();
    let err = s.undo_for(1).unwrap_err().to_string();
    assert!(err.contains("user 2"), "{err}");
    assert!(err.contains(&uuid), "{err}");
    assert_eq!(s.board.tracks.len(), before, "a refused undo changes nothing");
    assert!(has_track(&s, 3));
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
