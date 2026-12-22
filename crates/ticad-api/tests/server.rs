//! The inter-process API: the JSON encoding and the unchanged tl encoding on one listener.

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use ticad_api::{API_VERSION, TICAD_VERSION};
use ticad_dsl::serve::{self, ServeState};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;

const TOKEN: &str = "test-token";

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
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

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad-api-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_board(dir: &Path) -> Arc<EngineHandle> {
    let path = dir.join("api.kicad_pcb");
    std::fs::write(&path, BOARD).expect("write board");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e.open(&path).unwrap_or_else(|err| panic!("open: {}", err.0));
    Arc::new(EngineHandle::spawn(e))
}

/// Serve `handle` on a free loopback port and return the port.
fn start(handle: Arc<EngineHandle>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let state = Arc::new(ServeState::new("api-test"));
    std::thread::spawn(move || ticad_api::serve(listener, handle, state, TOKEN.to_owned()));
    port
}

fn board_text(h: &EngineHandle) -> String {
    h.query(|e| e.session.as_ref().map(|s| s.to_kicad_string())).flatten().expect("board open")
}

struct Client {
    out: TcpStream,
    replies: BufReader<TcpStream>,
}

impl Client {
    fn connect(port: u16) -> Client {
        let out = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        out.set_read_timeout(Some(Duration::from_secs(60))).expect("timeout");
        let replies = BufReader::new(out.try_clone().expect("clone"));
        Client { out, replies }
    }

    fn authenticated(port: u16) -> Client {
        let mut c = Client::connect(port);
        let greeting = c.send(&json!({ "token": TOKEN }).to_string());
        assert_eq!(greeting["ok"], true, "{greeting}");
        c
    }

    fn send(&mut self, line: &str) -> Json {
        self.out.write_all(format!("{line}\n").as_bytes()).expect("send");
        self.reply()
    }

    fn reply(&mut self) -> Json {
        let mut line = String::new();
        self.replies.read_line(&mut line).expect("read reply");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("reply is not JSON ({e}): {line:?}"))
    }

    fn closed(&mut self) -> bool {
        let mut rest = Vec::new();
        self.replies.read_to_end(&mut rest).is_ok() && rest.is_empty()
    }
}

/// A client with nothing but Python's standard library.
const PYTHON_CLIENT: &str = r#"
import json, socket, sys
port, token = int(sys.argv[1]), sys.argv[2]
sock = socket.create_connection(("127.0.0.1", port), timeout=60)
stream = sock.makefile("rw", encoding="utf-8", newline="\n")
def call(request):
    stream.write(json.dumps(request) + "\n")
    stream.flush()
    reply = json.loads(stream.readline())
    assert reply["ok"], reply
    return reply
call({"token": token})
summary = call({"id": 1, "command": "board.info"})
assert summary["id"] == 1 and "1 footprints" in summary["text"], summary
call({"id": 2, "command": "place.move", "params": {"reference": "R1", "x": 12.5, "y": 14}})
moved = call({"id": 3, "command": "query.footprints", "params": {}})
assert "R1" in moved["text"], moved
print(summary["text"])
"#;

// req: REQ_UI_226
#[test]
fn req_ui_226_external_process_queries_and_modifies_board() {
    let dir = TempDir::new();
    let h = open_board(&dir.0);
    let port = start(h.clone());
    assert!(board_text(&h).contains("(at 10 10)"));

    // `python3`, or `python` where only that name is installed.
    let python = ["python3", "python"]
        .into_iter()
        .find(|p| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success()))
        .expect("a Python 3 interpreter on PATH");
    let out = Command::new(python)
        .args(["-I", "-c", PYTHON_CLIENT, &port.to_string(), TOKEN])
        .output()
        .expect("run python");

    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("outline"));
    let after = board_text(&h);
    assert!(after.contains("(at 12.5 14)"), "{after}");
    assert!(!after.contains("(at 10 10)"), "{after}");
}

// req: REQ_UI_227
#[test]
fn req_ui_227_api_version_reported_in_greeting_and_on_request() {
    let dir = TempDir::new();
    let port = start(open_board(&dir.0));
    let parts: Vec<&str> = API_VERSION.split('.').collect();
    assert!(parts.len() == 3 && parts.iter().all(|p| p.parse::<u32>().is_ok()), "{API_VERSION}");

    let mut c = Client::connect(port);
    let greeting = c.send(&json!({ "token": TOKEN }).to_string());
    assert_eq!(greeting["api_version"], API_VERSION, "{greeting}");
    assert_eq!(greeting["ticad_version"], TICAD_VERSION, "{greeting}");

    let reply = c.send(r#"{"id":"v","command":"api.version"}"#);
    assert_eq!(reply, json!({ "id": "v", "ok": true, "api_version": API_VERSION, "ticad_version": TICAD_VERSION }));
}

#[test]
fn existing_tl_serve_protocol_unchanged() {
    let (served_dir, direct_dir) = (TempDir::new(), TempDir::new());
    let port = start(open_board(&served_dir.0)).to_string();
    // The reference is the tl handler on a board of its own, given the same requests.
    let direct = open_board(&direct_dir.0);
    let state = ServeState::new("api-test");
    let expected = |text: &str| {
        let mut target: &EngineHandle = &direct;
        serve::handle(&mut target, &state, text)
    };
    let here = |s: String, dir: &TempDir| s.replace(&dir.0.display().to_string(), "DIR");

    for request in ["@@rev", "@@board", "?i\n", "  \n\nmv R1 12,12\n", "@@rev", "@@board", "nonsense\nundo\n", "undo\n", ""] {
        let got = serve::request(&port, request).expect("tl reply");
        assert_eq!(here(got, &served_dir), here(expected(request), &direct_dir), "request {request:?}");
    }
}

#[test]
fn api_rejects_connection_without_token() {
    let dir = TempDir::new();
    let h = open_board(&dir.0);
    let port = start(h.clone());
    let before = board_text(&h);
    let requests = [
        r#"{"id":1,"command":"place.move","params":{"reference":"R1","x":20,"y":20}}"#,
        r#"{"token":"wrong"}"#,
        r#"{"token":""}"#,
        r#"{"token":7}"#,
    ];
    for request in requests {
        let mut c = Client::connect(port);
        let reply = c.send(request);
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(reply["error"].as_str().is_some_and(|e| e.contains("token")), "{reply}");
        assert!(reply.get("api_version").is_none(), "{reply}");
        assert!(c.closed(), "the connection stayed open after {request}");
    }
    assert_eq!(board_text(&h), before);
}

#[test]
fn malformed_requests_get_an_error_reply_on_an_open_connection() {
    let dir = TempDir::new();
    let h = open_board(&dir.0);
    let port = start(h.clone());

    // Before the token as well as after it.
    let mut c = Client::connect(port);
    assert_eq!(c.send("{not json")["ok"], false);
    assert_eq!(c.send(&json!({ "token": TOKEN }).to_string())["ok"], true);

    for request in [
        "{not json",
        "[1,2]",
        r#"{"id":2}"#,
        r#"{"id":2,"command":5}"#,
        r#"{"id":2,"command":"place.move","params":[1]}"#,
        r#"{"id":2,"command":"place.move","params":{"reference":{}}}"#,
        r#"{"id":2,"command":"place.move","params":{"reference":"R1","x":1,"y":1,"z":1}}"#,
        r#"{"id":2,"command":"no.such_command"}"#,
    ] {
        let reply = c.send(request);
        assert_eq!(reply["ok"], false, "{request}: {reply}");
        assert!(reply["error"].as_str().is_some_and(|e| !e.is_empty()), "{request}: {reply}");
    }

    // A list for a name the registry does not know is reported as the unknown name.
    let reply = c.send(r#"{"command":"no.such_command","params":{"a":[1]}}"#);
    assert!(reply["error"].as_str().is_some_and(|e| e.contains("unknown command")), "{reply}");
    let reply = c.send(r#"{"command":"board.info","params":{"a":[1]}}"#);
    assert!(reply["error"].as_str().is_some_and(|e| e.contains("unknown parameter")), "{reply}");

    c.out.write_all(b"{\"id\":\xff}\n").expect("send");
    assert_eq!(c.reply()["ok"], false);
    c.out.write_all(&vec![b' '; ticad_api::MAX_REQUEST_BYTES + 1]).expect("send");
    let reply = c.send("");
    assert!(reply["error"].as_str().is_some_and(|e| e.contains("longer")), "{reply}");

    let ok = c.send(r#"{"id":3,"command":"board.info"}"#);
    assert_eq!((ok["id"].as_i64(), ok["ok"].as_bool()), (Some(3), Some(true)), "{ok}");
}

// `route.width` is declared read-only but sets the engine's routing settings, so it has to reach the
// engine that the next command, in either encoding, will use.
#[test]
fn a_setting_made_over_json_is_kept() {
    let dir = TempDir::new();
    let port = start(open_board(&dir.0));
    let mut c = Client::authenticated(port);
    let set = c.send(r#"{"command":"route.width","params":{"value":"0.5"}}"#);
    assert_eq!(set["ok"], true, "{set}");
    let read = c.send(r#"{"command":"route.width"}"#);
    assert!(read["text"].as_str().is_some_and(|t| t.contains("0.5") && t.contains("override")), "{read}");
    let tl = serve::request(&port.to_string(), "route.width\n").expect("tl reply");
    assert!(tl.contains("0.5") && tl.contains("override"), "{tl}");
}

#[test]
fn length_numbers_are_millimetres_and_strings_may_name_a_unit() {
    let dir = TempDir::new();
    let h = open_board(&dir.0);
    let mut c = Client::authenticated(start(h.clone()));
    let units = c.send(r#"{"command":"view.units","params":{"unit":"mil"}}"#);
    assert_eq!(units["ok"], true, "{units}");
    let moved = c.send(r#"{"command":"place.move","params":{"reference":"R1","x":20,"y":"1000mil"}}"#);
    assert_eq!(moved["ok"], true, "{moved}");
    assert!(board_text(&h).contains("(at 20 25.4)"), "{}", board_text(&h));
}

#[test]
fn a_listener_off_loopback_is_refused() {
    let dir = TempDir::new();
    let listener = TcpListener::bind("0.0.0.0:0").expect("bind");
    let err = ticad_api::serve(listener, open_board(&dir.0), Arc::new(ServeState::new("x")), TOKEN.to_owned()).expect_err("refused");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
}

#[test]
fn session_tokens_differ() {
    let (a, b) = (ticad_api::session_token().expect("token"), ticad_api::session_token().expect("token"));
    assert_eq!(a.len(), 32);
    assert_ne!(a, b);
}
