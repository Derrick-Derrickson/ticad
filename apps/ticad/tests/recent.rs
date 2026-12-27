//! The recent-projects list across `ticad` processes (REQ_UI_239): sessions record what they
//! open, batch verbs do not, and `ticad run` reads and opens from the same list.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use ticad_testkit::kill::KillChild;

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `ticad` with the user's directories moved into `home`, and closed standard input.
fn ticad(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticad"))
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("LOCALAPPDATA", home.join("data"))
        .env("APPDATA", home.join("config"))
        .stdin(Stdio::null())
        .output()
        .expect("ticad runs")
}

fn stdout(home: &Path, args: &[&str]) -> String {
    let out = ticad(home, args);
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

// req: REQ_UI_239
#[test]
fn req_ui_239_recent_is_kept_by_sessions_and_read_by_run() {
    let t = TempDir(std::env::temp_dir().join(format!("ticad-recent-cli-{}", std::process::id())));
    std::fs::create_dir_all(&t.0).expect("temp dir");
    let home = t.0.join("home");
    let boards = ["a", "b", "c"].map(|n| t.0.join(format!("{n}.kicad_pcb")).display().to_string());
    let [a, b, c] = &boards;
    for p in &boards {
        stdout(&home, &["new", p]);
    }
    assert_eq!(stdout(&home, &["run", c, "project.recent"]), "no recent projects", "`new` is a batch verb");

    // A session: the client hangs up at once, after the board was opened.
    ticad(&home, &["mcp", a]);
    ticad(&home, &["mcp", b]);
    stdout(&home, &["info", c]);
    // Neither the batch verb nor the BOARD of `run` is in the list.
    assert_eq!(stdout(&home, &["run", c, "project.recent"]), format!("1  {b}\n2  {a}"));

    stdout(&home, &["run", c, "project.open_recent", "n=2"]);
    assert_eq!(stdout(&home, &["run", c, "project.recent"]), format!("1  {a}\n2  {b}"));

    // Other `project.*` commands leave the list alone, even when they save BOARD.
    stdout(&home, &["run", c, "project.set_revision", "revision=B2", "--save"]);
    assert_eq!(stdout(&home, &["run", c, "project.recent"]), format!("1  {a}\n2  {b}"));

    stdout(&home, &["run", c, "project.clear_recent"]);
    assert_eq!(stdout(&home, &["run", c, "project.recent"]), "no recent projects");
}

/// The `serve` and `gui` children of the forced-kill kit keep their user state beside their log,
/// not in the developer's own directories.
#[test]
fn recent_of_a_kill_kit_child_stays_beside_its_log() {
    let t = TempDir(std::env::temp_dir().join(format!("ticad-recent-kill-{}", std::process::id())));
    std::fs::create_dir_all(&t.0).expect("temp dir");
    let home = t.0.join("home");
    let board = t.0.join("a.kicad_pcb").display().to_string();
    stdout(&home, &["new", &board]);
    let bin = Path::new(env!("CARGO_BIN_EXE_ticad"));
    let (child, _port) = KillChild::spawn_serve_ephemeral(bin, Path::new(&board), &[], t.0.join("actions.log")).expect("serve");
    child.kill_now().expect("kill");
    let other = t.0.join("b.kicad_pcb").display().to_string();
    stdout(&home, &["new", &other]);
    assert_eq!(stdout(&home, &["run", &other, "project.recent"]), format!("1  {board}"));
}
