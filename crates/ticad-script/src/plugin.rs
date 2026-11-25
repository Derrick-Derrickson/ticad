//! Plugins (ARCH_API_005): a plugin is a directory on the plugin path holding `plugin.py`. Loading
//! it runs the file once; each `@ticad.command(...)` decorator records a command's metadata and
//! keeps the Python function in the interpreter under its scan, plugin and ID, so that a later
//! call reaches the function its own scan loaded, whatever a later scan loaded since.
//!
//! [`run_serving`] runs a script (a plugin command or a `script.run` file) and hands every request
//! the script makes of the board to the calling thread, which is the only thread that may touch
//! the engine. The script thread never waits on the engine except through that channel.

use crate::{Host, ScriptResult, Scripts};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Params;
use ticad_engine::Reply;
use ticad_model::board::Board;

/// The file that makes a directory a plugin.
pub const MAIN_FILE: &str = "plugin.py";

/// Python run in the `ticad` module: the decorator, the function table and the loader.
pub(crate) const PY_SOURCE: &str = r#"
import json

_plugin_funcs = {}
_pending = []
_scan = 0
_plugin = ""
_PARAM_TYPES = ("text", "int", "num", "bool", "length", "angle")

def command(id, title, description="", icon=None, shortcut=None, toolbar=None, menu=None, params=()):
    full = id if id.startswith("plugin.") else "plugin." + id
    specs = []
    for p in params:
        kind = p.get("type", "text")
        if kind not in _PARAM_TYPES:
            raise ValueError("parameter %r of %s has unknown type %r" % (p.get("name"), full, kind))
        specs.append({"name": p["name"], "type": kind, "required": "default" not in p, "default": p.get("default")})
    def deco(fn):
        _pending.append({"id": full, "title": title, "description": description, "icon": icon,
                         "shortcut": shortcut, "toolbar": toolbar, "menu": menu, "params": specs})
        _plugin_funcs[(_scan, _plugin, full)] = fn
        return fn
    return deco

def _load_plugin(path, name, scan):
    global _pending, _scan, _plugin
    _pending = []
    _scan = scan
    _plugin = name
    with open(path, encoding="utf-8") as f:
        source = f.read()
    exec(compile(source, path, "exec"), {"__name__": name, "__file__": path})
    return json.dumps(_pending)

def _call_plugin(key, kwargs):
    result = _plugin_funcs[key](**kwargs)
    return "" if result is None else str(result)
"#;

/// A Python string literal.
pub fn py_str(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (0x7f..0xa0).contains(&(c as u32)) => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// A Python float literal (`nan` and infinities are spelt through `float`).
pub fn py_float(f: f64) -> String {
    if f.is_finite() { format!("{f:?}") } else { format!("float({})", py_str(&f.to_string())) }
}

/// One parameter of a plugin command, as declared by its decorator.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginParam {
    pub name: String,
    /// `text`, `int`, `num`, `bool`, `length` (millimetres in the declaration, nanometres in calls) or `angle`.
    pub kind: String,
    pub required: bool,
    pub default: Option<Json>,
}

/// A command a plugin registers.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginCommand {
    /// The full ID, always `plugin.<action>`.
    pub id: String,
    pub title: String,
    pub description: String,
    pub icon: Option<String>,
    pub shortcut: Option<String>,
    pub toolbar: Option<String>,
    pub menu: Option<String>,
    pub params: Vec<PluginParam>,
}

/// The outcome of loading one plugin directory. `errors` holds the reason it failed, or a
/// command that was refused by the registry.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub name: String,
    pub dir: PathBuf,
    pub commands: Vec<PluginCommand>,
    pub errors: Vec<String>,
}

/// Finds the plugins in `dirs` (each sub-directory holding `plugin.py`) and loads them, sorted
/// by name. A name seen twice is kept once and the second copy reported. `scan` is the number of
/// this scan: the functions it loads are kept under it (see [`call_source`]).
pub fn scan(dirs: &[PathBuf], generation: u64) -> Vec<PluginInfo> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for d in dirs {
        let Ok(entries) = fs::read_dir(d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.join(MAIN_FILE).is_file() {
                found.push((e.file_name().to_string_lossy().into_owned(), p));
            }
        }
    }
    found.sort();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (name, dir) in found {
        if seen.insert(name.clone()) {
            out.push(load(&name, &dir, generation));
        } else {
            let errors = vec![format!("another plugin named '{name}' is earlier on the plugin path")];
            out.push(PluginInfo { name, dir, commands: vec![], errors });
        }
    }
    out
}

/// Loads one plugin directory: runs its `plugin.py` and reads the commands it declares. The
/// functions it registers are kept under the scan number `scan`.
pub fn load(name: &str, dir: &Path, scan: u64) -> PluginInfo {
    // The decorators record into one list in the shared interpreter, so loads take turns.
    static LOADING: Mutex<()> = Mutex::new(());
    let main = dir.join(MAIN_FILE);
    let source = format!("import ticad\nprint(ticad._load_plugin({}, {}, {scan}))\n", py_str(&main.to_string_lossy()), py_str(name));
    let guard = LOADING.lock().unwrap_or_else(|p| p.into_inner());
    let result = Scripts::new(Arc::new(NoHost)).run(&source).wait();
    drop(guard);
    let fail = |msg: String| PluginInfo { name: name.to_owned(), dir: dir.to_owned(), commands: vec![], errors: vec![msg] };
    if let Some(err) = result.error {
        return fail(err.trim_end().to_owned());
    }
    // The plugin may print while it loads; the declarations are the last line.
    let Some(last) = result.output.lines().rev().find(|l| !l.trim().is_empty()) else {
        return fail("the plugin printed no declarations".into());
    };
    match parse_declarations(last) {
        Ok(commands) => PluginInfo { name: name.to_owned(), dir: dir.to_owned(), commands, errors: vec![] },
        Err(e) => fail(e),
    }
}

fn parse_declarations(text: &str) -> Result<Vec<PluginCommand>, String> {
    let v: Json = serde_json::from_str(text).map_err(|e| format!("bad plugin declarations: {e}"))?;
    let items = v.as_array().ok_or("bad plugin declarations: not a list")?;
    items.iter().map(parse_command).collect()
}

fn text_field(v: &Json, key: &str) -> Option<String> {
    v.get(key).and_then(Json::as_str).map(str::to_owned)
}

fn parse_command(v: &Json) -> Result<PluginCommand, String> {
    let id = text_field(v, "id").ok_or("command without an ID")?;
    let title = text_field(v, "title").unwrap_or_else(|| id.clone());
    let params = v.get("params").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default();
    let params = params
        .iter()
        .map(|p| {
            Ok(PluginParam {
                name: text_field(p, "name").ok_or_else(|| format!("{id}: parameter without a name"))?,
                kind: text_field(p, "type").unwrap_or_else(|| "text".into()),
                required: p.get("required").and_then(Json::as_bool).unwrap_or(true),
                default: p.get("default").filter(|d| !d.is_null()).cloned(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(PluginCommand {
        id,
        title,
        description: text_field(v, "description").unwrap_or_default(),
        icon: text_field(v, "icon"),
        shortcut: text_field(v, "shortcut"),
        toolbar: text_field(v, "toolbar"),
        menu: text_field(v, "menu"),
        params,
    })
}

/// The script that calls a plugin command: the function of plugin `plugin` as loaded by scan
/// `scan`, with ID `id`. `kwargs` are (name, Python literal) pairs.
pub fn call_source(scan: u64, plugin: &str, id: &str, kwargs: &[(&str, String)]) -> String {
    let items: Vec<String> = kwargs.iter().map(|(k, v)| format!("{}: {v}", py_str(k))).collect();
    let key = format!("({scan}, {}, {})", py_str(plugin), py_str(id));
    format!("import ticad\nprint(ticad._call_plugin({key}, {{{}}}))\n", items.join(", "))
}

/// A request a script makes of the host, to be answered on the calling thread.
pub enum Request {
    Invoke { id: String, params: Params, reply: Sender<Reply> },
    Tl { line: String, reply: Sender<Reply> },
    Board { reply: Sender<Result<Arc<Board>, String>> },
}

/// The host a served script talks to: each call is sent to the serving loop and waits for it.
struct ChannelHost {
    tx: Mutex<Sender<Request>>,
}

fn stopped() -> Reply {
    Reply::error("the front end stopped serving this script")
}

impl ChannelHost {
    fn send(&self, r: Request) -> bool {
        self.tx.lock().unwrap().send(r).is_ok()
    }
}

impl Host for ChannelHost {
    fn invoke(&self, id: &str, params: Params) -> Reply {
        let (reply, rx) = mpsc::channel();
        if !self.send(Request::Invoke { id: id.to_owned(), params, reply }) {
            return stopped();
        }
        rx.recv().unwrap_or_else(|_| stopped())
    }
    fn tl(&self, line: &str) -> Reply {
        let (reply, rx) = mpsc::channel();
        if !self.send(Request::Tl { line: line.to_owned(), reply }) {
            return stopped();
        }
        rx.recv().unwrap_or_else(|_| stopped())
    }
    fn board(&self) -> Result<Arc<Board>, String> {
        let (reply, rx) = mpsc::channel();
        if !self.send(Request::Board { reply }) {
            return Err("the front end stopped serving this script".into());
        }
        rx.recv().unwrap_or_else(|_| Err("the front end stopped serving this script".into()))
    }
}

/// Runs `source` on a script thread and calls `serve` on the calling thread for each request
/// until the script ends. The script's own output and error come back as the result.
pub fn run_serving(source: &str, mut serve: impl FnMut(Request)) -> ScriptResult {
    let (tx, rx) = mpsc::channel();
    let handle = Scripts::new(Arc::new(ChannelHost { tx: Mutex::new(tx) })).run(source);
    // The loop ends when the script thread drops its host, and with it the last sender.
    for req in rx {
        serve(req);
    }
    handle.wait()
}

/// A host for loading: it has no board and refuses every request.
struct NoHost;

impl Host for NoHost {
    fn invoke(&self, _: &str, _: Params) -> Reply {
        Reply::error("plugins are loaded without a board")
    }
    fn tl(&self, _: &str) -> Reply {
        Reply::error("plugins are loaded without a board")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn py_str_escapes_quotes_backslashes_and_controls() {
        assert_eq!(py_str("a'b\\c\n\u{1}"), "'a\\'b\\\\c\\n\\x01'");
    }

    #[test]
    fn parse_command_defaults_title_and_type() {
        let v: Json = serde_json::json!({"id": "plugin.x", "params": [{"name": "n", "default": 2}]});
        let c = parse_command(&v).unwrap();
        assert_eq!(c.title, "plugin.x");
        assert_eq!(c.params[0].kind, "text");
        assert!(c.params[0].required);
    }
}
