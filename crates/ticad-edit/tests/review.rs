//! Review records stored with the board (T4.020, REQ_RUL_201, ARCH_UI_018).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::ops::ItemRef;
use ticad_core::{Op, Session};
use ticad_edit::review::{
    Anchor, Comment, Reply, Review, ReviewCommit, ReviewSet, Status, anchor_at, anchor_on, anchor_position,
};
use ticad_model::annot::Dimension;
use ticad_model::{ItemKind, Point};

const FOOTPRINT: &str = "11111111-1111-4111-8111-111111111111";
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (footprint "test:R" (layer "F.Cu") (uuid "11111111-1111-4111-8111-111111111111")
    (at 10 20)
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "22222222-2222-4222-8222-222222222222"))
    (pad "1" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "33333333-3333-4333-8333-333333333333"))
    (zone (net 0) (net_name "") (layer "F.Cu") (uuid "zone-in-footprint") (hatch edge 0.5)
      (polygon (pts (xy 11 21) (xy 13 21) (xy 13 23) (xy 11 23)))))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_review_{}_{}_{tag}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn board(&self) -> PathBuf {
        let path = self.0.join("board.kicad_pcb");
        std::fs::write(&path, BOARD).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn comment(id: &str, anchor: Anchor) -> Comment {
    Comment {
        id: id.into(),
        author: "Ada".into(),
        timestamp_ms: 1_700_000_000_123,
        status: Status::Open,
        assignee: None,
        text: "Check this clearance.\nSecond line with \"quotes\" and a \\ backslash.".into(),
        anchor,
        replies: Vec::new(),
    }
}

fn reply(id: &str) -> Reply {
    Reply { id: id.into(), author: "Grace".into(), timestamp_ms: 1_700_000_100_456, text: "Fixed \u{b5}".into() }
}

// req: REQ_RUL_201
#[test]
fn req_rul_201_comment_has_anchor_author_time_status_and_replies() {
    let tmp = TempDir::new("roundtrip");
    let path = tmp.board();
    let session = Session::open(&path).unwrap();
    let before = session.to_kicad_string();

    let mut set = ReviewSet::open(&path).unwrap();
    let on_object = comment("c-object", anchor_on(&session.board, FOOTPRINT).unwrap());
    let at_location = comment("c-location", anchor_at(Point::mm(3.5, -4.25)));
    set.apply(ReviewCommit::AddComment(on_object)).unwrap();
    set.apply(ReviewCommit::AddComment(at_location)).unwrap();
    set.apply(ReviewCommit::AddReply { comment: "c-object".into(), index: None, reply: reply("r1") }).unwrap();
    set.apply(ReviewCommit::SetStatus { comment: "c-object".into(), status: Status::Resolved }).unwrap();
    set.apply(ReviewCommit::Assign { comment: "c-object".into(), assignee: Some("Grace".into()) }).unwrap();
    set.apply(ReviewCommit::AddReview(Review {
        id: "v1".into(),
        title: "Layout review".into(),
        author: "Ada".into(),
        timestamp_ms: 1_700_000_200_000,
        reviewers: vec!["Grace".into()],
    }))
    .unwrap();
    set.save().unwrap();

    let loaded = ReviewSet::open(&path).unwrap();
    assert!(loaded.problems().is_empty(), "{:?}", loaded.problems());
    assert_eq!(loaded.comments().collect::<Vec<_>>(), set.comments().collect::<Vec<_>>());
    assert_eq!(loaded.reviews().collect::<Vec<_>>(), set.reviews().collect::<Vec<_>>());
    let c = loaded.comment("c-object").unwrap();
    assert_eq!(c.anchor, Anchor { x: 10_000_000, y: 20_000_000, object: Some(FOOTPRINT.into()) });
    assert_eq!((c.author.as_str(), c.timestamp_ms, c.status), ("Ada", 1_700_000_000_123, Status::Resolved));
    assert_eq!(c.assignee.as_deref(), Some("Grace"));
    assert_eq!(c.replies, vec![reply("r1")]);
    assert!(tmp.0.join("review/comment-c-object.toml").is_file());
    assert!(tmp.0.join("review/comment-c-location.toml").is_file());
    assert!(tmp.0.join("review/review-v1.toml").is_file());
    // Review records are not board content.
    assert_eq!(Session::open(&path).unwrap().to_kicad_string(), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), BOARD);
}

#[test]
fn comment_anchor_follows_moved_object() {
    let tmp = TempDir::new("follow");
    let path = tmp.board();
    let mut session = Session::open(&path).unwrap();
    let mut set = ReviewSet::open(&path).unwrap();
    set.apply(ReviewCommit::AddComment(comment("c1", anchor_on(&session.board, FOOTPRINT).unwrap()))).unwrap();
    set.save().unwrap();

    let moved = Point::mm(31.0, 42.0);
    session.apply(vec![Op::PlaceFootprint { reference: "R1".into(), pos: moved, angle: 0.0 }]).unwrap();
    let anchor = &set.comment("c1").unwrap().anchor;
    assert_eq!(anchor_position(anchor, &session.board), moved);

    assert_eq!(set.follow_objects(&session.board).unwrap().len(), 1);
    assert!(set.follow_objects(&session.board).unwrap().is_empty());
    set.save().unwrap();

    // The object is deleted: the anchor stays at the object's last location, also after a reload.
    session.apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, FOOTPRINT))]).unwrap();
    assert!(set.follow_objects(&session.board).unwrap().is_empty());
    let loaded = ReviewSet::open(&path).unwrap();
    assert_eq!(anchor_position(&loaded.comment("c1").unwrap().anchor, &session.board), moved);
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn add_and_commit(dir: &Path, board: &Path, id: &str) {
    let mut set = ReviewSet::open(board).unwrap();
    set.apply(ReviewCommit::AddComment(comment(id, anchor_at(Point::mm(1.0, 1.0))))).unwrap();
    set.save().unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", id]);
}

#[test]
fn comment_files_merge_without_conflict_when_two_users_add_threads() {
    let tmp = TempDir::new("merge");
    let board = tmp.board();
    let dir = tmp.0.as_path();
    git(dir, &["init", "-q"]);
    git(dir, &["symbolic-ref", "HEAD", "refs/heads/base"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "board"]);
    add_and_commit(dir, &board, "c0");

    git(dir, &["checkout", "-q", "-b", "ada"]);
    add_and_commit(dir, &board, "c-ada");
    git(dir, &["checkout", "-q", "base"]);
    git(dir, &["checkout", "-q", "-b", "grace"]);
    add_and_commit(dir, &board, "c-grace");
    git(dir, &["merge", "-q", "--no-edit", "ada"]);

    let set = ReviewSet::open(&board).unwrap();
    assert!(set.problems().is_empty(), "{:?}", set.problems());
    let ids: Vec<&str> = set.comments().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["c-ada", "c-grace", "c0"]);
}

#[test]
fn review_commits_return_their_inverse() {
    let tmp = TempDir::new("inverse");
    let path = tmp.board();
    let mut set = ReviewSet::open(&path).unwrap();
    let mut c = comment("c1", anchor_at(Point::mm(1.0, 2.0)));
    c.replies = vec![reply("r1"), reply("r2")];
    set.apply(ReviewCommit::AddComment(c.clone())).unwrap();
    for commit in [
        ReviewCommit::AddReply { comment: "c1".into(), index: None, reply: reply("r3") },
        ReviewCommit::RemoveReply { comment: "c1".into(), reply: "r1".into() },
        ReviewCommit::SetStatus { comment: "c1".into(), status: Status::Resolved },
        ReviewCommit::Assign { comment: "c1".into(), assignee: Some("Grace".into()) },
        ReviewCommit::SetAnchor { comment: "c1".into(), anchor: anchor_at(Point::ZERO) },
        ReviewCommit::RemoveComment { comment: "c1".into() },
    ] {
        let inverse = set.apply(commit.clone()).unwrap();
        set.apply(inverse).unwrap();
        assert_eq!(set.comment("c1"), Some(&c), "{commit:?}");
    }
    set.save().unwrap();
    let inverse = set.apply(ReviewCommit::RemoveComment { comment: "c1".into() }).unwrap();
    set.save().unwrap();
    assert!(!tmp.0.join("review/comment-c1.toml").exists());
    set.apply(inverse).unwrap();
    set.save().unwrap();
    assert_eq!(ReviewSet::open(&path).unwrap().comment("c1"), Some(&c));
}

#[test]
fn bad_commits_and_bad_files_are_refused_without_losing_other_threads() {
    let tmp = TempDir::new("bad");
    let path = tmp.board();
    let mut set = ReviewSet::open(&path).unwrap();
    let c = comment("c1", anchor_at(Point::ZERO));
    set.apply(ReviewCommit::AddComment(c.clone())).unwrap();
    assert!(set.apply(ReviewCommit::AddComment(c.clone())).is_err());
    assert!(set.apply(ReviewCommit::AddComment(comment("../x", anchor_at(Point::ZERO)))).is_err());
    assert!(set.apply(ReviewCommit::RemoveComment { comment: "none".into() }).is_err());
    set.save().unwrap();

    let conflicted = "<<<<<<< HEAD\nid = \"c2\"\n=======\n>>>>>>> other\n";
    std::fs::write(tmp.0.join("review/comment-c2.toml"), conflicted).unwrap();
    // A thread whose id is not the one in its file name would be saved to a second file.
    std::fs::copy(tmp.0.join("review/comment-c1.toml"), tmp.0.join("review/comment-copy.toml")).unwrap();
    let mut loaded = ReviewSet::open(&path).unwrap();
    assert_eq!(loaded.problems().len(), 2);
    assert_eq!(loaded.comments().count(), 1);
    loaded.save().unwrap();
    assert_eq!(std::fs::read_to_string(tmp.0.join("review/comment-c2.toml")).unwrap(), conflicted);
}

#[test]
fn comment_anchors_on_other_object_kinds() {
    let tmp = TempDir::new("kinds");
    let path = tmp.board();
    let mut session = Session::open(&path).unwrap();
    let pad = "33333333-3333-4333-8333-333333333333";
    assert_eq!(anchor_on(&session.board, pad), Some(Anchor { x: 11_000_000, y: 20_000_000, object: Some(pad.into()) }));
    assert_eq!(anchor_on(&session.board, "no-such-object"), None);
    assert_eq!(anchor_on(&session.board, ""), None);

    session.board.dimensions.push(Dimension {
        uuid: "dimension".into(),
        last: [Point::mm(0.0, 0.0), Point::mm(4.0, 2.0)],
        ..Dimension::default()
    });
    let at = |uuid| anchor_on(&session.board, uuid).map(|a| Point::new(a.x, a.y));
    assert_eq!(at("zone-in-footprint"), Some(Point::mm(12.0, 22.0)));
    assert_eq!(at("dimension"), Some(Point::mm(2.0, 1.0)));
}

#[test]
fn adding_a_record_never_overwrites_a_file_that_did_not_load() {
    let tmp = TempDir::new("clobber");
    let path = tmp.board();
    std::fs::create_dir_all(tmp.0.join("review")).unwrap();
    let conflicted = "<<<<<<< HEAD\n=======\n>>>>>>> other\n";
    std::fs::write(tmp.0.join("review/comment-c1.toml"), conflicted).unwrap();
    let mut set = ReviewSet::open(&path).unwrap();
    assert!(set.apply(ReviewCommit::AddComment(comment("c1", anchor_at(Point::ZERO)))).is_err());
    // A thread that arrived after the set was opened, as from `git pull`.
    std::fs::write(tmp.0.join("review/comment-c2.toml"), conflicted).unwrap();
    assert!(set.apply(ReviewCommit::AddComment(comment("c2", anchor_at(Point::ZERO)))).is_err());
    set.save().unwrap();
    for name in ["comment-c1.toml", "comment-c2.toml"] {
        assert_eq!(std::fs::read_to_string(tmp.0.join("review").join(name)).unwrap(), conflicted);
    }

    // Undoing a removal before it is saved is still allowed.
    set.apply(ReviewCommit::AddComment(comment("c3", anchor_at(Point::ZERO)))).unwrap();
    set.save().unwrap();
    let inverse = set.apply(ReviewCommit::RemoveComment { comment: "c3".into() }).unwrap();
    set.apply(inverse).unwrap();
}
