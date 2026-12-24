//! The `git.*` commands through tl and the MCP server (T4.010, REQ_UI_240, ARCH_IO_007).

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_edit::commands::registry;
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_mcp::TicadServer;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A copy of a corpus board in a temporary directory, open on an engine with the registry.
fn project(tag: &str) -> (TempDir, Engine) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let dir = std::env::temp_dir().join(format!("ticad_vcs_cmd_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    let board = dir.join("pic_programmer.kicad_pcb");
    std::fs::copy(source, &board).unwrap();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry()));
    e.open(&board).unwrap();
    (guard, e)
}

/// The identity goes into the repository's own configuration, so the user's is not needed.
fn identity(dir: &Path) {
    let config = dir.join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[user]\n\tname = Test Author\n\temail = author@example.invalid\n");
    std::fs::write(config, text).unwrap();
}

fn tl(e: &mut Engine, line: &str) -> String {
    let r = ticad_dsl::exec_line(e, line).expect("a command").reply;
    assert!(!r.is_error, "{line}: {}", r.text);
    r.text
}

fn mcp(server: &TicadServer, tool: &str, args: serde_json::Value) -> String {
    let result = server.call_generated(tool, args.as_object()).unwrap_or_else(|| panic!("no MCP tool {tool}"));
    let v = serde_json::to_value(&result).unwrap();
    let text = v["content"][0]["text"].as_str().unwrap_or_default().to_owned();
    assert!(!v["isError"].as_bool().unwrap_or(false), "{tool}: {text}");
    text
}

// req: REQ_UI_240
#[test]
fn vcs_commands_run_from_tl_and_mcp() {
    let (dir, mut e) = project("tl");
    assert!(tl(&mut e, "git.status").contains("not in a Git repository"));
    tl(&mut e, "git.init");
    identity(&dir.0);
    assert_eq!(tl(&mut e, "git.log"), "no commits yet");
    assert!(tl(&mut e, "git.status").contains("?? pic_programmer.kicad_pcb"));
    assert_eq!(tl(&mut e, "git.stage pic_programmer.kicad_pcb"), "staged 1 file");
    assert!(tl(&mut e, "git.status").contains("A  pic_programmer.kicad_pcb"));
    assert_eq!(tl(&mut e, "git.unstage pic_programmer.kicad_pcb"), "unstaged 1 file");
    tl(&mut e, "git.stage .");
    assert!(tl(&mut e, "git.commit \"Add the board\"").starts_with("committed "));
    assert!(tl(&mut e, "git.log").ends_with("Test Author  Add the board"));

    let (dir, e) = project("mcp");
    let handle = ticad_mcp::spawn_engine(e);
    let server = TicadServer::shared(handle.clone());
    mcp(&server, "git_init", serde_json::json!({}));
    identity(&dir.0);
    assert!(mcp(&server, "git_status", serde_json::json!({})).contains("?? pic_programmer.kicad_pcb"));
    mcp(&server, "git_stage", serde_json::json!({"path": "."}));
    mcp(&server, "git_unstage", serde_json::json!({"path": "."}));
    mcp(&server, "git_stage", serde_json::json!({"path": "pic_programmer.kicad_pcb"}));
    mcp(&server, "git_commit", serde_json::json!({"message": "Add the board"}));
    assert!(mcp(&server, "git_log", serde_json::json!({"limit": 5})).ends_with("Test Author  Add the board"));
    let _ = handle.close_clean();
}

#[test]
fn git_commands_warn_about_unsaved_edits_and_leave_the_history_alone() {
    let (dir, mut e) = project("unsaved");
    tl(&mut e, "git.init");
    identity(&dir.0);
    let before = e.s().unwrap().history().len();
    tl(&mut e, "git.stage .");
    tl(&mut e, "git.commit first");
    assert_eq!(e.s().unwrap().history().len(), before);
    tl(&mut e, "place.move U3 x=140 y=60");
    let r = ticad_dsl::exec_line(&mut e, "git.status").unwrap().reply;
    assert!(r.warning.is_some_and(|w| w.contains("unsaved")));

    let handle = ticad_mcp::spawn_engine(e);
    let server = TicadServer::shared(handle.clone());
    let result = server.call_generated("git_status", serde_json::json!({}).as_object()).expect("git_status");
    let v = serde_json::to_value(&result).unwrap();
    assert!(v["content"][1]["text"].as_str().is_some_and(|w| w.contains("unsaved changes")), "{v}");
    let _ = handle.close_clean();
}

// req: REQ_UI_240
#[test]
fn vcs_long_commands_are_jobs_that_can_be_cancelled() {
    let (dir, mut e) = project("jobs");
    tl(&mut e, "git.init");
    identity(&dir.0);
    // One worker, held busy, so the command's job stays queued while the test looks at it.
    let jobs = Arc::new(Jobs::new(1));
    e.set_jobs(Arc::clone(&jobs));
    let (release, held) = mpsc::channel::<()>();
    let blocker = jobs.spawn(JobClass::Foreground, "test.blocker", move |_| held.recv());
    let handle = ticad_engine::handle::EngineHandle::spawn(e);
    let stage = handle.invoke("git.stage", Params::new().text("path", "."));

    // The commit thread is free while the job waits, and will not commit half a stage.
    let commit = handle.invoke("git.commit", Params::new().text("message", "too soon")).recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(commit.is_error && commit.text.contains("still changing the index"), "{}", commit.text);
    let start = Instant::now();
    while !jobs.cancel("git.stage") {
        assert!(start.elapsed() < Duration::from_secs(60), "no git.stage job: {:?}", jobs.list());
        std::thread::sleep(Duration::from_millis(5));
    }
    release.send(()).unwrap();
    let _ = blocker.recv();
    let r = stage.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(r.is_error && r.text == "cancelled", "{}", r.text);

    let status = handle.invoke_wait("git.status", Params::new());
    assert!(status.text.contains("?? pic_programmer.kicad_pcb"), "{}", status.text);
    let staged = handle.invoke_wait("git.stage", Params::new().text("path", "."));
    assert_eq!(staged.text, "staged 1 file");
    let _ = handle.close_clean();
}
