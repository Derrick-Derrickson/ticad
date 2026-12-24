//! A read-only session: the commit layer refuses everything but review commits (T4.021).
use std::path::Path;
use ticad_core::*;
use ticad_model::*;

fn open() -> Session {
    let board = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    Session::open(board).unwrap()
}

/// One track at a distinct place.
fn add_track(s: &Session, n: usize) -> Op {
    Op::AddTrack(Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0 + n as f64, 90.0), b: Point::mm(12.0 + n as f64, 90.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: s.board.tracks[0].net,
        locked: false,
        uuid: String::new(),
    })
}

/// What a refused edit must leave alone.
fn state(s: &mut Session) -> (u64, Vec<session::Entry>, String) {
    (s.rev(), s.entries(), s.to_kicad_string())
}

fn refused(r: Result<(), SessionError>) {
    assert_eq!(r.expect_err("the edit was accepted").to_string(), "Board is open read-only");
}

#[test]
fn read_only_session_refuses_edit_commits() {
    let mut s = open();
    // One applied and one undone edit, and a checkpoint, from before the board was made read-only.
    for n in 0..2 {
        let op = add_track(&s, n);
        s.apply(vec![op]).unwrap();
    }
    assert!(s.undo());
    s.checkpoint("before");
    assert!(!s.read_only());
    s.set_read_only();
    assert!(s.read_only());
    let before = state(&mut s);

    let op = add_track(&s, 5);
    refused(s.apply(vec![op.clone()]));
    refused(s.apply_named("Route", vec![op.clone()]));
    refused(s.apply_with_lock_override(vec![op.clone()]));
    refused(s.set_netclasses(Vec::new(), Default::default()));
    refused(s.replay_journal_commit("Route", 0, &["NEW".to_owned()], vec![op.clone()], 0));
    assert!(!s.board.nets.iter().any(|n| n == "NEW"), "a refused commit interns no net");
    let mark = s.begin_scope();
    refused(s.apply(vec![op.clone()]));
    s.abort_scope(mark);

    // History moves and whole-board replacements are edits too.
    let id = s.entries()[0].id;
    assert!(!s.undo_allowed() && !s.redo_allowed());
    assert!(!s.undo());
    assert!(!s.redo());
    assert!(!s.jump_to(s.entries()[1].id));
    refused(s.undo_for(0).map(drop));
    refused(s.restore("before"));
    refused(s.reload_rules());
    assert!(!s.replace_board(Board::new()));
    assert!(!s.replace_board_undoable("Replace", Board::new()));
    // Jumping to where the board already is changes nothing and is allowed.
    assert!(s.jump_to(id));
    assert!(state(&mut s) == before);

    // A working copy of a read-only board is read-only as well.
    let mut copy = s.working_copy();
    refused(copy.apply(vec![op]));

    // Queries are unaffected.
    s.index();
    assert!(s.snapshot().rev == s.rev());
}

#[test]
fn read_only_session_accepts_review_commits() {
    let mut s = open();
    s.set_read_only();
    let tracks = s.board.tracks.len();

    let op = add_track(&s, 0);
    s.apply_review("Add review mark", vec![op]).unwrap();
    assert_eq!(s.board.tracks.len(), tracks + 1);
    assert_eq!(s.history(), ["Add review mark"]);

    // Review commits can be taken back and put back.
    assert!(s.undo_allowed());
    assert!(s.undo());
    assert_eq!(s.board.tracks.len(), tracks);
    assert!(s.redo_allowed());
    assert!(s.redo());
    assert_eq!(s.board.tracks.len(), tracks + 1);
    assert!(s.undo_for(0).unwrap());
    assert_eq!(s.board.tracks.len(), tracks);
    assert!(s.redo_for(0).unwrap());
    assert_eq!(s.board.tracks.len(), tracks + 1);

    // Several review commits in one scope make one review entry.
    s.begin_scope();
    for n in 1..3 {
        let op = add_track(&s, n);
        s.apply_review("Add review mark", vec![op]).unwrap();
    }
    s.end_scope("Two marks");
    // A reader over the snapshot knows the flag, and that the scope's entry can be undone.
    let reader = Session::from_snapshot(&s.snapshot(), None);
    assert!(reader.read_only() && reader.undo_allowed() && !reader.redo_allowed());
    assert!(s.undo());
    assert_eq!(s.board.tracks.len(), tracks + 1);
    assert!(s.redo());

    // Accepting review commits does not open the way for edits.
    let op = add_track(&s, 7);
    refused(s.apply(vec![op]));
    assert!(s.read_only());
}

#[test]
fn scope_with_an_edit_commit_is_not_a_review_entry() {
    let mut s = open();
    s.begin_scope();
    let a = add_track(&s, 0);
    s.apply(vec![a]).unwrap();
    let b = add_track(&s, 1);
    s.apply_review("Add review mark", vec![b]).unwrap();
    s.end_scope("Mixed");
    s.set_read_only();
    assert!(!s.undo_allowed());
    assert!(!s.undo());
}
