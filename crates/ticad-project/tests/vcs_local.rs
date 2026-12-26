//! Local Git operations through `Vcs` (T4.010, REQ_UI_240). The `git` command line is used only
//! to check what ticad wrote; ticad itself never runs it.

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_project::{Change, Monitor, Vcs, VcsError, VcsRepo};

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

    // An absolute path still works when its directory is gone too. The temporary directory is
    // reached through a link on some systems.
    std::fs::remove_dir_all(dir.0.join("lib")).unwrap();
    assert_eq!(repo.stage(&[&dir.0.join("lib/b.txt")]).unwrap(), 1);
    assert_eq!(git(&dir.0, &["diff", "--cached", "--name-status"]), "D\tlib/b.txt\n");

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

/// The names of the files `status` shows as staged.
fn staged_by_status(repo: &VcsRepo) -> Vec<String> {
    repo.status().unwrap().into_iter().filter(|f| f.staged.is_some()).map(|f| f.path).collect()
}

#[test]
fn vcs_a_failed_stage_leaves_nothing_behind() {
    let (dir, mut repo) = committed("failed", &[("a", "1"), ("b", "1")]);
    let objects = dir.0.join(".git/objects");
    // New content for `b` whose object cannot be written: a file is where its directory goes.
    let blocked = (0..)
        .find_map(|i| {
            std::fs::write(dir.0.join("b"), format!("blocked {i}")).unwrap();
            let id = git(&dir.0, &["hash-object", "b"]);
            let fan = objects.join(&id[..2]);
            (!fan.exists()).then_some(fan)
        })
        .unwrap();
    std::fs::write(dir.0.join("a"), "22").unwrap();
    std::fs::write(&blocked, "").unwrap();

    // `a` is added before `b` fails.
    assert!(matches!(repo.stage(&[Path::new(".")]), Err(VcsError::Git(_))));
    assert_eq!(staged_by_status(&repo), Vec::<String>::new());
    assert!(matches!(repo.commit("half"), Err(VcsError::NothingStaged)));
    assert_eq!(staged_names(&dir.0), "");
}

#[test]
fn vcs_an_index_that_cannot_be_written_is_read_again() {
    let (dir, mut repo) = committed("locked", &[("a", "1"), ("b", "1")]);
    std::fs::write(dir.0.join("a"), "22").unwrap();
    repo.stage(&[Path::new("a")]).unwrap();
    std::fs::write(dir.0.join("b"), "22").unwrap();
    let lock = dir.0.join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();

    assert!(repo.stage(&[Path::new("b")]).is_err());
    assert_eq!(staged_by_status(&repo), ["a"]);
    assert!(repo.unstage(&[Path::new("a")]).is_err());
    assert_eq!(staged_by_status(&repo), ["a"]);

    std::fs::remove_file(&lock).unwrap();
    repo.commit("Only a").unwrap();
    assert_eq!(git(&dir.0, &["show", "--format=", "--name-only", "HEAD"]), "a\n");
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

/// Records progress, and asks to stop from the `stop_after`th cancel check on.
struct Watcher {
    checks: std::cell::Cell<usize>,
    stop_after: usize,
    reports: std::cell::RefCell<Vec<(usize, usize)>>,
}

impl Watcher {
    fn new(stop_after: usize) -> Watcher {
        Watcher { checks: Default::default(), stop_after, reports: Default::default() }
    }
}

impl Monitor for Watcher {
    fn cancelled(&self) -> bool {
        self.checks.set(self.checks.get() + 1);
        self.checks.get() > self.stop_after
    }

    fn progress(&self, done: usize, total: usize) {
        self.reports.borrow_mut().push((done, total));
    }
}

#[test]
fn vcs_status_in_steps_agrees_with_git() {
    let names: Vec<String> = (0..150).map(|i| format!("lib/f{i:03}.txt")).collect();
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), n.as_str())).collect();
    files.extend([("top", "t"), ("swap", "file"), ("dir/inner/x", "x"), ("gone/y", "y"), (".gitignore", "*.log\nout/\n")]);
    let (dir, mut repo) = committed("steps", &files);
    let write = |name: &str| {
        let path = dir.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "changed").unwrap();
    };
    write("lib/f007.txt");
    write("lib/f140.txt");
    write("lib/new.txt");
    write("fresh/deep/z.txt");
    write("dir/inner/x.log");
    write("out/built.txt");
    write("dir/added");
    repo.stage(&[Path::new("dir/added")]).unwrap();
    git(&dir.0, &["rm", "-q", "lib/f003.txt"]);
    std::fs::remove_file(dir.0.join("swap")).unwrap();
    write("swap/now");
    std::fs::remove_dir_all(dir.0.join("gone")).unwrap();

    let watcher = Watcher::new(usize::MAX);
    let ours: Vec<String> = repo
        .status_with(&watcher)
        .unwrap()
        .into_iter()
        .map(|f| {
            let letter = |c: Option<Change>| match c {
                None => ' ',
                Some(Change::New) => 'A',
                Some(Change::Modified) => 'M',
                Some(Change::Deleted) => 'D',
                _ => '!',
            };
            match (f.staged, f.unstaged) {
                (None, Some(Change::New)) => format!("?? {}", f.path),
                (s, u) => format!("{}{} {}", letter(s), letter(u), f.path),
            }
        })
        .collect();
    let out = git(&dir.0, &["status", "--porcelain", "--no-renames", "-uall"]);
    let mut theirs: Vec<&str> = out.lines().collect();
    theirs.sort_by_key(|line| &line[3..]);
    assert_eq!(ours, theirs);

    let reports = watcher.reports.borrow();
    let total = reports[0].1;
    assert!(total > 150 && reports.len() > 20, "{total} paths, {} reports", reports.len());
    assert!(reports.windows(2).all(|w| w[0].0 <= w[1].0 && w[1].1 == total));
    assert_eq!(reports.last(), Some(&(total, total)));
}

#[test]
fn vcs_cancelled_operations_stop_and_leave_the_index_alone() {
    let names: Vec<String> = (0..20).map(|i| format!("f{i:02}")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "1")).collect();
    let (dir, mut repo) = committed("cancel", &files);
    for name in &names {
        std::fs::write(dir.0.join(name), "22").unwrap();
    }
    let all = [Path::new(".")];
    let cancelled = |r: Result<(), VcsError>| assert!(matches!(r, Err(VcsError::Cancelled)), "{r:?}");

    // Every point a cancel can arrive at, until the operation gets through.
    let mut stops = 0;
    while let Err(e) = repo.stage_with(&all, &Watcher::new(stops)) {
        assert!(matches!(e, VcsError::Cancelled), "{e}");
        assert_eq!(staged_names(&dir.0), "", "after {stops} checks");
        stops += 1;
    }
    assert!(stops > 20, "{stops}");
    assert_eq!(staged_names(&dir.0).lines().count(), 20);

    cancelled(repo.status_with(&Watcher::new(3)).map(drop));
    cancelled(repo.unstage_with(&all, &Watcher::new(stops - 1)).map(drop));
    assert_eq!(staged_names(&dir.0).lines().count(), 20);
    assert_eq!(repo.unstage_with(&all, &Watcher::new(usize::MAX)).unwrap(), 20);

    repo.stage(&all).unwrap();
    repo.commit("Second").unwrap();
    cancelled(repo.log_with(1, &Watcher::new(0)).map(drop));
    assert_eq!(repo.log_with(10, &Watcher::new(usize::MAX)).unwrap().len(), 2);
}
