//! The servers hold an engine handle (T1.132): no mutex around the engine. A read-only tool is
//! answered while a foreground job runs, and two clients of one board see each other's commits.
//! The boards are small or generated temporary files; each directory is removed by a drop guard.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use ticad_agent::refboard::{generate, RefSpec};
use ticad_dsl::serve::{self, ServeState};
use ticad_edit::commands::script::PluginState;
use ticad_edit::registry::CommandSpec;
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

/// Holds the commit thread on request. The command `test.block` says it has started and then
/// does not return until the gate is released (or dropped), so while it runs the commit thread is
/// busy for certain, whatever the machine's speed. Everything queued behind it waits.
struct Gate {
    started: Receiver<()>,
    release: Sender<()>,
    /// Receives when the engine (and with it the registry holding `test.block`) has been dropped.
    gone: Receiver<()>,
}

/// Tells the gate that the engine is gone, when the registry that owns the handler drops it.
struct Gone(Sender<()>);

impl Drop for Gone {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl Gate {
    /// Queue `test.block` and return once the commit thread is inside it.
    fn hold(&self, h: &EngineHandle) -> Receiver<Reply> {
        let held = h.invoke("test.block", Params::new());
        self.started.recv_timeout(Duration::from_secs(60)).expect("the commit thread starts test.block");
        held
    }
}

impl Gate {
    /// Wait until the commit thread has stopped and dropped the engine, which the caller has to
    /// make happen first by dropping every handle. A test that ran the GPU DRC needs this: a
    /// process that exits while the engine's GPU state is still being torn down can crash.
    fn wait_engine_dropped(&self) {
        self.gone.recv_timeout(Duration::from_secs(60)).expect("the engine is dropped once every handle is");
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        // Frees the commit thread even when a test fails while it is held.
        let _ = self.release.send(());
    }
}

/// An engine with `text` opened from a file in `dir`, on its commit thread, and the gate of its
/// `test.block` command.
fn board_on_thread(dir: &Path, name: &str, text: &str) -> (Arc<EngineHandle>, Gate) {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write board");
    let mut e = Engine::new();
    e.open(&path).unwrap_or_else(|err| panic!("open: {}", err.0));
    let (started_tx, started) = mpsc::channel::<()>();
    let (release, gate_rx) = mpsc::channel::<()>();
    let (gone_tx, gone) = mpsc::channel::<()>();
    let gone_guard = Gone(gone_tx);
    let (started_tx, gate_rx) = (Mutex::new(started_tx), Mutex::new(gate_rx));
    let mut reg = ticad_edit::commands::registry_with(PluginState::from_environment());
    let mut spec = CommandSpec::new("test.block", "Block");
    spec.description = "Test command: holds the commit thread until its gate is released.".into();
    reg.register(
        spec,
        Box::new(move |_, _| {
            let _ = &gone_guard;
            let _ = started_tx.lock().expect("started lock").send(());
            let _ = gate_rx.lock().expect("gate lock").recv();
            Reply::text("released")
        }),
    )
    .expect("register test.block");
    e.set_dispatch(Arc::new(reg));
    (spawn_engine(e), Gate { started, release, gone })
}

/// Run `f` on a thread and wait up to a minute for its result, so a call that is stuck behind
/// the held commit thread fails the test instead of hanging it.
fn answered<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("{what} was not answered while the commit thread was busy"))
}

/// One tl request from one client, through the same entry point as `ticad serve`.
fn client(h: &EngineHandle, st: &mut ServeState, text: &str) -> String {
    let mut target: &EngineHandle = h;
    serve::handle(&mut target, st, text)
}

#[test]
fn mcp_read_tools_answer_during_long_drc() {
    let dir = TempDir::new("drc");
    let (h, gate) = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let server = TicadServer::shared(h.clone());
    // The commit thread is held, and the full check is queued behind the hold: the check cannot
    // have answered, and a read that waited in the queue could not either.
    let held = gate.hold(&h);
    let drc = h.invoke("check.drc", Params::new());
    let s = server.clone();
    let info = answered("board_info", move || s.call_generated("board_info", None).expect("board_info is a generated tool"));
    let text = tool_text(&info);
    assert!(text.contains("outline"), "board_info text: {text}");
    let s = server.clone();
    let args = serde_json::json!({ "limit": 3 });
    let unrouted = answered("unrouted", move || s.call_generated("unrouted", args.as_object()).expect("unrouted is a generated tool"));
    assert!(!tool_text(&unrouted).is_empty());
    assert!(matches!(drc.try_recv(), Err(TryRecvError::Empty)), "the check answered before the commit thread was released");
    let _ = gate.release.send(());
    assert_eq!(held.recv_timeout(Duration::from_secs(60)).expect("test.block replies").text, "released");
    let r = drc.recv_timeout(Duration::from_secs(120)).expect("check.drc replies");
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with("DRC "), "{}", r.text);
    drop(server);
    drop(h);
    gate.wait_engine_dropped();
}

#[test]
fn mcp_read_tools_answer_during_zone_fill() {
    let dir = TempDir::new("fill");
    let (h, gate) = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let server = TicadServer::shared(h.clone());
    let held = gate.hold(&h);
    let fill = h.invoke("zone.fill_all", Params::new());
    let s = server.clone();
    let info = answered("board_info", move || s.call_generated("board_info", None).expect("board_info is a generated tool"));
    assert!(tool_text(&info).contains("outline"));
    assert!(matches!(fill.try_recv(), Err(TryRecvError::Empty)), "the fill answered before the commit thread was released");
    drop(gate);
    held.recv_timeout(Duration::from_secs(60)).expect("test.block replies");
    let r = fill.recv_timeout(Duration::from_secs(120)).expect("zone.fill_all replies");
    assert!(!r.is_error, "{}", r.text);
}

#[test]
fn mcp_resources_and_reads_come_from_the_snapshot_not_the_queue() {
    let dir = TempDir::new("snapshot");
    let (h, gate) = board_on_thread(&dir.0, "small.kicad_pcb", SMALL);
    let held = gate.hold(&h);
    // A command queued behind the hold changes the board; reads before it see the old board.
    let mv = h.invoke("object.set", Params::new().with("target", ticad_engine::command::Value::Text("R1".into())).with("props", ticad_engine::command::Value::Text("Value=1k".into())));
    let hh = h.clone();
    let (summary, netlist) = answered("resources", move || (hh.read(|e| e.info()), hh.read(|e| e.netlist_text())));
    assert!(summary.expect("summary").contains("1 footprints"));
    assert!(netlist.expect("netlist").contains("R1"));
    let hh = h.clone();
    let r = answered("query.net", move || hh.invoke_read("query.net", Params::new().with("net", ticad_engine::command::Value::Text("N1".into()))));
    assert!(!r.is_error, "{}", r.text);
    assert!(matches!(mv.try_recv(), Err(TryRecvError::Empty)), "the queued command ran while the commit thread was held");
    drop(gate);
    held.recv_timeout(Duration::from_secs(60)).expect("test.block replies");
    mv.recv_timeout(Duration::from_secs(60)).expect("queued command replies");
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
    let (h, gate) = board_on_thread(&dir.0, "reference.kicad_pcb", &generate(&reference_spec()));
    let port = free_port();
    let st = Arc::new(ServeState::new("serve-drc-test"));
    let (hh, ss, p) = (h.clone(), st.clone(), port.clone());
    thread::spawn(move || {
        let _ = serve::listen(&p, move |text| {
            let mut target: &EngineHandle = &hh;
            serve::handle(&mut target, &ss, &text)
        });
    });
    // The first look subscribes to the board's changes, which the commit thread answers; it is
    // made before the thread is held.
    let first = (0..200)
        .find_map(|_| serve::request(&port, "@@rev").ok().or_else(|| {
            thread::sleep(Duration::from_millis(10));
            None
        }))
        .expect("serve answers");
    assert!(first.split_whitespace().next().and_then(|g| g.parse::<u64>().ok()).is_some(), "{first}");
    let held = gate.hold(&h);
    // The first client's request is a full check; it queues behind the held commit thread and
    // cannot finish until the gate opens. Its connection has its own thread.
    let drc_port = port.clone();
    let drc = thread::spawn(move || serve::request(&drc_port, "drc\n"));
    // The second client's look is answered while the check runs: no request waits for another.
    let look = answered("the second client's look", move || serve::request(&port, "@@rev").expect("serve answers"));
    assert!(look.split_whitespace().next().and_then(|g| g.parse::<u64>().ok()).is_some(), "{look}");
    assert!(!drc.is_finished(), "the check answered while the commit thread was held");
    drop(gate);
    held.recv_timeout(Duration::from_secs(60)).expect("test.block replies");
    let reply = drc.join().expect("drc thread").expect("drc reply");
    assert!(!reply.contains("error"), "{reply}");
}

#[test]
fn serve_two_clients_see_one_history() {
    let dir = TempDir::new("serve");
    let (h, _gate) = board_on_thread(&dir.0, "small.kicad_pcb", SMALL);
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
    let (h, _gate) = board_on_thread(&dir.0, "small.kicad_pcb", SMALL);
    let _ = h.invoke("board.info", Params::new());
    let r: Reply = h.invoke_wait("board.info", Params::new());
    assert!(!r.is_error, "{}", r.text);
    let info = h.query(|e| e.info()).expect("commit thread running").expect("board open");
    assert!(info.contains("outline"), "{info}");
}
