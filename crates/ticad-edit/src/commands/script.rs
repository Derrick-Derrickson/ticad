//! Plugins and scripts as commands (ARCH_API_005, REQ_UI_231, REQ_UI_232): `plugin.list`,
//! `plugin.reload`, `script.run FILE`, and the `plugin.` commands that plugins register.
//!
//! A plugin command runs its Python function on a script thread. The engine (on the calling
//! thread) serves the script's requests, so a script never touches the board directly.
//! Reloading rebuilds the registry from the core families and the plugins found now, and installs
//! it as the engine's dispatcher: commands of removed or changed plugins leave with the old one.

use crate::commands::registry_with;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Handler, Registry};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_script::plugin::{self, PluginCommand, PluginInfo, PluginParam};
use ticad_script::{run_serving, Request, ScriptResult};

/// The plugin path and the result of the last scan.
pub struct PluginState {
    dirs: Vec<PathBuf>,
    last: Mutex<Vec<PluginInfo>>,
}

impl PluginState {
    pub fn new(dirs: Vec<PathBuf>) -> Arc<PluginState> {
        Arc::new(PluginState { dirs, last: Mutex::new(Vec::new()) })
    }

    /// The directories in `TICAD_PLUGIN_PATH` (colon separated), then the user's plugin directory.
    pub fn from_environment() -> Arc<PluginState> {
        let mut dirs: Vec<PathBuf> = std::env::var_os("TICAD_PLUGIN_PATH").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
        if let Some(d) = user_plugin_dir() {
            dirs.push(d);
        }
        PluginState::new(dirs)
    }
}

fn user_plugin_dir() -> Option<PathBuf> {
    let data = match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".local/share"),
    };
    Some(data.join("ticad/plugins"))
}

fn param_type(kind: &str) -> Result<ParamType, String> {
    Ok(match kind {
        "text" => ParamType::Text,
        "int" => ParamType::Int,
        "num" => ParamType::Num,
        "bool" => ParamType::Bool,
        "length" => ParamType::Length,
        "angle" => ParamType::Angle,
        other => return Err(format!("unknown parameter type '{other}'")),
    })
}

/// A declared default as a typed value. Lengths are given in millimetres and stored as nanometres.
fn default_value(ty: ParamType, v: &serde_json::Value) -> Result<Value, String> {
    let bad = || format!("default {v} does not fit the parameter type {}", ty.name());
    Ok(match ty {
        ParamType::Text => Value::Text(v.as_str().ok_or_else(bad)?.to_owned()),
        ParamType::Int => Value::Int(v.as_i64().ok_or_else(bad)?),
        ParamType::Num => Value::Num(v.as_f64().ok_or_else(bad)?),
        ParamType::Bool => Value::Bool(v.as_bool().ok_or_else(bad)?),
        ParamType::Length => Value::Length((v.as_f64().ok_or_else(bad)? * 1e6).round() as i64),
        ParamType::Angle => Value::Angle(v.as_f64().ok_or_else(bad)?),
        _ => return Err(format!("parameter type {} cannot be declared by a plugin", ty.name())),
    })
}

fn param_spec(p: &PluginParam) -> Result<ParamSpec, String> {
    let ty = param_type(&p.kind)?;
    let spec = match (p.required, &p.default) {
        (true, _) => ParamSpec::required(&p.name, ty),
        (false, Some(d)) => ParamSpec::optional(&p.name, ty, default_value(ty, d)?),
        (false, None) => ParamSpec::optional_keep(&p.name, ty),
    };
    Ok(match ty {
        ParamType::Length => spec.unit("mm"),
        ParamType::Angle => spec.unit("deg"),
        _ => spec,
    })
}

fn command_spec(c: &PluginCommand) -> Result<CommandSpec, String> {
    let mut s = CommandSpec::new(&c.id, &c.title);
    s.description = if c.description.trim().is_empty() { format!("{} (plugin command).", c.title) } else { c.description.clone() };
    s.keywords = vec!["plugin".into()];
    s.menu = c.menu.clone();
    s.toolbar = c.toolbar.clone();
    s.icon = c.icon.clone();
    s.bindings = c.shortcut.iter().cloned().collect();
    s.params = c.params.iter().map(param_spec).collect::<Result<_, _>>()?;
    Ok(s)
}

/// A Python literal for one parameter value. Lengths reach the function in nanometres.
fn py_value(v: &Value) -> String {
    match v {
        Value::Text(s) => plugin::py_str(s),
        Value::Int(i) | Value::Length(i) => i.to_string(),
        Value::Num(f) | Value::Angle(f) => plugin::py_float(*f),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
    }
}

/// Runs a script with the engine serving its requests; the reply is its output or its error.
fn run_on_engine(engine: &mut Engine, source: &str) -> Reply {
    let result: ScriptResult = run_serving(source, |req| serve(engine, req));
    match result.error {
        Some(e) => Reply::error(e.trim_end()),
        None => Reply::text(result.output.trim_end_matches('\n')),
    }
}

fn serve(engine: &mut Engine, req: Request) {
    match req {
        Request::Invoke { id, params, reply } => {
            let _ = reply.send(engine.invoke(&id, params));
        }
        Request::Tl { reply, .. } => {
            let _ = reply.send(Reply::error("ticad.tl is not available to plugin commands yet"));
        }
        Request::Board { reply } => {
            let _ = reply.send(engine.board().map(|b| Arc::new(b.clone())).map_err(|e| e.0));
        }
    }
}

fn plugin_handler(id: String) -> Handler {
    Box::new(move |engine, params: &Params| {
        let kwargs: Vec<(&str, String)> = params.0.iter().map(|(k, v)| (k.as_str(), py_value(v))).collect();
        let source = plugin::call_source(&id, &kwargs);
        run_on_engine(engine, &source)
    })
}

/// Registers the plugins found on the plugin path and records the scan. A command that cannot
/// be registered (its ID is a core command's or its shortcut is taken) is left out and reported
/// in its plugin's errors; the rest of the plugin still loads.
pub fn register_plugins(state: &PluginState, reg: &mut Registry) {
    let mut infos = plugin::scan(&state.dirs);
    for info in &mut infos {
        let PluginInfo { commands, errors, .. } = info;
        for c in commands.iter() {
            let taken: BTreeSet<String> = reg.iter().flat_map(|s| s.bindings.clone()).collect();
            let attempt = command_spec(c).and_then(|spec| {
                if let Some(key) = spec.bindings.iter().find(|b| taken.contains(*b)) {
                    return Err(format!("shortcut '{key}' is already bound"));
                }
                reg.register(spec, plugin_handler(c.id.clone()))
            });
            if let Err(e) = attempt {
                errors.push(format!("{}: {e}", c.id));
            }
        }
    }
    *state.last.lock().unwrap() = infos;
}

/// The plugin listing, one plugin per line: name, status and what it registered or why it failed.
fn list_text(state: &PluginState) -> String {
    let last = state.last.lock().unwrap();
    if last.is_empty() {
        return "no plugins found on the plugin path".into();
    }
    let mut lines = Vec::new();
    for p in last.iter() {
        let status = if p.errors.is_empty() { "loaded" } else { "failed" };
        let detail = if p.errors.is_empty() {
            p.commands.iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join(", ")
        } else {
            p.errors.join("; ")
        };
        lines.push(format!("{}\t{status}\t{detail}", p.name));
    }
    lines.join("\n")
}

/// Registers `plugin.list`, `plugin.reload` and `script.run`.
pub fn register(r: &mut Registry, state: Arc<PluginState>) -> Result<(), String> {
    let mut list = CommandSpec::new("plugin.list", "List plugins");
    list.description = "List the plugins found on the plugin path with their status and commands.".into();
    list.keywords = vec!["plugin".into(), "list".into(), "extension".into()];
    list.menu = Some("Tools/Plugins/List plugins".into());
    list.example = Some("plugin.list".into());
    list.read_only = true;
    let list_state = state.clone();
    r.register(list, Box::new(move |_, _| Reply::text(list_text(&list_state))))?;

    let mut reload = CommandSpec::new("plugin.reload", "Reload plugins");
    reload.description = "Reload the plugins without restarting: new plugins load, changed ones are read again and removed ones leave.".into();
    reload.keywords = vec!["plugin".into(), "reload".into(), "refresh".into()];
    reload.menu = Some("Tools/Plugins/Reload plugins".into());
    reload.example = Some("plugin.reload".into());
    reload.read_only = true;
    let reload_state = state.clone();
    r.register(
        reload,
        Box::new(move |engine, _| {
            let reg = registry_with(reload_state.clone());
            let commands = reg.iter().filter(|s| s.id.starts_with("plugin.")).count();
            engine.set_dispatch(Arc::new(reg));
            Reply::text(format!("plugins reloaded; {commands} plugin command(s) registered\n{}", list_text(&reload_state)))
        }),
    )?;

    let mut run = CommandSpec::new("script.run", "Run script file");
    run.description = "Run a Python script file against the open board; its printed output is the reply.".into();
    run.keywords = vec!["script".into(), "python".into(), "run".into()];
    run.menu = Some("Tools/Run script".into());
    run.example = Some("script.run FILE=edits.py".into());
    run.params = vec![ParamSpec::required("FILE", ParamType::Text)];
    r.register(
        run,
        Box::new(|engine, p| {
            let file = p.str("FILE").unwrap_or_default();
            match std::fs::read_to_string(file) {
                Ok(source) => run_on_engine(engine, &source),
                Err(e) => Reply::error(format!("script.run: cannot read '{file}': {e}")),
            }
        }),
    )
}
