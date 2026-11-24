use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use ticad_core::snapshot::Part;
use ticad_core::*;
use ticad_model::*;

fn board(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name)
}

fn open() -> Session {
    Session::open(board("pic_programmer/pic_programmer.kicad_pcb")).unwrap()
}

/// A track of 1 mm at a position that does not depend on the revision.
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

fn add_track(s: &mut Session, x: f64) {
    let net = s.board.tracks[0].net;
    s.apply(vec![Op::AddTrack(track(net, x))]).unwrap();
}

#[test]
fn snapshot_unchanged_by_later_commits() {
    let mut s = open();
    let before = s.snapshot();
    let rev = before.rev;
    let tracks = before.board.tracks.len();
    for i in 0..20 {
        add_track(&mut s, 10.0 + i as f64);
    }
    assert!(s.snapshot().rev > rev);
    assert_eq!(before.rev, rev, "an old snapshot keeps its revision");
    assert_eq!(before.board.tracks.len(), tracks, "an old snapshot keeps its board");
    assert_eq!(s.snapshot().board.tracks.len(), tracks + 20);
}

#[test]
fn latest_load_never_blocks_writer() {
    const COMMITS: u64 = 10_000;
    let mut s = open();
    let latest = s.latest();
    let base = s.board.tracks.len() as u64;
    let start_rev = s.rev();
    let done = AtomicBool::new(false);
    let reads = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                let mut last = 0u64;
                while !done.load(Ordering::Acquire) {
                    let snap = latest.load();
                    // Whole revisions only: every commit adds exactly one track.
                    assert!(snap.rev >= last, "revisions went backwards: {} after {last}", snap.rev);
                    assert_eq!(snap.board.tracks.len() as u64, base + (snap.rev - start_rev));
                    last = snap.rev;
                    reads.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        let net = s.board.tracks[0].net;
        for i in 0..COMMITS {
            s.apply(vec![Op::AddTrack(track(net, 10.0 + (i % 500) as f64 * 0.01))]).unwrap();
        }
        done.store(true, Ordering::Release);
    });
    assert_eq!(s.rev(), start_rev + COMMITS);
    assert_eq!(latest.load().rev, s.rev());
    assert!(reads.load(Ordering::Relaxed) > 0);
}

#[test]
fn derived_part_tagged_with_its_revision() {
    let mut s = open();
    let idx = s.index();
    let snap = s.snapshot();
    assert!(snap.index().is_some(), "the index is current for the revision it was built for");
    assert!(snap.connectivity().is_none(), "a part not yet computed is absent");
    // A later commit makes the index of the earlier revision stale: it is no longer presented.
    add_track(&mut s, 50.0);
    let next = s.snapshot();
    assert!(next.index().is_none(), "an older revision's index is never current");
    assert!(snap.index().is_some(), "the old snapshot still answers for its own revision");
    // A part computed for an older revision is refused; the current one is kept.
    assert!(!s.attach(snap.rev, Part::Index(idx)));
    assert!(s.snapshot().index().is_none());
    let fresh = s.index();
    assert!(s.snapshot().index().is_some());
    assert!(Arc::ptr_eq(s.snapshot().index().unwrap(), &fresh));
    add_track(&mut s, 60.0);
    assert!(s.snapshot().index().is_none());
}

#[test]
fn part_tag_must_match_the_snapshot_revision() {
    let s = open();
    let snap = s.snapshot();
    let empty = || Part::Violations(Arc::new(Vec::new()));
    // A part tagged with the snapshot's own revision is current.
    assert!(snap.with_part(snap.rev, empty()).violations().is_some());
    // A part tagged with any other revision is never returned as current.
    assert!(snap.with_part(snap.rev + 1, empty()).violations().is_none());
    assert!(snap.with_part(snap.rev.wrapping_sub(1), empty()).violations().is_none());
    // The original snapshot is untouched by attaching.
    assert!(snap.violations().is_none());
}

#[test]
fn old_snapshot_freed_when_last_reader_drops_it() {
    let mut s = open();
    let old = s.snapshot();
    let weak = Arc::downgrade(&old);
    drop(old);
    // Nothing else holds the old version now: the session has moved on.
    add_track(&mut s, 20.0);
    assert!(weak.upgrade().is_none());
}
