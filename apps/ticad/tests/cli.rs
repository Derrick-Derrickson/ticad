//! Command-line acceptance tests: scripted edits and registry commands run without a window, and
//! the global thread option. Every board is a temporary copy; corpus boards are never written.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A temporary directory removed on drop (`/tmp` is a small RAM disk).
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ticad-cli-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The corpus directory: `corpus/` of this checkout, else of the main checkout (a git worktree
/// has no corpus of its own).
fn corpus_boards() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let local = manifest.join("../../corpus/boards");
    if local.exists() {
        return local;
    }
    let out = Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(manifest)
        .output()
        .expect("git");
    let common = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    common.parent().expect("main checkout").join("corpus/boards")
}

/// A fresh copy of the multichannel corpus board inside `dir`, returned with its path.
fn board_copy(dir: &TempDir, name: &str) -> PathBuf {
    let src = corpus_boards().join("multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let dst = dir.path().join(name);
    std::fs::copy(&src, &dst).unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
    dst
}

/// The `ticad` binary with no display: a headless run must not need one.
fn ticad() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_ticad"));
    c.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    c
}

fn run_ticad(args: &[&str]) -> Output {
    ticad().args(args).output().expect("run ticad")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
// req: REQ_UI_235
fn req_ui_235_scripted_edits_from_command_line_without_window() {
    let dir = TempDir::new("scripted");
    let original = std::fs::read(corpus_boards().join("multichannel/multichannel_mixer-unrouted.kicad_pcb")).unwrap();

    // `ticad exec BOARD SCRIPT BOARD` runs a tl script and saves the board in place.
    let board = board_copy(&dir, "exec.kicad_pcb");
    let script = dir.path().join("move.tl");
    std::fs::write(&script, "place.move C10 x=120 y=80\n").unwrap();
    let out = run_ticad(&["exec", board.to_str().unwrap(), script.to_str().unwrap(), board.to_str().unwrap()]);
    assert!(out.status.success(), "exec failed: {}", String::from_utf8_lossy(&out.stderr));
    let after_exec = std::fs::read(&board).unwrap();
    assert_ne!(after_exec, original, "exec must change and save the board");

    // `ticad run BOARD place.move ... --save` invokes the registry command and saves.
    let board = board_copy(&dir, "run.kicad_pcb");
    let out = run_ticad(&["run", board.to_str().unwrap(), "place.move", "reference=C10", "x=120", "y=80", "--save"]);
    assert!(out.status.success(), "run failed: {}", String::from_utf8_lossy(&out.stderr));
    let after_run = std::fs::read(&board).unwrap();
    assert_ne!(after_run, original, "run --save must change and save the board");

    // A failing command gives a non-zero status, from both front ends.
    let board = board_copy(&dir, "fail.kicad_pcb");
    let out = run_ticad(&["run", board.to_str().unwrap(), "place.move", "reference=NO_SUCH_REF", "x=1", "y=1", "--save"]);
    assert!(!out.status.success(), "run of a failing command must exit non-zero");
    assert_eq!(std::fs::read(&board).unwrap(), original, "a failing command must not save");
    let bad = dir.path().join("bad.tl");
    std::fs::write(&bad, "place.move NO_SUCH_REF x=1 y=1\n").unwrap();
    let out = run_ticad(&["exec", board.to_str().unwrap(), bad.to_str().unwrap()]);
    assert!(!out.status.success(), "exec of a failing command must exit non-zero");
}

#[test]
fn cli_threads_option_sets_limit() {
    let dir = TempDir::new("threads");
    let board = board_copy(&dir, "threads.kicad_pcb");
    let b = board.to_str().unwrap();

    // The option takes a positive thread count; anything else is a usage error.
    for bad in [["--threads", "0"], ["--threads", "x"]] {
        let out = run_ticad(&[bad[0], bad[1], "info", b]);
        assert_eq!(out.status.code(), Some(2), "--threads {} must be rejected", bad[1]);
    }
    let out = run_ticad(&["--threads"]);
    assert_eq!(out.status.code(), Some(2), "--threads without a value must be rejected");

    // A valid limit is accepted anywhere on the line and leaves the output unchanged.
    let plain = run_ticad(&["info", b]);
    assert!(plain.status.success());
    let limited = run_ticad(&["--threads", "2", "info", b]);
    assert!(limited.status.success());
    assert_eq!(stdout(&plain), stdout(&limited));
}
