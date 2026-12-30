use std::collections::HashSet;
use std::path::Path;
use ticad_core::*;
use ticad_core::Branch;
use ticad_model::*;

fn board(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name)
}

fn open() -> Session {
    Session::open(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap()
}

/// A track of 1 mm at a position (its uuid is assigned when it is added).
fn track(net: NetId, x: f64) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point::mm(x, 100.0), b: Point::mm(x + 1.0, 100.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: String::new(),
    }
}

/// Non-empty net names of the board, in net-table order.
fn net_names(s: &Session) -> Vec<String> {
    s.board.nets.iter().filter(|n| !n.is_empty()).cloned().collect()
}

/// A net name different from every name in `avoid`.
fn other_net(s: &Session, avoid: &[&str]) -> String {
    net_names(s).into_iter().find(|n| !avoid.contains(&n.as_str())).expect("board has a spare net")
}

#[test]
fn checkpoint_costs_only_changed_chunks() {
    let mut s = open();
    assert!(s.board.tracks.chunk_count() >= 2, "needs a track store of more than one chunk");
    s.checkpoint("a");
    let first = s.board.tracks.iter().next().unwrap().clone();
    let cur = s.board.nets[first.net.0 as usize].clone();
    let target = other_net(&s, &[cur.as_str()]);
    s.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: target }]).unwrap();
    let cp = s.checkpoint_board("a").unwrap();
    // Only the chunk holding the edited track was copied; every other chunk is shared.
    assert_eq!(s.board.tracks.shared_chunks(&cp.tracks), s.board.tracks.chunk_count() - 1);
    assert_eq!(s.board.footprints.shared_chunks(&cp.footprints), s.board.footprints.chunk_count());
}

#[test]
fn branch_accept_is_one_undo_step() {
    let mut s = open();
    let net = s.board.tracks[0].net;
    let before_bytes = s.to_kicad_string();
    let n_tracks = s.board.tracks.len();
    let n_hist = s.entries().len();
    let rev = s.rev();

    let mut b = s.branch();
    b.apply(vec![Op::AddTrack(track(net, 10.0)), Op::AddTrack(track(net, 11.0))]).unwrap();
    b.apply(vec![Op::AddTrack(track(net, 12.0))]).unwrap();
    assert_eq!(b.board().tracks.len(), n_tracks + 3);
    // The branch's commits are private: the main line has not moved.
    assert_eq!(s.rev(), rev);
    assert_eq!(s.board.tracks.len(), n_tracks);

    let expect = b.board().clone();
    s.accept(b, "agent run").unwrap();
    assert_eq!(s.board.tracks.len(), n_tracks + 3);
    // The main line now holds exactly the branch's board: same items, same uuids, same nets.
    assert!(s.board.tracks == expect.tracks);
    assert!(s.board.vias == expect.vias);
    assert!(s.board.nets == expect.nets);
    assert_eq!(s.entries().len(), n_hist + 1);
    assert_eq!(s.history().last().map(String::as_str), Some("agent run"));

    s.undo();
    assert_eq!(s.board.tracks.len(), n_tracks);
    assert_eq!(s.to_kicad_string(), before_bytes);
}

#[test]
fn branch_discard_leaves_board_unchanged() {
    let s = open();
    let net = s.board.tracks[0].net;
    let before_bytes = s.to_kicad_string();
    let rev = s.rev();
    let n_hist = s.entries().len();
    let n_tracks = s.board.tracks.len();

    let mut b = s.branch();
    b.apply(vec![Op::AddTrack(track(net, 10.0))]).unwrap();
    assert_eq!(b.board().tracks.len(), n_tracks + 1);
    b.discard();

    assert_eq!(s.rev(), rev);
    assert_eq!(s.entries().len(), n_hist);
    assert_eq!(s.board.tracks.len(), n_tracks);
    assert_eq!(s.to_kicad_string(), before_bytes);
}

#[test]
fn branch_accept_after_main_moved_is_refused_or_rebased() {
    let mut s = open();
    let first = s.board.tracks.iter().next().unwrap().clone();
    let cur = s.board.nets[first.net.0 as usize].clone();
    let mine = other_net(&s, &[cur.as_str()]);
    let theirs = other_net(&s, &[cur.as_str(), mine.as_str()]);

    // The branch changes a track, and then the main line changes the same track.
    let mut b = s.branch();
    b.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: mine }]).unwrap();
    s.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: theirs }]).unwrap();
    let rev = s.rev();
    let before_bytes = s.to_kicad_string();
    let n_hist = s.entries().len();

    let err = s.accept(b, "agent run").unwrap_err();
    assert!(err.to_string().contains(&first.uuid), "message names the object: {err}");
    assert_eq!(s.rev(), rev);
    assert_eq!(s.entries().len(), n_hist);
    assert_eq!(s.to_kicad_string(), before_bytes);
}

#[test]
fn branch_accept_after_main_moved_elsewhere_applies() {
    let mut s = open();
    let net = s.board.tracks[0].net;
    let first = s.board.tracks.iter().next().unwrap().clone();
    let cur = s.board.nets[first.net.0 as usize].clone();
    let mine = other_net(&s, &[cur.as_str()]);
    let n_tracks = s.board.tracks.len();

    let mut b = s.branch();
    b.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: mine.clone() }]).unwrap();
    // The main line changes a different object (a new track) in the meantime.
    s.apply(vec![Op::AddTrack(track(net, 50.0))]).unwrap();

    s.accept(b, "agent run").unwrap();
    assert_eq!(s.board.tracks.len(), n_tracks + 1);
    assert_eq!(s.board.nets[s.board.tracks.by_uuid(&first.uuid).and_then(|i| s.board.tracks.get(i)).unwrap().net.0 as usize], mine);
}

/// The uuid of the track a branch commit just added: the one not in `before`.
fn new_track_uuid(b: &Branch, before: &HashSet<String>) -> String {
    let added: Vec<String> = b.board().tracks.iter().map(|t| t.uuid.clone()).filter(|u| !before.contains(u)).collect();
    assert_eq!(added.len(), 1, "exactly one new track");
    added[0].clone()
}

fn track_uuids(b: &Board) -> HashSet<String> {
    b.tracks.iter().map(|t| t.uuid.clone()).collect()
}

#[test]
fn branch_edits_item_added_on_branch() {
    let mut s = open();
    let net = s.board.tracks[0].net;
    let other = other_net(&s, &[s.board.nets[net.0 as usize].as_str()]);
    let n_tracks = s.board.tracks.len();

    let mut b = s.branch();
    let before = track_uuids(b.board());
    b.apply(vec![Op::AddTrack(track(net, 10.0))]).unwrap();
    let uuid = new_track_uuid(&b, &before);
    // A later branch commit names the track the earlier one added, by the uuid it was given.
    b.apply(vec![Op::SetNet { uuid: uuid.clone(), net: other.clone() }]).unwrap();
    let expect = b.board().clone();

    s.accept(b, "agent run").unwrap();
    assert_eq!(s.board.tracks.len(), n_tracks + 1);
    assert!(s.board.tracks == expect.tracks);
    let landed = s.board.tracks.by_uuid(&uuid).and_then(|i| s.board.tracks.get(i)).expect("track landed under its branch uuid");
    assert_eq!(s.board.net_name(landed.net), other);
}

#[test]
fn branch_removes_item_added_on_branch() {
    let mut s = open();
    let net = s.board.tracks[0].net;
    let n_tracks = s.board.tracks.len();
    let before_bytes = s.to_kicad_string();

    let mut b = s.branch();
    let before = track_uuids(b.board());
    b.apply(vec![Op::AddTrack(track(net, 10.0))]).unwrap();
    let uuid = new_track_uuid(&b, &before);
    b.apply(vec![Op::RemoveTrack { uuid: uuid.clone() }]).unwrap();
    // Added and removed on the branch: the net change is the board as it was.
    let expect = b.board().clone();

    s.accept(b, "agent run").unwrap();
    assert_eq!(s.board.tracks.len(), n_tracks);
    assert!(s.board.tracks == expect.tracks);
    assert!(s.board.tracks.by_uuid(&uuid).is_none());
    assert_eq!(s.to_kicad_string(), before_bytes);
}

#[test]
fn branch_accept_lands_new_net_on_the_same_net() {
    let mut s = open();
    let first = s.board.tracks.iter().next().unwrap().clone();
    let cur = s.board.nets[first.net.0 as usize].clone();

    let mut b = s.branch();
    // The branch interns a name the main line has never seen, and puts a track on it.
    b.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: "BRANCH_ONLY_NET".into() }]).unwrap();
    let net = b.board().net("BRANCH_ONLY_NET").expect("branch interned the net");
    let before = track_uuids(b.board());
    b.apply(vec![Op::AddTrack(track(net, 10.0))]).unwrap();
    let uuid = new_track_uuid(&b, &before);
    let expect = b.board().clone();

    s.accept(b, "agent run").unwrap();
    assert!(s.board.tracks == expect.tracks);
    assert!(s.board.nets == expect.nets);
    let landed = s.board.tracks.by_uuid(&uuid).and_then(|i| s.board.tracks.get(i)).unwrap();
    assert_eq!(s.board.net_name(landed.net), "BRANCH_ONLY_NET");
    assert_ne!(cur, "BRANCH_ONLY_NET");
}

#[test]
fn branch_accept_refused_when_main_interned_a_different_net_index() {
    let mut s = open();
    let first = s.board.tracks.iter().next().unwrap().clone();
    let second = s.board.tracks.iter().nth(1).unwrap().clone();

    let mut b = s.branch();
    b.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: "BRANCH_ONLY_NET".into() }]).unwrap();
    let net = b.board().net("BRANCH_ONLY_NET").unwrap();
    b.apply(vec![Op::AddTrack(track(net, 10.0))]).unwrap();
    // The main line interns a different name at the index the branch gave its own name. It
    // changes another track, so only the net tables can refuse the accept.
    s.apply(vec![Op::SetNet { uuid: second.uuid.clone(), net: "MAIN_ONLY_NET".into() }]).unwrap();
    let rev = s.rev();
    let before_bytes = s.to_kicad_string();
    let n_hist = s.entries().len();
    let n_tracks = s.board.tracks.len();

    let err = s.accept(b, "agent run").unwrap_err();
    assert!(err.to_string().contains("net table"), "message names the cause: {err}");
    assert_eq!(s.rev(), rev);
    assert_eq!(s.entries().len(), n_hist);
    assert_eq!(s.board.tracks.len(), n_tracks);
    assert_eq!(s.board.net("BRANCH_ONLY_NET"), None);
    assert_eq!(s.to_kicad_string(), before_bytes);
}

#[test]
fn branch_board_settings_refused_when_main_moved() {
    let mut s = open();
    let mut b = s.branch();
    b.apply(vec![Op::SetSetting { path: "rules.clearance".into(), value: Value::Length(200_000) }]).unwrap();
    let first = s.board.tracks.iter().next().unwrap().clone();
    let cur = s.board.nets[first.net.0 as usize].clone();
    let mine = other_net(&s, &[cur.as_str()]);
    s.apply(vec![Op::SetNet { uuid: first.uuid.clone(), net: mine }]).unwrap();
    let rev = s.rev();

    let err = s.accept(b, "agent run").unwrap_err();
    assert!(err.to_string().contains("board settings"), "message names the cause: {err}");
    assert_eq!(s.rev(), rev);
}

#[test]
fn working_copy_log_does_not_describe_a_replaced_board() {
    let mut s = open();
    let other = Board::clone(&s.board);
    let mut copy = s.working_copy();
    assert!(copy.log_complete());
    assert!(copy.replace_board_undoable("Replaced", other.clone()));
    assert!(!copy.log_complete());
    assert!(copy.undo() && copy.redo());
    assert!(!copy.log_complete());
    let mut copy = s.working_copy();
    assert!(copy.replace_board(other.clone()));
    assert!(!copy.log_complete());
    // An ordinary session keeps no log for a replacement to spoil.
    assert!(s.replace_board_undoable("Replaced", other));
    assert!(s.log_complete());
}
