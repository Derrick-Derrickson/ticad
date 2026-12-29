//! Running registry commands by ID over the JSON encoding, and `commands.list` (REQ_UI_229).

use serde_json::{json, Map, Value as Json};
use std::any::Any;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_dsl::serve::{self, ServeState};
use ticad_edit::params::bind;
use ticad_edit::units::DisplayUnits;
use ticad_edit::{CommandSpec, ParamType, Registry};
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};

const TOKEN: &str = "test-token";

/// The requests the API answers itself, beside the registry's commands.
const API_REQUESTS: [&str; 7] = ["api.version", "commands.list", "selection.get", "selection.set", "selection.add", "selection.remove", "selection.clear"];

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user) (37 "F.SilkS" user) (40 "Dwgs.User" user) (44 "Edge.Cuts" user))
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
        let dir = std::env::temp_dir().join(format!("ticad-api-invoke-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_board(dir: &TempDir) -> Arc<EngineHandle> {
    let path = dir.0.join("invoke.kicad_pcb");
    std::fs::write(&path, BOARD).expect("write board");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    e.open(&path).unwrap_or_else(|err| panic!("open: {}", err.0));
    Arc::new(EngineHandle::spawn(e))
}

fn no_board(dispatch: Arc<dyn Dispatch>) -> Arc<EngineHandle> {
    let mut e = Engine::new();
    e.set_dispatch(dispatch);
    Arc::new(EngineHandle::spawn(e))
}

/// Serve `handle` on a free loopback port and return the port.
fn start(handle: Arc<EngineHandle>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    let state = Arc::new(ServeState::new("api-invoke"));
    std::thread::spawn(move || ticad_api::serve(listener, handle, state, TOKEN.to_owned()));
    port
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
}

fn registry_of(handle: &EngineHandle) -> Arc<dyn Dispatch> {
    handle.dispatcher().expect("dispatcher")
}

fn as_registry(d: &Arc<dyn Dispatch>) -> &Registry {
    d.as_any().downcast_ref::<Registry>().expect("registry")
}

fn specs(registry: &Registry) -> Vec<CommandSpec> {
    registry.iter().cloned().collect()
}

/// A value of each parameter type, as a JSON client writes it and as tl writes it.
fn sample(ty: ParamType) -> (Json, &'static str) {
    match ty {
        ParamType::Text => (json!("a b"), "a b"),
        ParamType::Int => (json!(3), "3"),
        ParamType::Num => (json!(2.5), "2.5"),
        ParamType::Bool => (json!(true), "true"),
        ParamType::Length => (json!(1.25), "1.25mm"),
        ParamType::Angle => (json!(90), "90"),
        ParamType::TextList => (json!(["F.Cu", "B.Cu"]), "F.Cu,B.Cu"),
        ParamType::NumList => (json!([1, 2.5, 3, 4]), "1,2.5,3,4"),
        ParamType::PointList => (json!([[0, 0], [10, 2.5], [-3, 4]]), "0,0 10,2.5 -3,4"),
    }
}

/// A dispatcher that runs nothing: it binds what the API sends against the command's schema, as
/// the registry would, and keeps the result. It shows the registry's specs as its own.
struct Spy {
    registry: Registry,
    got: Mutex<Vec<(String, Result<Params, String>)>>,
}

impl Dispatch for Spy {
    fn dispatch(&self, _: &mut Engine, id: &str, params: Params) -> Reply {
        let spec = self.registry.get(id);
        let bound = spec.ok_or_else(|| "unknown command".to_owned()).and_then(|s| bind(&s.id, &s.params, &params, &DisplayUnits::default()));
        self.got.lock().expect("lock").push((id.to_owned(), bound));
        Reply::text("ok")
    }
    fn as_any(&self) -> &dyn Any {
        &self.registry
    }
}

/// `commands.list` names every registry command, with its description and parameter schema.
fn assert_every_command_is_listed(c: &mut Client, registry: &Registry) {
    let reply = c.send(&json!({ "id": "list", "command": "commands.list" }));
    assert_eq!((reply["ok"].as_bool(), reply["id"].as_str()), (Some(true), Some("list")), "{reply}");
    let listed = reply["commands"].as_array().expect("commands");
    let ids: Vec<&str> = listed.iter().map(|c| c["id"].as_str().expect("id")).collect();
    let registered: Vec<&str> = registry.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, registered);

    for (entry, spec) in listed.iter().zip(registry.iter()) {
        let id = &spec.id;
        assert_eq!(entry["title"], json!(spec.title), "{id}");
        assert_eq!(entry["description"], json!(spec.description), "{id}");
        assert!(!spec.description.is_empty(), "{id} has no description");
        assert_eq!(entry["aliases"], json!(spec.aliases), "{id}");
        assert_eq!(entry["read_only"], json!(spec.read_only), "{id}");
        let schema = &entry["params_schema"];
        assert_eq!((&schema["type"], &schema["additionalProperties"]), (&json!("object"), &json!(false)), "{id}");
        let properties = schema["properties"].as_object().expect("properties");
        assert_eq!(properties.len(), spec.params.len(), "{id}");
        let required: Vec<&str> = spec.params.iter().filter(|p| p.is_required()).map(|p| p.name.as_str()).collect();
        assert_eq!(schema["required"], json!(required), "{id}");
        for p in &spec.params {
            let property = &properties[&p.name];
            let types = match p.ty {
                ParamType::Text => json!("string"),
                ParamType::Int => json!(["integer", "string"]),
                ParamType::Num | ParamType::Angle | ParamType::Length => json!(["number", "string"]),
                ParamType::Bool => json!(["boolean", "string"]),
                ParamType::TextList | ParamType::NumList | ParamType::PointList => json!(["array", "string"]),
            };
            assert_eq!(property["type"], types, "{id} {}", p.name);
            assert_eq!(property["x-type"], p.ty.name(), "{id} {}", p.name);
            assert!(property["description"].as_str().is_some_and(|d| d.contains(p.doc.as_str()) && !d.is_empty()), "{id} {}", p.name);
            assert_eq!(property.get("default").is_some(), p.default.is_some(), "{id} {}", p.name);
            assert_eq!(property.get("x-choices"), (!p.choices.is_empty()).then(|| json!(p.choices)).as_ref(), "{id} {}", p.name);
        }
    }
}

/// Every ID and alias reaches its own command in the registry: a parameter no command has is
/// refused by that command's schema, before anything runs.
fn assert_every_command_is_reached(c: &mut Client, registry: &Registry) {
    for spec in registry.iter() {
        for name in std::iter::once(&spec.id).chain(&spec.aliases) {
            let reply = c.run(name, json!({ "no_such_parameter": 1 }));
            let expected = format!("{}: unknown parameter 'no_such_parameter'", spec.id);
            assert!(reply["ok"] == false && reply["error"].as_str().is_some_and(|e| e.starts_with(&expected)), "{name}: {reply}");
        }
    }
}

/// Every command, given every parameter in its JSON form, is dispatched with the values the same
/// command has from tl's text.
fn assert_every_parameter_arrives() {
    let spy = Arc::new(Spy { registry: ticad_edit::commands::registry(), got: Mutex::new(Vec::new()) });
    let mut c = Client::connect(start(no_board(spy.clone())));
    for spec in specs(&spy.registry) {
        let mut params = Map::new();
        let mut text = Params::new();
        for p in &spec.params {
            let (j, t) = sample(p.ty);
            params.insert(p.name.clone(), j);
            text = text.text(&p.name, t);
        }
        let expected = bind(&spec.id, &spec.params, &text, &DisplayUnits::default()).unwrap_or_else(|e| panic!("{e}"));
        let reply = c.run(&spec.id, Json::Object(params));
        assert_eq!(reply["ok"], true, "{}: {reply}", spec.id);
        let (id, bound) = spy.got.lock().expect("lock").pop().unwrap_or_else(|| panic!("{} was not dispatched", spec.id));
        assert_eq!((id.as_str(), bound), (spec.id.as_str(), Ok(expected)));
    }
}

/// The board as text, without the random UUIDs of what was added.
fn board_text(h: &EngineHandle) -> String {
    let text = h.query(|e| e.session.as_ref().map(|s| s.to_kicad_string())).flatten().expect("board open");
    let mut parts = text.split("(uuid ");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str("(uuid _");
        out.push_str(part.find(')').map_or("", |end| &part[end..]));
    }
    out
}

fn last_echo(h: &EngineHandle) -> String {
    as_registry(&registry_of(h)).console_echo().entries().pop().expect("echo").long_line
}

/// Board-changing commands, interactive ones with their points and choices as parameters, leave
/// the board the tl line leaves, and are echoed to the console as that command's tl line.
fn assert_changes_match_tl() {
    let (api_dir, tl_dir) = (TempDir::new(), TempDir::new());
    let (api, tl) = (open_board(&api_dir), open_board(&tl_dir));
    let mut c = Client::connect(start(api.clone()));
    let tl_port = start(tl.clone()).to_string();
    let steps: [(&str, Json, &str, bool); 12] = [
        ("route.begin", json!({ "from": "R1.1", "layer": "F.Cu", "width": 0.25 }), "route.begin R1.1 layer=F.Cu width=0.25", false),
        ("route.to", json!({ "x": 9, "y": 13 }), "route.to x=9 y=13", false),
        ("route.to", json!({ "x": 19, "y": 13 }), "route.to x=19 y=13", false),
        ("route.to", json!({ "pad": "R2.1" }), "route.to pad=R2.1", false),
        ("route.commit", json!({}), "route.commit", true),
        ("place.move", json!({ "reference": "R2", "x": 25.5, "y": 20, "rotation": 90 }), "place.move R2 x=25.5 y=20 rotation=90", true),
        ("place.flip", json!({ "ref": "R1", "axis": "left-right" }), "place.flip R1 axis=left-right", true),
        ("edit.move", json!({ "target": "+1,+2", "items": "R1" }), "edit.move +1,+2 items=R1", true),
        ("draw.line", json!({ "layer": "Dwgs.User", "start": "1,1", "end": "10,1", "width": 0.2 }), "draw.line Dwgs.User 1,1 10,1 width=0.2", true),
        ("draw.polygon", json!({ "layer": "Dwgs.User", "points": [[2, 2], [8, 2], [8, 8.5]] }), "draw.polygon Dwgs.User \"2,2 8,2 8,8.5\"", true),
        (
            "zone.add",
            json!({ "net": "N1", "layers": ["B.Cu"], "points": [[1, 1], [39, 1], [39, 29], [1, 29]] }),
            "zone.add net=N1 layers=B.Cu points=\"1,1 39,1 39,29 1,29\"",
            true,
        ),
        ("text.add", json!({ "text": "REV A", "x": 5, "y": 25, "layer": "F.SilkS" }), "text.add \"REV A\" x=5 y=25 layer=F.SilkS", true),
    ];
    for (command, params, line, changes) in steps {
        let before = board_text(&api);
        let reply = c.run(command, params);
        assert_eq!(reply["ok"], true, "{command}: {reply}");
        serve::request(&tl_port, &format!("{line}\n")).expect("tl reply");
        assert_eq!(board_text(&api), board_text(&tl), "after {line}");
        assert_eq!(board_text(&api) != before, changes, "{command} changed the board: {}", !changes);
        let echo = last_echo(&api);
        assert_eq!(echo, last_echo(&tl), "{command}");
        assert!(echo.starts_with(command), "{echo}");
    }
    assert!(board_text(&api).contains("(segment"), "the route was not committed");
}

// req: REQ_UI_229
#[test]
fn req_ui_229_api_client_runs_any_command_by_identifier() {
    let dir = TempDir::new();
    let h = open_board(&dir);
    let before = board_text(&h);
    let mut c = Client::connect(start(h.clone()));
    let dispatcher = registry_of(&h);
    let registry = as_registry(&dispatcher);

    assert_every_command_is_listed(&mut c, registry);
    assert_every_command_is_reached(&mut c, registry);
    assert_eq!(board_text(&h), before);
    assert_every_parameter_arrives();
    assert_changes_match_tl();
}

#[test]
fn a_disabled_command_answers_with_the_registrys_reason() {
    let h = no_board(Arc::new(ticad_edit::commands::registry()));
    let mut c = Client::connect(start(h.clone()));
    let dispatcher = registry_of(&h);
    let disabled: Vec<(String, String)> = h
        .query(move |e| {
            let registry = as_registry(&dispatcher);
            specs(registry)
                .iter()
                .filter(|s| !s.params.iter().any(|p| p.is_required()))
                .filter_map(|s| registry.enabled(&s.id, e).err().map(|why| (s.id.clone(), why)))
                .collect()
        })
        .expect("query");
    assert!(!disabled.is_empty(), "no command is disabled without a board");
    for (id, why) in disabled {
        let reply = c.run(&id, json!({}));
        assert_eq!(reply["error"], format!("{id}: not available: {why}"), "{reply}");
    }
}

#[test]
fn the_apis_own_requests_hide_no_command() {
    let registry = ticad_edit::commands::registry();
    for name in API_REQUESTS {
        assert!(registry.get(name).is_none(), "'{name}' is also a registry command or alias");
    }

    // A plugin's command in a group the API also uses is run by its ID like any other.
    let mut registry = ticad_edit::commands::registry();
    let spec = CommandSpec::new("selection.plugin_count", "Count the selection");
    registry.register(spec, Box::new(|_, _| Reply::text("counted"))).expect("register");
    let mut c = Client::connect(start(no_board(Arc::new(registry))));
    let reply = c.run("selection.plugin_count", json!({}));
    assert_eq!((reply["ok"].as_bool(), reply["text"].as_str()), (Some(true), Some("counted")), "{reply}");
}

#[test]
fn commands_list_takes_no_parameters() {
    let mut c = Client::connect(start(no_board(Arc::new(ticad_edit::commands::registry()))));
    let reply = c.run("commands.list", json!({ "group": "place" }));
    assert!(reply["ok"] == false && reply["error"].as_str().is_some_and(|e| e.contains("unknown parameter 'group'")), "{reply}");
}
