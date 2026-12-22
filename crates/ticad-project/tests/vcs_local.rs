//! Local Git operations through `Vcs` (T4.010, REQ_UI_240). The `git` command line is used only
//! to check what ticad wrote; ticad itself never runs it.

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_project::{Change, Vcs, VcsError, VcsRepo};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_vcs_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BOARD: &str = "pic_programmer.kicad_pcb";

/// A project directory holding the corpus board as ticad saves it, so later saves are comparable.
fn project(tag: &str) -> (TempDir, PathBuf, Engine) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer").join(BOARD);
    let scratch = TempDir::new(&format!("{tag}_source"));
    std::fs::copy(&source, scratch.0.join(BOARD)).unwrap();
    let dir = TempDir::new(tag);
    let board = dir.0.join(BOARD);
    let mut e = Engine::new();
    e.open(&scratch.0.join(BOARD)).unwrap();
    e.save(Some(&board)).unwrap();
    e.open(&board).unwrap();
    (dir, board, e)
}

/// Sets the identity in the repository's own configuration, so the test does not depend on the
/// user's.
fn identity(dir: &Path) {
    git(dir, &["config", "user.name", "Test Author"]);
    git(dir, &["config", "user.email", "author@example.invalid"]);
    git(dir, &["config", "core.autocrlf", "false"]);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().expect("run git");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn move_part(e: &mut Engine) {
    let r = ticad_edit::commands::registry().invoke(e, "place.move", Params::new().text("reference", "U3").text("x", "140").text("y", "60"));
    assert!(!r.is_error, "{}", r.text);
}

fn board_status(repo: &VcsRepo) -> Option<(Option<Change>, Option<Change>)> {
    repo.status().unwrap().into_iter().find(|f| f.path == BOARD).map(|f| (f.staged, f.unstaged))
}

// req: REQ_UI_240
#[test]
fn req_ui_240_init_status_stage_commit() {
    let (dir, board, mut e) = project("cycle");
    let mut repo = VcsRepo::init(&dir.0).unwrap();
    identity(&dir.0);
    assert_eq!(board_status(&repo), Some((None, Some(Change::New))));
    assert!(repo.log(10).unwrap().is_empty());
    assert!(matches!(repo.commit("nothing"), Err(VcsError::NothingStaged)));

    assert_eq!(repo.stage(&[Path::new(BOARD)]).unwrap(), 1);
    assert_eq!(board_status(&repo), Some((Some(Change::New), None)));
    repo.commit("Add board").unwrap();
    assert_eq!(board_status(&repo), None);

    move_part(&mut e);
    e.save(Some(&board)).unwrap();
    assert_eq!(board_status(&repo), Some((None, Some(Change::Modified))));
    assert_eq!(repo.stage(&[&board]).unwrap(), 1);
    assert_eq!(board_status(&repo), Some((Some(Change::Modified), None)));
    assert_eq!(repo.unstage(&[Path::new(BOARD)]).unwrap(), 1);
    assert_eq!(board_status(&repo), Some((None, Some(Change::Modified))));
    repo.stage(&[Path::new(BOARD)]).unwrap();
    let second = repo.commit("Move U3").unwrap();

    let log = repo.log(10).unwrap();
    assert_eq!(log.iter().map(|c| c.summary.as_str()).collect::<Vec<_>>(), ["Move U3", "Add board"]);
    assert_eq!(log[0].id, second.id);
    assert_eq!(log[0].author, "Test Author");
    assert_eq!(log[0].email, "author@example.invalid");
    assert_eq!(repo.log(1).unwrap().len(), 1);

    let theirs = git(&dir.0, &["log", "--format=%H%x09%an%x09%ae%x09%s"]);
    let ours: String = log.iter().map(|c| format!("{}\t{}\t{}\t{}\n", c.id, c.author, c.email, c.summary)).collect();
    assert_eq!(theirs, ours);
    assert_eq!(git(&dir.0, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(repo.read_blob(&second.id, Path::new(BOARD)).unwrap(), std::fs::read(&board).unwrap());
    assert_ne!(repo.read_blob(&log[1].id, Path::new(BOARD)).unwrap(), std::fs::read(&board).unwrap());
}

#[test]
fn vcs_unchanged_board_has_empty_diff() {
    let (dir, board, _) = project("unchanged");
    let mut repo = VcsRepo::init(&dir.0).unwrap();
    identity(&dir.0);
    repo.stage(&[Path::new(".")]).unwrap();
    repo.commit("Add project").unwrap();

    let mut e = Engine::new();
    e.open(&board).unwrap();
    e.save(Some(&board)).unwrap();
    assert_eq!(board_status(&repo), None);
    assert_eq!(git(&dir.0, &["diff", "--", BOARD]), "");
    // ticad's local history is beside the board, and was not committed with the project.
    assert!(dir.0.join(".pic_programmer.ticad-history").is_dir());
    assert!(!git(&dir.0, &["ls-files"]).contains("ticad-"));
    assert!(repo.status().unwrap().iter().all(|f| !f.path.contains("ticad-")));
}

#[test]
fn vcs_stage_and_unstage_follow_deletions_and_directories() {
    let dir = TempDir::new("paths");
    let mut repo = VcsRepo::init(&dir.0).unwrap();
    identity(&dir.0);
    std::fs::create_dir(dir.0.join("lib")).unwrap();
    std::fs::write(dir.0.join("lib/a[1].txt"), "a").unwrap();
    std::fs::write(dir.0.join("lib/b.txt"), "b").unwrap();
    std::fs::write(dir.0.join("library.txt"), "c").unwrap();
    assert_eq!(repo.stage(&[Path::new("lib")]).unwrap(), 2);
    assert_eq!(git(&dir.0, &["diff", "--cached", "--name-only"]), "lib/a[1].txt\nlib/b.txt\n");
    repo.commit("Add lib").unwrap();

    std::fs::remove_file(dir.0.join("lib/b.txt")).unwrap();
    assert_eq!(repo.stage(&[Path::new("lib/b.txt")]).unwrap(), 1);
    assert_eq!(git(&dir.0, &["diff", "--cached", "--name-status"]), "D\tlib/b.txt\n");
    assert_eq!(repo.unstage(&[Path::new(".")]).unwrap(), 1);
    assert_eq!(git(&dir.0, &["diff", "--cached", "--name-status"]), "");
    assert!(!dir.0.join("lib/b.txt").exists(), "unstaging leaves the working tree alone");

    assert!(matches!(repo.stage(&[Path::new("missing.txt")]), Err(VcsError::NoSuchPath(_))));
    assert!(matches!(repo.stage(&[Path::new("../outside")]), Err(VcsError::OutsideRepository(_))));
}

#[test]
fn vcs_open_reports_a_directory_without_a_repository() {
    let dir = TempDir::new("norepo");
    assert!(matches!(VcsRepo::open(&dir.0), Err(VcsError::NotARepository(_))));
    VcsRepo::init(&dir.0).unwrap();
    assert!(matches!(VcsRepo::init(&dir.0), Err(VcsError::AlreadyARepository(_))));
    let nested = dir.0.join("sub");
    std::fs::create_dir(&nested).unwrap();
    assert_eq!(VcsRepo::open(&nested).unwrap().root().canonicalize().unwrap(), dir.0.canonicalize().unwrap());
}

/// A repository with an identity, and `files` written and committed.
fn committed(tag: &str, files: &[(&str, &str)]) -> (TempDir, VcsRepo) {
    let dir = TempDir::new(tag);
    let mut repo = VcsRepo::init(&dir.0).unwrap();
    identity(&dir.0);
    for (name, text) in files {
        let path = dir.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    repo.stage(&[Path::new(".")]).unwrap();
    repo.commit("Start").unwrap();
    (dir, repo)
}

fn staged_names(dir: &Path) -> String {
    git(dir, &["diff", "--cached", "--no-renames", "--name-status"])
}

#[test]
fn vcs_a_file_and_a_directory_can_change_places() {
    let (dir, mut repo) = committed("swap", &[("a", "file"), ("d/x", "in dir")]);
    std::fs::remove_file(dir.0.join("a")).unwrap();
    std::fs::create_dir(dir.0.join("a")).unwrap();
    std::fs::write(dir.0.join("a/b"), "new").unwrap();
    std::fs::remove_dir_all(dir.0.join("d")).unwrap();
    std::fs::write(dir.0.join("d"), "now a file").unwrap();

    repo.stage(&[Path::new(".")]).unwrap();
    assert_eq!(staged_names(&dir.0), "D\ta\nA\ta/b\nA\td\nD\td/x\n");
    repo.unstage(&[Path::new(".")]).unwrap();
    assert_eq!(staged_names(&dir.0), "");
    assert_eq!(git(&dir.0, &["ls-files", "--stage"]), git(&dir.0, &["ls-tree", "-r", "--format=%(objectmode) %(objectname) 0%x09%(path)", "HEAD"]));
}

#[test]
fn vcs_stages_a_submodule_at_its_new_commit() {
    let (library, mut lib) = committed("sublib", &[("part.txt", "1")]);
    let (dir, mut repo) = committed("super", &[("board.txt", "b")]);
    git(&dir.0, &["-c", "protocol.file.allow=always", "submodule", "add", "-q", library.0.to_str().unwrap(), "lib"]);
    git(&dir.0, &["commit", "-qm", "Add the library"]);
    std::fs::write(library.0.join("part.txt"), "2").unwrap();
    lib.stage(&[Path::new(".")]).unwrap();
    let next = lib.commit("Change the part").unwrap().id;
    git(&dir.0.join("lib"), &["pull", "-q"]);
    std::fs::write(dir.0.join("board.txt"), "c").unwrap();

    assert_eq!(repo.stage(&[Path::new(".")]).unwrap(), 2);
    assert_eq!(staged_names(&dir.0), "M\tboard.txt\nM\tlib\n");
    assert!(git(&dir.0, &["ls-files", "--stage", "lib"]).contains(&next));
    assert_eq!(repo.unstage(&[Path::new("lib")]).unwrap(), 1);
    assert_eq!(staged_names(&dir.0), "M\tboard.txt\n");
}

#[test]
fn vcs_commit_warns_about_hooks_wherever_they_are() {
    let (dir, mut repo) = committed("hooks", &[("one", "1")]);
    std::fs::create_dir(dir.0.join("githooks")).unwrap();
    std::fs::write(dir.0.join("githooks/pre-commit"), "#!/bin/sh\nexit 1\n").unwrap();
    git(&dir.0, &["config", "core.hooksPath", "githooks"]);
    repo.stage(&[Path::new(".")]).unwrap();
    let done = repo.commit("Add a hook").unwrap();
    assert!(done.warnings.iter().any(|w| w.contains("hooks")), "{:?}", done.warnings);
}
