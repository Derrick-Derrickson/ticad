//! Plugins and scripts as commands (ARCH_API_005, REQ_UI_231, REQ_UI_232): `plugin.list`,
//! `plugin.reload`, `script.run FILE`, and the `plugin.` commands that plugins register.
//!
//! A plugin command runs its Python function on a script thread. The engine (on the calling
//! thread) serves the script's requests, so a script never touches the board directly.
//! Reloading rebuilds the registry from the core families and the plugins found now, and installs
//! it as the engine's dispatcher: commands of removed or changed plugins leave with the old one.
//! Each scan has a number, and the functions it loads are kept under it, so a registry built by
//! an earlier scan still runs the code it registered.

use crate::commands::build_registry_with_macro;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Handler, Registry};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_script::generators::PythonGenerator;
use ticad_script::plugin::{self, PluginCommand, PluginInfo, PluginParam};
use ticad_script::{run_serving, Request, ScriptResult};

/// Number of the next scan; numbers are never reused, so no two scans share a function.
static NEXT_SCAN: AtomicU64 = AtomicU64::new(1);

/// The plugin path and the result of the last scan.
pub struct PluginState {
    dirs: Vec<PathBuf>,
    last: Mutex<Vec<PluginInfo>>,
    last_scan: AtomicU64,
}

impl PluginState {
    /// A state that searches exactly `dirs` (plus the project directory, when a board is open).
    pub fn new(dirs: Vec<PathBuf>) -> Arc<PluginState> {
        Arc::new(PluginState {
            dirs,
            last: Mutex::new(Vec::new()),
            last_scan: AtomicU64::new(0),
        })
    }

    /// Name and directory of each plugin the last scan loaded without errors.
    pub fn loaded(&self) -> Vec<(String, PathBuf)> {
        let last = self.last.lock().unwrap();
        last.iter().filter(|p| p.errors.is_empty()).map(|p| (p.name.clone(), p.dir.clone())).collect()
    }

    /// Summary metadata for all Python exporters discovered in the last plugin scan.
    pub fn exporter_infos(&self) -> Vec<ticad_fab::plugin_export::ExporterInfo> {
        let last = self.last.lock().unwrap();
        let mut out = Vec::new();
        for info in last.iter() {
            for exp in &info.exporters {
                out.push(ticad_fab::plugin_export::ExporterInfo {
                    id: exp.id.clone(),
                    kind: ticad_fab::plugin_export::ExporterKind::Python,
                    title: exp.title.clone(),
                    description: exp.description.clone(),
                    extension: exp.extension.clone(),
                });
            }
        }
        out
    }

    /// Fabrication [`Generator`](ticad_fab::framework::Generator) wrappers for all Python
    /// exporters discovered in the last plugin scan.
    pub fn exporter_generators(&self) -> Vec<Arc<dyn ticad_fab::framework::Generator>> {
        let scan = self.last_scan.load(Ordering::Relaxed);
        let last = self.last.lock().unwrap();
        let mut out: Vec<Arc<dyn ticad_fab::framework::Generator>> = Vec::new();
        for info in last.iter() {
            for exp in &info.exporters {
                let plugin_name = info.name.clone();
                let generator = ticad_fab::plugin_export::PythonExporterGenerator::new_with_cancel(
                    exp.id.clone(),
                    exp.title.clone(),
                    exp.description.clone(),
                    exp.extension.clone(),
                    Arc::new(move |id, json_data, default_filename, should_cancel| {
                        ticad_script::plugin::run_exporter_with_cancel(
                            scan,
                            &plugin_name,
                            id,
                            json_data,
                            default_filename,
                            std::time::Duration::from_secs(60),
                            should_cancel,
                        )
                    }),
                );
                out.push(Arc::new(generator));
            }
        }
        out
    }

    /// The plugin path of this user on this platform: the directories in `TICAD_PLUGIN_PATH`
    /// (colon separated on Unix), then `ticad/plugins` in the platform's user data directory and
    /// in its system data directories. A directory that does not exist is skipped by the scan.
    pub fn from_environment() -> Arc<PluginState> {
        let mut dirs: Vec<PathBuf> = std::env::var_os("TICAD_PLUGIN_PATH").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
        dirs.extend(ticad_platform::data_dir().map(|d| d.join("ticad/plugins")));
        dirs.extend(ticad_platform::system_data_dirs().into_iter().map(|d| d.join("ticad/plugins")));
        PluginState::new(dirs)
    }

    /// The directories a scan searches: the plugin path, then `plugins` beside the open board.
    fn search_dirs(&self, project: Option<&Path>) -> Vec<PathBuf> {
        let mut dirs = self.dirs.clone();
        dirs.extend(project.map(|p| p.join("plugins")));
        dirs
    }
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

/// The handler of a plugin command: the function `id` that plugin `plugin` loaded in scan `scan`.
fn plugin_handler(scan: u64, plugin: String, id: String) -> Handler {
    Box::new(move |engine, params: &Params| {
        let kwargs: Vec<(&str, String)> = params.0.iter().map(|(k, v)| (k.as_str(), py_value(v))).collect();
        let source = plugin::call_source(scan, &plugin, &id, &kwargs);
        run_on_engine(engine, &source)
    })
}

/// Registers the plugins found on the plugin path (and in the `plugins` directory of `project`,
/// the directory of the open board) and records the scan. A command that cannot be registered
/// (its ID is a core command's or its shortcut is taken) is left out and reported in its plugin's
/// errors; the rest of the plugin still loads.
pub fn register_plugins(state: &PluginState, reg: &mut Registry, project: Option<&Path>) {
    let generation = NEXT_SCAN.fetch_add(1, Ordering::Relaxed);
    let mut infos = plugin::scan(&state.search_dirs(project), generation);
    for info in &mut infos {
        let PluginInfo { name, dir, commands, generators, errors, .. } = info;
        for c in commands.iter() {
            let taken: BTreeSet<String> = reg.iter().flat_map(|s| s.bindings.clone()).collect();
            let attempt = command_spec(c).and_then(|spec| {
                if let Some(key) = spec.bindings.iter().find(|b| taken.contains(*b)) {
                    return Err(format!("shortcut '{key}' is already bound"));
                }
                reg.register(spec, plugin_handler(generation, name.clone(), c.id.clone()))
            });
            if let Err(e) = attempt {
                errors.push(format!("{}: {e}", c.id));
            }
        }
        for decl in generators.iter() {
            let generator = PythonGenerator::new(generation, name, dir.join(plugin::MAIN_FILE), decl.clone());
            if let Err(e) = reg.generators().register(Arc::new(generator)) {
                errors.push(e);
            }
        }
    }
    state.last_scan.store(generation, Ordering::Relaxed);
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
            let generators = p.generators.iter().map(|g| g.id.as_str());
            p.commands.iter().map(|c| c.id.as_str()).chain(generators).collect::<Vec<_>>().join(", ")
        } else {
            p.errors.join("; ")
        };
        lines.push(format!("{}\t{status}\t{detail}", p.name));
    }
    lines.join("\n")
}

/// Registers `plugin.list`, `plugin.reload` and `script.run`.
pub fn register(r: &mut Registry, state: Arc<PluginState>) -> Result<(), String> {
    let mut list = CommandSpec::new("plugin.list", "List Plugins");
    list.description = "List the plugins found on the plugin path with their status and commands.".into();
    list.keywords = vec!["plugin".into(), "list".into(), "extension".into()];
    list.menu = Some("Tools/Plugins/List plugins".into());
    list.example = Some("plugin.list".into());
    list.read_only = true;
    let list_state = state.clone();
    r.register(list, Box::new(move |_, _| Reply::text(list_text(&list_state))))?;

    let mut reload = CommandSpec::new("plugin.reload", "Reload Plugins");
    reload.description = "Reload the plugins without restarting: new plugins load, changed ones are read again and removed ones leave.".into();
    reload.keywords = vec!["plugin".into(), "reload".into(), "refresh".into()];
    reload.menu = Some("Tools/Plugins/Reload plugins".into());
    reload.example = Some("plugin.reload".into());
    reload.read_only = true;
    let reload_state = state.clone();
    let macro_handle = r.macro_rec();
    let help_handle = r.help();
    let bug_report_handle = r.bug_report();
    let user_libraries = r.user_libraries();
    r.register(
        reload,
        Box::new(move |engine, _| {
            let project = engine.board_path().and_then(|p| p.parent().map(Path::to_path_buf));
            let reg = build_registry_with_macro(
                &reload_state,
                project.as_deref(),
                Some(macro_handle.clone()),
                Some(bug_report_handle.clone()),
            );
            reg.help().adopt(&help_handle);
            if let Some(file) = user_libraries.path() {
                reg.user_libraries().attach(file);
            }
            let commands = reg.iter().filter(|s| s.id.starts_with("plugin.")).count();
            engine.set_dispatch(Arc::new(reg));
            Reply::text(format!("plugins reloaded; {commands} plugin command(s) registered\n{}", list_text(&reload_state)))
        }),
    )?;

    let mut run = CommandSpec::new("script.run", "Run Script File");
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
