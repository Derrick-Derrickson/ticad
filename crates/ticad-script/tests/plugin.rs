#![cfg(feature = "python")]
//! Plugin commands and reload (ARCH_API_005): a plugin registers commands with their metadata,
//! and the plugin list reloads without a restart. Each test works in its own temporary plugin
//! path, removed when the test ends. Boards are opened as copies of a corpus board, never in place.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_edit::commands::registry_with;
use ticad_edit::commands::script::PluginState;
use ticad_edit::{MenuModel, Registry, ToolbarModel};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_mcp::TicadServer;

/// A plugin path under the temp directory, deleted on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_plugin_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("plugins")).expect("create plugin path");
        Scratch(d)
    }

    fn plugins(&self) -> PathBuf {
        self.0.join("plugins")
    }

    fn write(&self, name: &str, source: &str) {
        let dir = self.plugins().join(name);
        fs::create_dir_all(&dir).expect("create plugin directory");
        fs::write(dir.join("plugin.py"), source).expect("write plugin.py");
    }

    fn remove(&self, name: &str) {
        fs::remove_dir_all(self.plugins().join(name)).expect("remove plugin directory");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A copy of the corpus board `pic_programmer` (with the files beside it) in `<scratch>/project`,
/// so that commands may save it. Returns the path of the board file.
fn project_copy(s: &Scratch) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("corpus/boards/pic_programmer")).find(|p| p.is_dir()).expect("corpus board not found");
    let dir = s.0.join("project");
    fs::create_dir_all(&dir).expect("create project copy");
    for entry in fs::read_dir(&src).expect("read corpus board") {
        let entry = entry.expect("corpus entry");
        if entry.file_type().expect("file type").is_file() {
            fs::copy(entry.path(), dir.join(entry.file_name())).expect("copy corpus file");
        }
    }
    dir.join("pic_programmer.kicad_pcb")
}

const HELLO: &str = r#"import ticad

@ticad.command("hello", "Say hello", "Say hello to a name.", icon="star", shortcut="Ctrl+Shift+H",
               toolbar="plugins", menu="Tools/Hello", params=[{"name": "who", "type": "text", "default": "world"}])
def hello(who):
    return "hello " + who
"#;

/// A plugin with one command whose ID and title are given.
fn titled(id: &str, title: &str) -> String {
    format!("import ticad\n\n@ticad.command(\"{id}\", \"{title}\", \"A test command.\")\ndef run():\n    return \"{title}\"\n")
}

fn engine_with(plugins: &Scratch) -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry_with(PluginState::new(vec![plugins.plugins()]))));
    e
}

fn title_of(e: &Engine, id: &str) -> Option<String> {
    let d = e.dispatcher().expect("dispatcher");
    let reg = d.as_any().downcast_ref::<Registry>().expect("registry");
    reg.get(id).map(|s| s.title.clone())
}

fn list(e: &mut Engine) -> String {
    let r = e.invoke("plugin.list", Params::new());
    assert!(!r.is_error, "plugin.list failed: {}", r.text);
    r.text
}

/// Runs `plugin.reload` and checks that it succeeded.
fn reload(e: &mut Engine) {
    let r = e.invoke("plugin.reload", Params::new());
    assert!(!r.is_error, "plugin.reload failed: {}", r.text);
}

// req: REQ_UI_231
#[test]
fn req_ui_231_plugin_registers_command_with_name_icon_hotkey_toolbar_menu() {
    let s = Scratch::new("ui231");
    s.write("hello", HELLO);
    let reg = registry_with(PluginState::new(vec![s.plugins()]));
    let spec = reg.get("plugin.hello").expect("plugin command registered");
    assert_eq!(spec.title, "Say hello");
    assert_eq!(spec.icon.as_deref(), Some("star"));
    assert_eq!(spec.bindings, vec!["Ctrl+Shift+H".to_string()]);
    assert_eq!(spec.toolbar.as_deref(), Some("plugins"));
    assert_eq!(spec.menu.as_deref(), Some("Tools/Hello"));
    assert!(MenuModel::new(&reg).commands().contains(&"plugin.hello".to_string()));
    assert!(ToolbarModel::new(&reg).commands().contains(&"plugin.hello".to_string()));
    assert_eq!(ticad_mcp::generated::tool_name(reg.get("plugin.hello").unwrap()), "plugin_hello");
    let tools = ticad_mcp::generated::tools(&reg);
    assert!(tools.iter().any(|t| t.name.as_ref() == "plugin_hello"), "MCP lists the plugin command");

    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    let r = e.invoke("plugin.hello", Params::new().text("who", "ticad"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.text, "hello ticad");
    let line = ticad_dsl::exec_line(&mut e, "plugin.hello who=tl").expect("a line");
    assert_eq!(line.reply.text, "hello tl");
}

// req: REQ_UI_231
#[test]
fn req_ui_231_plugin_cannot_take_a_core_command_id_silently() {
    let s = Scratch::new("ui231_clash");
    // `list` becomes `plugin.list`, which the core registry already has.
    s.write("clash", &titled("list", "Clash"));
    let mut e = engine_with(&s);
    let text = list(&mut e);
    assert!(text.starts_with("clash\tfailed\t"), "listed with its error: {text}");
    assert!(text.contains("plugin.list"), "the error names the ID: {text}");
    let d = e.dispatcher().expect("dispatcher");
    let reg = d.as_any().downcast_ref::<Registry>().expect("registry");
    assert_eq!(reg.get("plugin.list").unwrap().title, "List plugins", "the core command is kept");
}

// req: REQ_UI_232
#[test]
fn req_ui_232_plugin_list_reloads_without_restart() {
    let s = Scratch::new("ui232");
    let mut e = engine_with(&s);
    assert_eq!(list(&mut e), "no plugins found on the plugin path");

    // Add a plugin, then reload.
    s.write("alpha", &titled("first", "First"));
    reload(&mut e);
    assert_eq!(title_of(&e, "plugin.first").as_deref(), Some("First"));
    assert!(list(&mut e).starts_with("alpha\tloaded\tplugin.first"));

    // Change it, then reload: the new title is in place and the old one is gone.
    s.write("alpha", &titled("first", "First again"));
    reload(&mut e);
    assert_eq!(title_of(&e, "plugin.first").as_deref(), Some("First again"));

    // Add a second plugin.
    s.write("beta", &titled("third", "Third"));
    reload(&mut e);
    assert!(title_of(&e, "plugin.first").is_some());
    assert_eq!(title_of(&e, "plugin.third").as_deref(), Some("Third"));

    // Remove the first plugin's directory: its command leaves with it.
    s.remove("alpha");
    reload(&mut e);
    assert_eq!(title_of(&e, "plugin.first"), None);
    assert_eq!(title_of(&e, "plugin.third").as_deref(), Some("Third"));
    assert!(!list(&mut e).contains("alpha"));
}

// req: REQ_UI_232
#[test]
fn req_ui_232_plugin_that_fails_to_load_is_listed_with_its_error() {
    let s = Scratch::new("ui232_broken");
    s.write("broken", "import ticad\nraise RuntimeError(\"boom while loading\")\n");
    let mut e = engine_with(&s);
    let text = list(&mut e);
    assert!(text.starts_with("broken\tfailed\t"), "{text}");
    assert!(text.contains("boom while loading"), "{text}");
    assert_eq!(title_of(&e, "plugin.broken"), None);
}

/// A plugin with one command `answer` that returns `value`.
fn answer(value: &str) -> String {
    format!("import ticad\n\n@ticad.command(\"answer\", \"Answer\", \"Returns a value.\")\ndef answer():\n    return \"{value}\"\n")
}

// req: REQ_UI_231
#[test]
fn req_ui_231_plugin_cannot_take_a_core_shortcut_silently() {
    let s = Scratch::new("ui231_key");
    s.write("steal", "import ticad\n\n@ticad.command(\"steal\", \"Steal undo\", \"Takes the undo key.\", shortcut=\"Ctrl+Z\")\ndef steal():\n    return \"stolen\"\n");
    let mut e = engine_with(&s);
    let text = list(&mut e);
    assert!(text.starts_with("steal\tfailed\t"), "listed with its error: {text}");
    assert!(text.contains("Ctrl+Z"), "the error names the shortcut: {text}");
    let d = e.dispatcher().expect("dispatcher");
    let reg = d.as_any().downcast_ref::<Registry>().expect("registry");
    assert!(reg.get("plugin.steal").is_none(), "the plugin command is not registered");
    let bound: Vec<String> = reg.iter().filter(|spec| spec.bindings.iter().any(|b| b == "Ctrl+Z")).map(|spec| spec.id.clone()).collect();
    assert_eq!(bound, vec!["edit.undo".to_string()], "the core binding is unchanged");
}

// req: REQ_UI_231
#[test]
fn req_ui_231_plugin_command_makes_one_undo_step() {
    let s = Scratch::new("ui231_undo");
    s.write(
        "edits",
        "import ticad\n\n@ticad.command(\"twice\", \"Two edits\", \"Makes two edits.\")\ndef twice():\n    ticad.invoke(\"silk.refs_auto\", hide=True)\n    ticad.invoke(\"silk.refs_auto\", hide=False)\n    return \"done\"\n\n\
@ticad.command(\"partial\", \"Edit then fail\", \"Makes an edit, then raises.\")\ndef partial():\n    ticad.invoke(\"silk.refs_auto\", hide=True)\n    raise RuntimeError(\"stopped after one edit\")\n",
    );
    let board = project_copy(&s);
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry_with(PluginState::new(vec![s.plugins()]))));
    e.open(&board).expect("open the board copy");
    let before = e.s().unwrap().to_kicad_string();
    let steps = e.s().unwrap().history().len();

    let r = e.invoke("plugin.twice", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().history().len(), steps + 1, "the command is one history entry");
    let after = e.s().unwrap().to_kicad_string();
    assert_ne!(after, before, "both edits applied");
    e.undo().expect("undo");
    assert_eq!(e.s().unwrap().to_kicad_string(), before, "one undo reverts both edits");
    assert_eq!(e.s().unwrap().history().len(), steps, "and no entry is left after it");

    // A command that fails after its first edit leaves no part of it on the board.
    let r = e.invoke("plugin.partial", Params::new());
    assert!(r.is_error, "the command reports its error");
    assert_eq!(e.s().unwrap().to_kicad_string(), before, "the failed command leaves the board as it was");
    assert_eq!(e.s().unwrap().history().len(), steps, "and adds no history entry");
}

// req: REQ_UI_232
#[test]
fn req_ui_232_plugin_directory_beside_the_open_board_is_searched() {
    let s = Scratch::new("ui232_project");
    let board = project_copy(&s);
    let plugin_dir = board.parent().expect("board directory").join("plugins").join("local");
    fs::create_dir_all(&plugin_dir).expect("create project plugin");
    fs::write(plugin_dir.join("plugin.py"), titled("local", "Local")).expect("write plugin.py");
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(registry_with(PluginState::new(Vec::new()))));
    e.open(&board).expect("open the board copy");
    assert_eq!(list(&mut e), "no plugins found on the plugin path", "not searched before a reload");
    reload(&mut e);
    assert_eq!(title_of(&e, "plugin.local").as_deref(), Some("Local"));
    assert!(list(&mut e).starts_with("local\tloaded\tplugin.local"));
}

// req: REQ_UI_232
#[test]
fn req_ui_232_registry_keeps_the_functions_of_its_own_scan() {
    let s = Scratch::new("ui232_scan");
    s.write("alpha", &answer("one"));
    let old = registry_with(PluginState::new(vec![s.plugins()]));
    s.write("alpha", &answer("two"));
    let new = registry_with(PluginState::new(vec![s.plugins()]));
    let call = |reg: Registry| {
        let mut e = Engine::new();
        e.set_dispatch(Arc::new(reg));
        e.invoke("plugin.answer", Params::new())
    };
    let first = call(old);
    assert!(!first.is_error, "{}", first.text);
    assert_eq!(first.text, "one", "the earlier registry runs the function its scan loaded");
    let second = call(new);
    assert_eq!(second.text, "two", "the later registry runs the new function");
}

// req: REQ_UI_232
#[test]
fn req_ui_232_mcp_tools_follow_a_reload() {
    let s = Scratch::new("ui232_mcp");
    s.write("alpha", &titled("first", "First"));
    let handle = ticad_mcp::spawn_engine(engine_with(&s));
    let server = TicadServer::shared(handle.clone());
    let names = |srv: &TicadServer| srv.tool_list().iter().map(|t| t.name.to_string()).collect::<Vec<_>>();
    assert!(names(&server).contains(&"plugin_first".to_string()), "the tool is listed at first");

    s.remove("alpha");
    s.write("beta", &titled("second", "Second"));
    let r = handle.invoke_wait("plugin.reload", Params::new());
    assert!(!r.is_error, "plugin.reload failed: {}", r.text);
    let tools = names(&server);
    assert!(!tools.contains(&"plugin_first".to_string()), "a removed plugin's tool leaves: {tools:?}");
    assert!(tools.contains(&"plugin_second".to_string()), "a new plugin's tool appears: {tools:?}");
}

// req: REQ_UI_232
#[test]
fn req_ui_232_default_registry_reads_no_plugin_directories() {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
    assert_eq!(list(&mut e), "no plugins found on the plugin path");
}
