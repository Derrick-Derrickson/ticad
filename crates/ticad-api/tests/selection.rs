//! Selection requests of the JSON encoding.

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use ticad_dsl::serve::ServeState;
use ticad_edit::{EditorState, Registry, SelectionHandle};
use ticad_engine::command::Params;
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
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1")))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-2") (at 20 10)
    (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-2")))
  (segment (start 9 10) (end 19 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-1")))
"#;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A served board: its temporary directory, the engine behind it and the port.
fn start(name: &str) -> (TempDir, Arc<EngineHandle>, u16) {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-api-selection-{}-{name}", std::process::id())));
    std::fs::create_dir_all(&dir.0).expect("create temp dir");
    let path = dir.0.join("selection.kicad_pcb");
    std::fs::write(&path, BOARD).expect("write board");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e.open(&path).unwrap_or_else(|err| panic!("open: {}", err.0));
    let handle = Arc::new(EngineHandle::spawn(e));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let state = Arc::new(ServeState::new("api-selection-test"));
    let served = handle.clone();
    std::thread::spawn(move || ticad_api::serve(listener, served, state, TOKEN.to_owned()));
    (dir, handle, port)
}

/// The selection an editor on this board uses, as the GUI attaches it.
fn editor_selection(handle: &EngineHandle) -> SelectionHandle {
    let dispatcher = handle.dispatcher().expect("dispatcher");
    let registry = dispatcher.as_any().downcast_ref::<Registry>().expect("registry");
    let mut editor = EditorState::new();
    editor.attach_selection(registry.selection());
    editor.shared_selection().expect("attached").clone()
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
        let mut c = Client { out, replies };
        let greeting = c.send(json!({ "token": TOKEN }));
        assert_eq!(greeting["ok"], true, "{greeting}");
        c
    }

    fn send(&mut self, request: Json) -> Json {
        self.out.write_all(format!("{request}\n").as_bytes()).expect("send");
        let mut line = String::new();
        self.replies.read_line(&mut line).expect("read reply");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("reply is not JSON ({e}): {line:?}"))
    }

    /// The selection in the reply to `command` on `items`.
    fn selection(&mut self, command: &str, items: Option<&[&str]>) -> Json {
        let mut request = json!({ "id": 1, "command": command });
        if let Some(items) = items {
            request["params"] = json!({ "items": items });
        }
        let reply = self.send(request);
        assert_eq!(reply["ok"], true, "{reply}");
        reply["selection"].clone()
    }
}

fn r1() -> Json {
    json!({ "uuid": "fp-1", "kind": "footprint", "reference": "R1" })
}

fn r2() -> Json {
    json!({ "uuid": "fp-2", "kind": "footprint", "reference": "R2" })
}

fn track() -> Json {
    json!({ "uuid": "trk-1", "kind": "track", "net": "N1" })
}

// req: REQ_UI_228
#[test]
fn req_ui_228_api_client_reads_and_changes_selection() {
    let (_dir, handle, port) = start("change");
    let editor = editor_selection(&handle);
    let mut first = Client::connect(port);
    let mut second = Client::connect(port);
    assert_eq!(first.selection("selection.get", None), json!([]));

    assert_eq!(first.selection("selection.set", Some(&["R1", "R2"])), json!([r1(), r2()]));
    assert_eq!(editor.items(), ["fp-1", "fp-2"]);
    assert_eq!(second.selection("selection.get", None), json!([r1(), r2()]));

    // A UUID, and an object that is already selected.
    assert_eq!(second.selection("selection.add", Some(&["trk-1", "R1"])), json!([r1(), r2(), track()]));
    assert_eq!(editor.items(), ["fp-1", "fp-2", "trk-1"]);
    assert_eq!(first.selection("selection.remove", Some(&["fp-1"])), json!([r2(), track()]));
    assert_eq!(editor.items(), ["fp-2", "trk-1"]);
    assert_eq!(second.selection("selection.clear", None), json!([]));
    assert!(editor.is_empty());

    // What the user selects in the editor is what a client reads.
    editor.replace(["pad-1".to_owned()]);
    let pad = json!({ "uuid": "pad-1", "kind": "pad", "reference": "R1.1", "net": "N1" });
    assert_eq!(first.selection("selection.get", None), json!([pad]));
}

#[test]
fn api_selection_of_unknown_item_is_an_error_naming_it() {
    let (_dir, handle, port) = start("unknown");
    let editor = editor_selection(&handle);
    let mut client = Client::connect(port);
    client.selection("selection.set", Some(&["R1"]));
    for command in ["selection.set", "selection.add", "selection.remove"] {
        let reply = client.send(json!({ "id": 2, "command": command, "params": { "items": ["R2", "no-1", "no-2"] } }));
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(reply["error"], format!("{command}: unknown item(s) 'no-1', 'no-2'"));
        assert_eq!(editor.items(), ["fp-1"], "{command} changed the selection");
    }
}

#[test]
fn api_selection_drops_a_deleted_object() {
    let (_dir, handle, port) = start("deleted");
    let mut client = Client::connect(port);
    client.selection("selection.set", Some(&["trk-1", "R2"]));
    let reply = handle.invoke_wait("object.remove", Params::new().text("target", "trk-1"));
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(client.selection("selection.get", None), json!([r2()]));
    assert_eq!(client.selection("selection.add", Some(&["R1"])), json!([r2(), r1()]));
}

#[test]
fn api_selection_rejects_bad_parameters() {
    let (_dir, _handle, port) = start("params");
    let mut client = Client::connect(port);
    let mut refused = |command: &str, params: Json, error: &str| {
        let reply = client.send(json!({ "id": 3, "command": command, "params": params }));
        assert_eq!(reply["ok"], false, "{reply}");
        assert_eq!(reply["error"], error);
    };
    let list = "items is a list of UUIDs or references";
    refused("selection.set", json!({}), &format!("selection.set: {list}"));
    refused("selection.add", json!({ "items": [1] }), &format!("selection.add: {list}"));
    refused("selection.clear", json!({ "items": [] }), "selection.clear: unknown parameter 'items'");
    refused("selection.drop", json!({}), "unknown command 'selection.drop'");
}
