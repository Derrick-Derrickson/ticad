#![cfg(feature = "python")]
//! Plugin commands and reload (ARCH_API_005): a plugin registers commands with their metadata,
//! and the plugin list reloads without a restart. Each test works in its own temporary plugin
//! path, removed when the test ends.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use ticad_edit::commands::registry_with;
use ticad_edit::commands::script::PluginState;
use ticad_edit::{MenuModel, Registry, ToolbarModel};
use ticad_engine::command::Params;
use ticad_engine::Engine;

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
    e.invoke("plugin.reload", Params::new());
    assert_eq!(title_of(&e, "plugin.first").as_deref(), Some("First"));
    assert!(list(&mut e).starts_with("alpha\tloaded\tplugin.first"));

    // Change it, then reload: the new title is in place and the old one is gone.
    s.write("alpha", &titled("first", "First again"));
    e.invoke("plugin.reload", Params::new());
    assert_eq!(title_of(&e, "plugin.first").as_deref(), Some("First again"));

    // Add a second plugin.
    s.write("beta", &titled("third", "Third"));
    e.invoke("plugin.reload", Params::new());
    assert!(title_of(&e, "plugin.first").is_some());
    assert_eq!(title_of(&e, "plugin.third").as_deref(), Some("Third"));

    // Remove the first plugin's directory: its command leaves with it.
    s.remove("alpha");
    e.invoke("plugin.reload", Params::new());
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
