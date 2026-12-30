//! Commit groups over the JSON encoding: `commit.begin`, `commit.end` and `commit.abort`
//! (REQ_UI_230).

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_dsl::serve::ServeState;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;

const TOKEN: &str = "test-token";

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (40 "Dwgs.User" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2")))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-2") (at 20 10)
    (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-3"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-4"))))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-api-commit-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }

    fn board(&self) -> PathBuf {
        self.0.join("commit.kicad_pcb")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A served board: its file, the user's handle to it and the port.
struct Served {
    dir: TempDir,
    handle: Arc<EngineHandle>,
    /// The command registry, kept to count who else holds it.
    registry: Arc<dyn Dispatch>,
    port: u16,
}

fn serve() -> Served {
    let dir = TempDir::new();
    std::fs::write(dir.board(), BOARD).expect("write board");
    let registry: Arc<dyn Dispatch> = Arc::new(ticad_edit::commands::registry());
    let mut e = Engine::new();
    e.set_dispatch(registry.clone());
    e.open(&dir.board()).unwrap_or_else(|err| panic!("open: {}", err.0));
    let handle = Arc::new(EngineHandle::spawn(e));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let state = Arc::new(ServeState::new("api-commit"));
    let served = handle.clone();
    std::thread::spawn(move || ticad_api::serve(listener, served, state, TOKEN.to_owned()));
    Served { dir, handle, registry, port }
}

impl Served {
    fn board_text(&self) -> String {
        self.handle.query(|e| e.session.as_ref().map(|s| s.to_kicad_string())).flatten().expect("board open")
    }

    /// The undo history, oldest first: each entry's title and whether it is applied.
    fn history(&self) -> Vec<(String, bool)> {
        let entries = self.handle.query(|e| e.session.as_ref().map(|s| s.entries())).flatten().expect("board open");
        entries.into_iter().map(|e| (e.title, e.applied)).collect()
    }

    /// Where the footprint is, in millimetres.
    fn at(&self, reference: &'static str) -> (f64, f64) {
        let pos = self.handle.query(move |e| e.board().ok().and_then(|b| b.footprint(reference)).map(|f| f.pos));
        let pos = pos.flatten().expect("footprint");
        (pos.x as f64 / 1e6, pos.y as f64 / 1e6)
    }

    /// The user's own command, not through the API.
    fn user(&self, command: &str) {
        let reply = self.handle.invoke_wait(command, Params::new());
        assert!(!reply.is_error, "{command}: {}", reply.text);
    }
}

struct Client {
    out: TcpStream,
    replies: BufReader<TcpStream>,
}

impl Client {
    fn connect(served: &Served) -> Client {
        let out = TcpStream::connect(("127.0.0.1", served.port)).expect("connect");
        out.set_read_timeout(Some(Duration::from_secs(60))).expect("timeout");
        let replies = BufReader::new(out.try_clone().expect("clone"));
        let mut c = Client { out, replies };
        let greeting = c.send(&json!({ "token": TOKEN }));
        assert_eq!(greeting["ok"], true, "{greeting}");
        c
    }

    fn send(&mut self, request: &Json) -> Json {
        self.out.write_all(format!("{request}\n").as_bytes()).expect("send");
        let mut line = String::new();
        self.replies.read_line(&mut line).expect("read reply");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("reply is not JSON ({e}): {line:?}"))
    }

    fn run(&mut self, command: &str, params: Json) -> Json {
        self.send(&json!({ "id": command, "command": command, "params": params }))
    }

    fn ok(&mut self, command: &str, params: Json) -> Json {
        let reply = self.run(command, params);
        assert_eq!(reply["ok"], true, "{command}: {reply}");
        reply
    }

    fn refused(&mut self, command: &str, params: Json, why: &str) {
        let reply = self.run(command, params);
        assert!(reply["ok"] == false && reply["error"].as_str().is_some_and(|e| e.contains(why)), "{command}: {reply}");
    }

    fn begin(&mut self, name: &str) {
        self.ok("commit.begin", json!({ "name": name }));
    }

    fn move_to(&mut self, reference: &str, x: f64, y: f64) {
        self.ok("place.move", json!({ "reference": reference, "x": x, "y": y }));
    }
}

// req: REQ_UI_230
#[test]
fn req_ui_230_changes_between_begin_and_end_are_one_undo_step() {
    let s = serve();
    let before = s.board_text();
    let mut c = Client::connect(&s);

    c.begin("Nudge R1");
    for i in 1..=10 {
        c.move_to("R1", 10.0 + f64::from(i) * 0.5, 12.0);
    }
    // Nothing is committed until the group ends.
    assert_eq!(s.board_text(), before);
    assert_eq!(s.history(), []);
    c.ok("commit.end", json!({}));

    assert_eq!(s.at("R1"), (15.0, 12.0));
    assert_eq!(s.history(), [("Nudge R1".to_owned(), true)]);
    let after = s.board_text();
    c.ok("edit.undo", json!({}));
    assert_eq!(s.board_text(), before, "one undo restores all ten moves");
    c.ok("edit.redo", json!({}));
    assert_eq!(s.board_text(), after);

    // Changes of several kinds, a route among them, are one step too.
    c.begin("Route and draw");
    c.ok("route.begin", json!({ "from": "R1.1", "layer": "F.Cu", "width": 0.25 }));
    c.ok("route.to", json!({ "x": 14, "y": 15 }));
    c.ok("route.to", json!({ "x": 19, "y": 15 }));
    c.ok("route.to", json!({ "pad": "R2.1" }));
    c.ok("route.commit", json!({}));
    c.ok("draw.line", json!({ "layer": "Dwgs.User", "start": "1,1", "end": "10,1", "width": 0.2 }));
    c.move_to("R2", 25.0, 20.0);
    c.ok("commit.end", json!({}));
    let routed = s.board_text();
    assert!(routed.contains("(segment") && routed.contains("Dwgs.User"), "{routed}");
    assert_eq!(s.history().len(), 2);
    s.user("edit.undo");
    assert_eq!(s.board_text(), after);
    s.user("edit.redo");
    assert_eq!(s.board_text(), routed);
}

// req: REQ_UI_230
#[test]
fn api_dropped_connection_aborts_open_group() {
    let s = serve();
    let before = s.board_text();
    let holders = Arc::strong_count(&s.registry);
    let mut c = Client::connect(&s);
    c.begin("Never ended");
    c.move_to("R1", 30.0, 20.0);
    assert!(Arc::strong_count(&s.registry) > holders, "the open group has an engine of its own");
    drop(c);

    // The server notices the closed connection and drops the group's engine.
    let deadline = Instant::now() + Duration::from_secs(60);
    while Arc::strong_count(&s.registry) != holders {
        assert!(Instant::now() < deadline, "the group outlived its connection");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(s.board_text(), before);
    assert_eq!(s.history(), []);

    // A group belongs to its connection: the next one has none, and can open its own.
    let mut next = Client::connect(&s);
    next.refused("commit.end", json!({}), "no commit group is open");
    next.begin("Move R2");
    next.move_to("R2", 25.0, 10.0);
    next.ok("commit.end", json!({}));
    assert_eq!((s.at("R1"), s.at("R2")), ((10.0, 10.0), (25.0, 10.0)));
    assert_eq!(s.history(), [("Move R2".to_owned(), true)]);
}

#[test]
fn api_aborted_group_leaves_no_trace_in_the_undo_history() {
    let s = serve();
    let mut c = Client::connect(&s);
    c.move_to("R2", 22.0, 10.0);
    c.move_to("R2", 24.0, 10.0);
    s.user("edit.undo");
    let (before, history) = (s.board_text(), s.history());

    c.begin("Thrown away");
    c.move_to("R1", 12.0, 12.0);
    c.ok("draw.line", json!({ "layer": "Dwgs.User", "start": "1,1", "end": "10,1" }));
    c.ok("commit.abort", json!({}));

    assert_eq!(s.board_text(), before);
    assert_eq!(s.history(), history, "the redo step is still there, and nothing else");
    s.user("edit.redo");
    assert_eq!(s.at("R2"), (24.0, 10.0));
    c.refused("commit.abort", json!({}), "no commit group is open");
}

#[test]
fn api_open_group_does_not_block_the_user_or_other_clients() {
    let s = serve();
    let mut grouped = Client::connect(&s);
    let mut other = Client::connect(&s);
    grouped.begin("Grouped");
    grouped.move_to("R1", 12.0, 12.0);

    other.move_to("R2", 22.0, 10.0);
    assert_eq!(s.at("R2"), (22.0, 10.0));
    s.user("edit.undo");
    s.user("edit.redo");
    grouped.move_to("R1", 14.0, 14.0);
    other.move_to("R2", 24.0, 10.0);
    assert_eq!(s.history().len(), 2, "the others' commits are steps of their own");
    grouped.ok("commit.end", json!({}));

    assert_eq!((s.at("R1"), s.at("R2")), ((14.0, 14.0), (24.0, 10.0)));
    assert_eq!(s.history().len(), 3);
    s.user("edit.undo");
    assert_eq!((s.at("R1"), s.at("R2")), ((10.0, 10.0), (24.0, 10.0)), "undo takes the group only");
}

#[test]
fn api_group_is_refused_when_its_objects_changed_meanwhile() {
    let s = serve();
    let mut grouped = Client::connect(&s);
    let mut other = Client::connect(&s);
    grouped.begin("Lost");
    grouped.move_to("R1", 12.0, 12.0);
    other.move_to("R1", 30.0, 20.0);
    let history = s.history();

    grouped.refused("commit.end", json!({}), "changed");
    assert_eq!(s.at("R1"), (30.0, 20.0));
    assert_eq!(s.history(), history);
    // The refused group is closed.
    grouped.refused("commit.end", json!({}), "no commit group is open");
}

#[test]
fn api_nested_commit_group_is_an_error() {
    let s = serve();
    let mut c = Client::connect(&s);
    c.refused("commit.end", json!({}), "no commit group is open");
    c.refused("commit.begin", json!({}), "name");
    c.refused("commit.begin", json!({ "name": "  " }), "name");
    c.refused("commit.begin", json!({ "name": "A", "title": "B" }), "unknown parameter 'title'");

    c.begin("Outer");
    c.move_to("R1", 12.0, 12.0);
    c.refused("commit.begin", json!({ "name": "Inner" }), "do not nest");
    c.refused("commit.end", json!({ "name": "Outer" }), "unknown parameter 'name'");
    // The open group is as it was.
    c.ok("commit.end", json!({}));
    assert_eq!(s.at("R1"), (12.0, 12.0));
    assert_eq!(s.history(), [("Outer".to_owned(), true)]);

    // A group that changes nothing leaves no step.
    c.begin("Empty");
    c.ok("commit.end", json!({}));
    assert_eq!(s.history().len(), 1);
}

#[test]
fn api_group_refuses_what_cannot_be_part_of_one() {
    let s = serve();
    let file = std::fs::read(s.dir.board()).expect("read board");
    let path = s.dir.board().display().to_string();
    let mut c = Client::connect(&s);
    c.begin("Guarded");
    c.move_to("R1", 12.0, 10.0);
    for (command, params) in [
        ("board.save", json!({})),
        ("board.open", json!({ "path": path })),
        ("file.revert", json!({})),
        ("checkpoint.save", json!({ "name": "a" })),
        ("checkpoint.restore", json!({ "name": "a" })),
    ] {
        c.refused(command, params, "not available inside a commit group");
    }
    // Nor does a macro get the group's uncommitted changes into the file.
    let macro_file = s.dir.0.join("save.tl");
    std::fs::write(&macro_file, "board.save\n").expect("write macro");
    c.refused("macro.play", json!({ "file": macro_file.display().to_string() }), "not committed");
    assert_eq!(std::fs::read(s.dir.board()).expect("read board"), file, "the group is not written to the file");

    // A route in progress would be lost with the group: it is finished or dropped first.
    c.ok("route.begin", json!({ "from": "R1.1", "layer": "F.Cu" }));
    c.refused("commit.end", json!({}), "route");
    c.ok("route.abort", json!({}));
    c.ok("commit.end", json!({}));
    assert_eq!(s.at("R1"), (12.0, 10.0));
    assert_eq!(s.history().len(), 1);
}

#[test]
fn api_group_whose_board_a_macro_replaced_is_refused() {
    let s = serve();
    // A save records the version of the local history that the second macro restores.
    s.user("board.save");
    for (name, line) in [("revert.tl", "file.revert\n"), ("restore.tl", "file.history_restore id=latest\n")] {
        let macro_file = s.dir.0.join(name);
        std::fs::write(&macro_file, line).expect("write macro");
        let (before, history) = (s.board_text(), s.history());
        let mut c = Client::connect(&s);
        c.begin("Replaced");
        c.move_to("R1", 12.0, 12.0);
        c.ok("macro.play", json!({ "file": macro_file.display().to_string() }));
        c.move_to("R2", 22.0, 12.0);
        c.refused("commit.end", json!({}), "replaced");
        assert_eq!(s.board_text(), before, "{name}: nothing of the group reaches the served board");
        assert_eq!(s.history(), history, "{name}");
        c.refused("commit.end", json!({}), "no commit group is open");
    }
}
