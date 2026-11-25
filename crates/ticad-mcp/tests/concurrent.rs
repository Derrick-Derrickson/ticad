//! The servers hold an engine handle (T1.132): no mutex around the engine. A read-only tool is
//! answered while a foreground job runs, and two clients of one board see each other's commits.
//! The boards are small or generated temporary files; each directory is removed by a drop guard.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use ticad_agent::refboard::{generate, RefSpec};
use ticad_dsl::serve::{self, ServeState};
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};
use ticad_mcp::{spawn_engine, TicadServer};

/// The reference board (the generated one of `ticad bench refboard`), large enough that a full
/// DRC or a zone fill takes well longer than a read. It has zone planes, so a fill has work.
fn reference_spec() -> RefSpec {
    RefSpec { components: 3000, tracks: 30000, layers: 8, seed: 1 }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-mcp-conc-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&p).ok();
        std::fs::create_dir_all(&p).expect("create temp directory");
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A board with one resistor at 10,10 and a single net, the same shape as the other engine tests.
const SMALL: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2"))))
"#;

/// An engine with `text` opened from a file in `dir`, on its commit thread.
fn board_on_thread(dir: &Path, name: &str, text: &str) -> std::sync::Arc<EngineHandle> {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write board");
    let mut e = Engine::new();
    e.open(&path).unwrap_or_else(|err| panic!("open: {}", err.0));
    spawn_engine(e)
}

/// One tl request from one client, through the same entry point as `ticad serve`.
fn client(h: &EngineHandle, st: &mut ServeState, text: &str) -> String {
    let mut target: &EngineHandle = h;
    serve::handle(&mut target, st, text)
}

#[test]
fn mcp_read_tools_answer_during_long_drc() {
    let dir = TempDir::new("drc");
    let h = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let server = TicadServer::shared(h.clone());
    // The full check is queued first. It runs as a foreground job, so the commit thread goes on.
    let drc = h.invoke("check.drc", Params::new());
    let info = server.call_generated("board_info", None).expect("board_info is a generated tool");
    let text = tool_text(&info);
    assert!(text.contains("outline"), "board_info text: {text}");
    // The read came back while the check was still running, so it did not wait for the check.
    assert!(matches!(drc.try_recv(), Err(TryRecvError::Empty)), "the check finished before the read was answered");
    let r = drc.recv_timeout(Duration::from_secs(120)).expect("check.drc replies");
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with("DRC "), "{}", r.text);
}

#[test]
fn mcp_read_tools_answer_during_zone_fill() {
    let dir = TempDir::new("fill");
    let h = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let server = TicadServer::shared(h.clone());
    // A zone fill is not a deferred check: it is a command that writes the board. Its work runs
    // off the commit thread, so a read queued after it is answered before it finishes.
    let fill = h.invoke("zone.fill_all", Params::new());
    let info = server.call_generated("board_info", None).expect("board_info is a generated tool");
    assert!(tool_text(&info).contains("outline"));
    assert!(matches!(fill.try_recv(), Err(TryRecvError::Empty)), "the fill finished before the read was answered");
    let r = fill.recv_timeout(Duration::from_secs(120)).expect("zone.fill_all replies");
    assert!(!r.is_error, "{}", r.text);
}

/// The text of a tool result, as the client receives it.
fn tool_text(result: &rmcp::model::CallToolResult) -> String {
    let v = serde_json::to_value(result).expect("tool result serialises");
    v["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect()
}

/// A loopback port nothing is listening on, picked by binding port 0 and letting it go.
fn free_port() -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind a free port");
    l.local_addr().expect("local address").port().to_string()
}

#[test]
fn serve_answers_a_second_client_while_a_drc_runs() {
    let dir = TempDir::new("serve-drc");
    let h = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let port = free_port();
    let st = Arc::new(ServeState::new("serve-drc-test"));
    let (hh, ss, p) = (h.clone(), st.clone(), port.clone());
    thread::spawn(move || {
        let _ = serve::listen(&p, move |text| {
            let mut target: &EngineHandle = &hh;
            serve::handle(&mut target, &ss, &text)
        });
    });
    // The first client's request is a full check. Its connection has its own thread.
    let drc_port = port.clone();
    let drc = thread::spawn(move || serve::request(&drc_port, "drc\n"));
    // The second client's look is answered while the check runs: no request waits for another.
    let look = (0..200)
        .find_map(|_| match serve::request(&port, "@@rev") {
            Ok(s) => Some(s),
            Err(_) => {
                thread::sleep(Duration::from_millis(10));
                None
            }
        })
        .expect("serve answers");
    assert!(look.split_whitespace().next().and_then(|g| g.parse::<u64>().ok()).is_some(), "{look}");
    assert!(!drc.is_finished(), "the second client waited for the check");
    let reply = drc.join().expect("drc thread").expect("drc reply");
    assert!(!reply.contains("error"), "{reply}");
}

#[test]
fn serve_two_clients_see_one_history() {
    let dir = TempDir::new("serve");
    let h = board_on_thread(&dir.0, "small.kicad_pcb", SMALL);
    let mut a = ServeState::new("client-a");
    let mut b = ServeState::new("client-b");

    let before = client(&h, &mut b, "@@rev");
    let board_before = client(&h, &mut b, "@@board");
    assert!(board_before.contains("(at 10 10)"), "{board_before}");

    // Client A moves the part; client B sees the commit in its next look.
    let moved = client(&h, &mut a, "mv R1 12,12\n");
    assert!(!moved.contains("error"), "{moved}");
    let after = client(&h, &mut b, "@@rev");
    let generation = |s: &str| s.split_whitespace().next().and_then(|g| g.parse::<u64>().ok()).expect("generation");
    assert!(generation(&after) > generation(&before), "client B did not see the commit: {before:?} then {after:?}");
    let board_after = client(&h, &mut b, "@@board");
    assert!(board_after.contains("(at 12 12)"), "{board_after}");
    assert!(!board_after.contains("(at 10 10)"), "{board_after}");

    // Client B undoes; client A sees the board go back: one history for both.
    let undone = client(&h, &mut b, "undo\n");
    assert!(!undone.contains("error"), "{undone}");
    let back = client(&h, &mut a, "@@board");
    assert!(back.contains("(at 10 10)"), "{back}");
    assert!(!back.contains("(at 12 12)"), "{back}");
}

#[test]
fn query_text_is_the_board_after_the_commands_queued_before_it() {
    let dir = TempDir::new("query");
    let h = board_on_thread(&dir.0, "small.kicad_pcb", SMALL);
    let _ = h.invoke("board.info", Params::new());
    let r: Reply = h.invoke_wait("board.info", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let info = h.query(|e| e.info()).expect("commit thread running").expect("board open");
    assert!(info.contains("outline"), "{info}");
}
