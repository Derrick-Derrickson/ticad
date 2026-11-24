use std::path::Path;
use ticad_core::*;
use ticad_model::*;

fn board(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name)
}

fn open() -> Session {
    Session::open(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap()
}

/// Add one track at a distinct place; each call is a different commit.
fn add_track(s: &mut Session, n: usize) -> Op {
    let net = s.board.tracks[0].net;
    Op::AddTrack(Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0 + n as f64, 90.0), b: Point::mm(12.0 + n as f64, 90.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: String::new(),
    })
}

/// The tracks of the board as text: equal strings mean equal boards for this purpose.
fn tracks(s: &Session) -> Vec<String> {
    s.board.tracks.iter().map(|t| format!("{t:?}")).collect()
}

// req: REQ_UI_175
#[test]
fn req_ui_175_undo_depth_setting() {
    let mut s = open();
    s.set_depth(3);
    for n in 0..5 {
        let op = add_track(&mut s, n);
        s.apply(vec![op]).unwrap();
    }
    // Only the three newest commits are kept, so only three can be undone.
    let mut undone = 0;
    while s.undo() {
        undone += 1;
    }
    assert_eq!(undone, 3);

    // Raising the depth affects commits made from now on; the dropped ones stay dropped.
    s.set_depth(10);
    for n in 0..12 {
        let op = add_track(&mut s, 20 + n);
        s.apply(vec![op]).unwrap();
    }
    let mut undone = 0;
    while s.undo() {
        undone += 1;
    }
    assert_eq!(undone, 10);
}

#[test]
fn history_list_names_each_operation() {
    let mut s = open();
    s.set_user(2);
    let fp = s.board.footprints[0].reference.clone();
    let track = add_track(&mut s, 0);
    s.apply_named("Route track", vec![track.clone()]).unwrap();
    let uuid = s.board.tracks.iter().find(|x| x.endpoints().0 == Point::mm(10.0, 90.0)).unwrap().uuid.clone();
    s.apply_named("Delete track", vec![Op::RemoveTrack { uuid }]).unwrap();
    s.apply_named("Move U1", vec![Op::PlaceFootprint { reference: fp.clone(), pos: Point::mm(50.0, 50.0), angle: 90.0 }]).unwrap();
    let op = add_track(&mut s, 3);
    s.apply_named("Add track", vec![op]).unwrap();
    s.apply_named("Move again", vec![Op::PlaceFootprint { reference: fp, pos: Point::mm(60.0, 60.0), angle: 0.0 }]).unwrap();

    let names: Vec<String> = s.entries().iter().map(|e| e.title.clone()).collect();
    assert_eq!(names, ["Route track", "Delete track", "Move U1", "Add track", "Move again"]);
    let entries = s.entries();
    assert!(entries.iter().all(|e| e.applied && e.user == 2));
    assert!(entries.windows(2).all(|w| w[0].id < w[1].id), "ids must increase");

    // Undo moves the marker; undone entries stay in the list.
    assert!(s.undo());
    assert!(s.undo());
    let entries = s.entries();
    assert_eq!(entries.len(), 5);
    let applied: Vec<bool> = entries.iter().map(|e| e.applied).collect();
    assert_eq!(applied, [true, true, true, false, false]);

    // Unnamed commits are titled by what they did.
    let op = add_track(&mut s, 5);
    s.apply(vec![op]).unwrap();
    assert_eq!(s.entries().last().unwrap().title, "+1 tracks");
    assert_eq!(s.history().len(), 4);
}

// req: REQ_UI_178
#[test]
fn req_ui_178_jump_to_any_history_entry() {
    let mut s = open();
    let base = tracks(&s);
    let mut states = vec![base.clone()];
    for n in 0..6 {
        let op = add_track(&mut s, n);
        s.apply_named(&format!("Track {n}"), vec![op]).unwrap();
        states.push(tracks(&s));
    }
    let ids: Vec<u64> = s.entries().iter().map(|e| e.id).collect();
    assert_eq!(ids.len(), 6);

    // Jump back four entries: the board is the state recorded at entry 2.
    assert!(s.jump_to(ids[1]));
    assert_eq!(tracks(&s), states[2]);
    // Forward two entries from there.
    assert!(s.jump_to(ids[3]));
    assert_eq!(tracks(&s), states[4]);
    // To the newest and to the very beginning.
    assert!(s.jump_to(ids[5]));
    assert_eq!(tracks(&s), states[6]);
    assert!(s.jump_to(ids[0]));
    assert_eq!(tracks(&s), states[1]);

    // A jump is not a new entry, and entry IDs are unchanged.
    let after: Vec<u64> = s.entries().iter().map(|e| e.id).collect();
    assert_eq!(after, ids);
    assert!(!s.jump_to(9_999_999), "unknown entry is refused");
}
