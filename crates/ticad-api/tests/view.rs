//! View state requests of the JSON encoding, served by the engine of a headless GUI.

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_dsl::serve::ServeState;
use ticad_engine::handle::EngineHandle;
use ticad_ui::app::HeadlessShell;

const TOKEN: &str = "test-token";

/// Tracks of two nets cross on two layers, so that the active layer shows.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 8)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -2 0) (size 2 2) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 2 0) (size 2 2) (layers "F.Cu") (net 2 "N2") (uuid "pad-2")))
  (segment (start 5 15) (end 35 15) (width 3) (layer "F.Cu") (net 1) (uuid "trk-1"))
  (segment (start 20 3) (end 20 27) (width 3) (layer "B.Cu") (net 2) (uuid "trk-2")))
"#;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A GUI on a temporary copy of the board, its engine served to API clients.
struct Gui {
    shell: HeadlessShell,
    handle: Arc<EngineHandle>,
    port: u16,
    time: Duration,
    _dir: TempDir,
}

impl Gui {
    fn start(name: &str) -> Gui {
        let dir = TempDir(std::env::temp_dir().join(format!("ticad-api-view-{}-{name}", std::process::id())));
        std::fs::create_dir_all(&dir.0).expect("create temp dir");
        let path = dir.0.join("view.kicad_pcb");
        std::fs::write(&path, BOARD).expect("write board");
        let mut shell = HeadlessShell::new(Some(path), [1000, 700]).expect("start shell");
        shell.render_initial();
        let handle = Arc::new(shell.shell.state.handle.clone());
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("address").port();
        let state = Arc::new(ServeState::new("api-view-test"));
        let served = handle.clone();
        std::thread::spawn(move || ticad_api::serve(listener, served, state, TOKEN.to_owned()));
        Gui { shell, handle, port, time: Duration::from_secs(1), _dir: dir }
    }

    /// The canvas pixels once the GUI, given no input, has drawn everything it has to.
    fn canvas(&mut self) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut quiet = 0;
        while quiet < 5 && Instant::now() < deadline {
            self.time += Duration::from_millis(16);
            let presented = self.shell.step_idle(self.time);
            if presented || self.shell.is_async_render_pending() {
                quiet = 0;
                std::thread::sleep(Duration::from_millis(2));
            } else {
                quiet += 1;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let rect = self.shell.regions().canvas.expect("canvas");
        let rgba = self.shell.screenshot_rgba();
        let (left, right) = (rect.min.x.ceil() as usize, rect.max.x.floor() as usize);
        let (top, bottom) = (rect.min.y.ceil() as usize, rect.max.y.floor() as usize);
        assert!(right > left && bottom > top, "no canvas: {rect:?}");
        (top..bottom).flat_map(|y| rgba[(y * 1000 + left) * 4..(y * 1000 + right) * 4].to_vec()).collect()
    }

    /// The canvas, which must differ from `before`.
    fn changed(&mut self, before: &[u8], what: &str) -> Vec<u8> {
        let after = self.canvas();
        assert!(after != before, "the screenshot does not show {what}");
        after
    }

    fn board_text(&self) -> String {
        self.handle.query(|e| e.session.as_ref().map(|s| s.to_kicad_string())).flatten().expect("board open")
    }

    fn revision(&self) -> u64 {
        self.handle.latest().expect("board open").rev
    }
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

    /// The state in the reply to `command`, under the name of the request group.
    fn call(&mut self, command: &str, params: Json) -> Json {
        let reply = self.send(json!({ "id": 1, "command": command, "params": params }));
        assert_eq!(reply["ok"], true, "{command}: {reply}");
        let group = command.split_once('.').expect("group.verb").0;
        assert!(reply[group].is_object(), "{reply}");
        reply[group].clone()
    }

    /// Set `params` and check that the reply is what a read then gives.
    fn set(&mut self, group: &str, params: Json) -> Json {
        let set = self.call(&format!("{group}.set"), params);
        assert_eq!(self.call(&format!("{group}.get"), json!({})), set);
        set
    }

    fn refused(&mut self, command: &str, params: Json) -> String {
        let reply = self.send(json!({ "id": 2, "command": command, "params": params }));
        assert_eq!(reply["ok"], false, "{command} {params}: {reply}");
        reply["error"].as_str().expect("error text").to_owned()
    }

    fn everything(&mut self) -> Vec<Json> {
        ["layers", "appearance", "extents", "highlight"].iter().map(|g| self.call(&format!("{g}.get"), json!({}))).collect()
    }
}

fn near(value: &Json, want: f64) -> bool {
    value.as_f64().is_some_and(|v| (v - want).abs() < 1e-3)
}

// req: REQ_UI_237
#[test]
fn req_ui_237_api_reads_and_sets_layers_active_layer_appearance_extents_highlight() {
    let mut gui = Gui::start("all");
    let mut client = Client::connect(gui.port);
    let board = gui.board_text();
    let revision = gui.revision();

    let start = gui.canvas();
    assert!(start == gui.canvas(), "an idle canvas does not change");

    // Visible layers.
    let layers = client.call("layers.get", json!({}));
    assert_eq!(layers["all"], json!(["F.Cu", "B.Cu", "Edge.Cuts"]));
    assert_eq!(layers["active"], "F.Cu");
    let hidden = client.set("layers", json!({ "visible": ["F.Cu", "Edge.Cuts"] }));
    assert_eq!(hidden["visible"], json!(["F.Cu", "Edge.Cuts"]));
    let shown = gui.changed(&start, "a hidden layer");
    let visible = client.set("layers", json!({ "visible": ["Edge.Cuts", "B.Cu", "F.Cu"] }));
    assert_eq!(visible["visible"], json!(["F.Cu", "B.Cu", "Edge.Cuts"]));
    let shown = gui.changed(&shown, "a layer shown again");

    // Active layer.
    assert_eq!(client.set("layers", json!({ "active": "B.Cu" }))["active"], "B.Cu");
    let mut shown = gui.changed(&shown, "the active layer");

    // Appearance: per-layer colour and opacity, display modes, preset.
    let a = client.set("appearance", json!({ "layers": { "F.Cu": { "colour": "#00FF00" } } }));
    assert_eq!(a["layers"]["F.Cu"]["colour"], "#00FF00");
    assert_eq!(a["layers"]["F.Cu"]["colour_overridden"], true);
    assert_eq!(a["layers"]["B.Cu"]["colour_overridden"], false);
    shown = gui.changed(&shown, "a layer colour");

    let a = client.set("appearance", json!({ "layers": { "F.Cu": { "opacity": 0.3 } } }));
    assert!(near(&a["layers"]["F.Cu"]["opacity"], 0.3), "{a}");
    shown = gui.changed(&shown, "a layer opacity");

    let a = client.set("appearance", json!({ "classes": { "track": { "fill": "outline" } } }));
    assert_eq!(a["classes"]["track"]["fill"], "outline");
    shown = gui.changed(&shown, "outline tracks");

    let a = client.set("appearance", json!({ "classes": { "pad_front": { "visible": false, "opacity": "50%" } } }));
    assert_eq!(a["classes"]["pad_front"]["visible"], false);
    assert!(near(&a["classes"]["pad_front"]["opacity"], 0.5), "{a}");
    shown = gui.changed(&shown, "hidden pads");

    let a = client.set("appearance", json!({ "emphasis": { "mode": "dim", "dim": 0.1 } }));
    assert_eq!(a["emphasis"]["mode"], "dim");
    assert!(near(&a["emphasis"]["dim"], 0.1), "{a}");
    shown = gui.changed(&shown, "dimmed inactive layers");

    let a = client.set("appearance", json!({ "emphasis": { "mode": "normal" }, "flipped": true }));
    assert_eq!(a["flipped"], true);
    shown = gui.changed(&shown, "the flipped view");

    let a = client.set("appearance", json!({ "flipped": false, "preset": "back" }));
    assert_eq!(a["preset"], "back");
    assert_eq!(a["flipped"], false);
    assert_eq!(client.call("layers.get", json!({}))["visible"], json!(["B.Cu"]));
    shown = gui.changed(&shown, "a preset");

    let a = client.set("appearance", json!({ "preset": "all", "theme": "standard-light", "zones": { "hatch": "edge" }, "filter": { "mode": "mask", "intensity": 0.5 } }));
    assert_eq!((&a["preset"], &a["theme"]), (&json!("all"), &json!("standard-light")));
    assert_eq!(a["zones"], json!({ "mode": "filled", "hatch": "edge" }));
    assert_eq!(a["filter"]["mode"], "mask");
    assert!(near(&a["filter"]["intensity"], 0.5), "{a}");
    shown = gui.changed(&shown, "a theme");

    let a = client.set("appearance", json!({ "layers": { "F.Cu": { "colour": null } } }));
    assert_eq!(a["layers"]["F.Cu"]["colour_overridden"], false);
    shown = gui.changed(&shown, "the theme's colour again");

    // View extents: centre and scale, then a rectangle.
    let extents = client.set("extents", json!({ "center": [10, "8mm"], "mm_per_px": 0.02 }));
    assert_eq!(extents["center"], json!([10.0, 8.0]));
    assert!(near(&extents["mm_per_px"], 0.02), "{extents}");
    shown = gui.changed(&shown, "a new centre and scale");

    let extents = client.set("extents", json!({ "rect": [10, 5, 30, 25] }));
    assert_eq!(extents["center"], json!([20.0, 15.0]));
    let rect: Vec<f64> = extents["rect"].as_array().expect("rect").iter().filter_map(Json::as_f64).collect();
    assert!(rect[0] <= 10.001 && rect[1] <= 5.001 && rect[2] >= 29.999 && rect[3] >= 24.999, "{extents}");
    // One side of the rectangle fills the viewport.
    assert!((rect[2] - rect[0] - 20.0).abs() < 1e-3 || (rect[3] - rect[1] - 20.0).abs() < 1e-3, "{extents}");
    shown = gui.changed(&shown, "a new rectangle");

    // Highlighting: nets, then objects.
    let highlight = client.set("highlight", json!({ "nets": ["N1"] }));
    assert_eq!(highlight, json!({ "nets": ["N1"], "objects": [] }));
    let net = gui.changed(&shown, "a highlighted net");
    let highlight = client.set("highlight", json!({ "objects": ["R1"] }));
    assert_eq!(highlight, json!({ "nets": [], "objects": [{ "uuid": "fp-1", "kind": "footprint", "reference": "R1" }] }));
    let object = gui.changed(&net, "a highlighted object");
    assert!(object != shown, "the screenshot does not show a highlighted object");
    let highlight = client.set("highlight", json!({ "nets": ["N2"], "objects": ["trk-1"] }));
    assert_eq!(highlight["nets"], json!(["N2"]));
    assert_eq!(highlight["objects"][0]["uuid"], "trk-1");
    gui.changed(&object, "a highlighted net and object");
    assert_eq!(client.set("highlight", json!({ "nets": [] })), json!({ "nets": [], "objects": [] }));
    assert!(gui.canvas() == shown, "clearing the highlight restores the canvas");

    // None of it is a board change or an undo step.
    assert_eq!(gui.board_text(), board);
    assert_eq!(gui.revision(), revision);
    assert!(!gui.handle.is_unsaved());
}

#[test]
fn api_view_refused_request_changes_nothing() {
    let mut gui = Gui::start("refused");
    let mut client = Client::connect(gui.port);
    client.set("highlight", json!({ "nets": ["N1"] }));
    // The GUI settles its viewport before the state is read.
    gui.canvas();
    let before = client.everything();

    assert_eq!(client.refused("layers.set", json!({ "visible": ["F.Cu", "no.Cu"] })), "layers.set: unknown layer 'no.Cu'");
    assert_eq!(client.refused("layers.set", json!({ "visible": [], "active": "In1.Cu" })), "layers.set: unknown layer 'In1.Cu'");
    assert_eq!(client.refused("layers.set", json!({ "shown": [] })), "layers.set: unknown parameter 'shown'");
    assert_eq!(client.refused("layers.get", json!({ "active": "B.Cu" })), "layers.get: unknown parameter 'active'");
    // What a request changed before the part that is refused is put back.
    let error = client.refused("appearance.set", json!({ "preset": "back", "layers": { "F.Cu": { "colour": "green" } } }));
    assert!(error.starts_with("appearance.set: colour 'green'"), "{error}");
    client.refused("appearance.set", json!({ "preset": "back", "flipped": "yes" }));
    client.refused("appearance.set", json!({ "preset": "no-such-preset" }));
    client.refused("appearance.set", json!({ "theme": "no-such-theme" }));
    client.refused("appearance.set", json!({ "layers": { "F.Cu": { "opacity": 2 } } }));
    client.refused("appearance.set", json!({ "layers": { "F.Cu": { "width": 2 } } }));
    assert_eq!(client.refused("appearance.set", json!({ "classes": { "F.Cu": { "opacity": 0.5 } } })), "appearance.set: unknown object class 'F.Cu'");
    client.refused("appearance.set", json!({ "emphasis": { "mode": "dim", "dim": -1 } }));
    client.refused("extents.set", json!({}));
    client.refused("extents.set", json!({ "rect": [0, 0, 10, 10], "mm_per_px": 1 }));
    client.refused("extents.set", json!({ "rect": [1, 1, 1, 1] }));
    client.refused("extents.set", json!({ "rect": [0, 0, 10] }));
    client.refused("extents.set", json!({ "mm_per_px": 0 }));
    client.refused("extents.set", json!({ "center": [1e300, 0] }));
    client.refused("highlight.set", json!({}));
    assert_eq!(client.refused("highlight.set", json!({ "nets": ["N1", "N9"] })), "highlight.set: unknown net 'N9'");
    assert_eq!(client.refused("highlight.set", json!({ "objects": ["R9"] })), "highlight.set: unknown item(s) 'R9'");

    assert_eq!(client.everything(), before);
}

#[test]
fn api_view_state_is_not_part_of_a_commit_group() {
    let mut gui = Gui::start("group");
    let mut client = Client::connect(gui.port);
    let start = gui.canvas();
    let reply = client.send(json!({ "id": 3, "command": "commit.begin", "params": { "name": "Look" } }));
    assert_eq!(reply["ok"], true, "{reply}");
    client.set("layers", json!({ "visible": ["F.Cu"] }));
    gui.changed(&start, "a change made inside a group");
    let reply = client.send(json!({ "id": 4, "command": "commit.abort" }));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(client.call("layers.get", json!({}))["visible"], json!(["F.Cu"]));
}
