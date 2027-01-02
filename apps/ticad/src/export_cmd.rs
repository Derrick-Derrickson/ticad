//! Headless `ticad export` and `ticad job` subcommands (T4.143, REQ_OUT_154, REQ_OUT_155,
//! ARCH_API_007, ARCH_OUT_009).
//!
//! `export` runs one generator of the output registry, so its options are that generator's
//! settings schema and a generator added to the registry is a subcommand here. `job` runs
//! `job.run` on the board beside the job file. Neither changes the board or needs a display.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ticad_edit::commands::job::board_settings;
use ticad_edit::commands::script::PluginState;
use ticad_engine::command::Params;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_fab::framework::{
    OutputDef, Registry, Schema, SettingKind, Settings, Snapshot, write_outputs_partial_ctx,
};
use ticad_project::{BoardSettings, JOB_EXT, ParamKind, layer_settings, parse_job_param};

const EXPORT_USAGE: &str = "\
ticad export — run one output generator without a window

USAGE:
  ticad export GENERATOR BOARD [-o DIR] [key=value ...]
  ticad export GENERATOR [BOARD] --help    the generator's settings

  -o DIR     output folder (default: the working directory)
  key=value  a setting of the generator; a list is comma-separated

SETTINGS:
  The generator's [[output]] settings in the ticad.toml beside the board apply first, as for
  `ticad job`, and each key=value replaces the stored value of that setting. Where ticad.toml has
  several entries for the generator, name= chooses one.

EXIT CODES:
  0  Every file written
  1  The board could not be read or the export failed
  2  Usage error
";

const JOB_USAGE: &str = "\
ticad job — run a whole output job without a window

USAGE:
  ticad job FILE [--variant V] [-o DIR] [--board BOARD]

  FILE           <name>.ticad_job, beside its board
  --variant V    assembly variant (or base) for the steps that name none
  -o DIR         output folder (default: outputs/<name> beside the board)
  --board BOARD  the board, if the job's folder holds several and none is named <name>

EXIT CODES:
  0  Every step succeeded
  1  A step failed, or the board or job could not be read
  2  Usage error
";

/// Why a run failed: a bad command line (exit 2) or a failed export or job (exit 1).
enum Failure {
    Usage(String),
    Failed(String),
}

use Failure::{Failed, Usage};

fn print(text: &str) {
    let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
}

#[derive(Default)]
struct Args {
    positional: Vec<String>,
    /// Options which take a value, in the order given.
    options: Vec<(String, String)>,
    help: bool,
}

impl Args {
    fn parse(args: &[String], valued: &[&str]) -> Result<Args, Failure> {
        let mut out = Args::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a == "-h" || a == "--help" {
                out.help = true;
            } else if valued.contains(&a.as_str()) {
                let value = it.next().filter(|v| !v.is_empty()).ok_or_else(|| Usage(format!("`{a}` needs a value")))?;
                if out.option(a).is_some() {
                    return Err(Usage(format!("`{a}` given twice")));
                }
                out.options.push((a.clone(), value.clone()));
            } else if a.starts_with('-') {
                return Err(Usage(format!("unknown option `{a}`")));
            } else {
                out.positional.push(a.clone());
            }
        }
        Ok(out)
    }

    fn option(&self, name: &str) -> Option<&str> {
        self.options.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// An engine whose commands and exporters include the user's plugins.
fn engine(plugins: &Arc<PluginState>) -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(ticad_edit::commands::registry_with(Arc::clone(plugins))));
    e.set_online_drc(false);
    e
}

fn open(e: &mut Engine, board: &Path, recover: bool) -> Result<(), Failure> {
    e.open_with_recovery(board, recover).map_err(|x| Failed(x.to_string()))?;
    for note in e.s().map(|s| s.notes.clone()).unwrap_or_default() {
        eprintln!("ticad: {note}");
    }
    Ok(())
}

fn kind_name(kind: SettingKind) -> &'static str {
    match kind {
        SettingKind::Text => "TEXT",
        SettingKind::Bool => "true|false",
        SettingKind::Int => "INTEGER",
        SettingKind::Float => "NUMBER",
        SettingKind::TextList => "LIST",
        SettingKind::Any => "VALUE",
    }
}

fn generator_help(id: &str, schema: &Schema) -> String {
    let mut out = format!(
        "ticad export {id} BOARD [-o DIR] [key=value ...]\n\n\
         Settings stored in ticad.toml beside the board apply first; key=value replaces them.\n\n\
         SETTINGS:\n"
    );
    if schema.fields.is_empty() {
        out.push_str("  none\n");
    }
    for f in &schema.fields {
        let required = if f.required { " (required)" } else { "" };
        out.push_str(&format!("  {}={}{required}\n        {}\n", f.name, kind_name(f.kind), f.description));
    }
    out
}

/// The `key=value` words as settings of `schema`, read as `job.add_step` reads them.
fn given(id: &str, schema: &Schema, words: &[String]) -> Result<toml::Table, Failure> {
    let mut out = toml::Table::new();
    for word in words {
        let (key, text) = word.split_once('=').ok_or_else(|| Usage(format!("`{word}` is not key=value")))?;
        let Some(spec) = schema.get(key) else {
            let known: Vec<&str> = schema.fields.iter().map(|f| f.name).collect();
            let known = if known.is_empty() { "it has none".to_owned() } else { format!("known: {}", known.join(", ")) };
            return Err(Usage(format!("unknown setting `{key}` of {id} ({known})")));
        };
        let kind = match spec.kind {
            SettingKind::Text => ParamKind::Text,
            SettingKind::Bool => ParamKind::Bool,
            SettingKind::Int => ParamKind::Int,
            SettingKind::Float => ParamKind::Float,
            SettingKind::TextList => ParamKind::TextList,
            SettingKind::Any => ParamKind::Any,
        };
        let value = parse_job_param(kind, text).map_err(|x| Usage(format!("{key}: {x}")))?;
        if out.insert(key.to_owned(), value).is_some() {
            return Err(Usage(format!("setting `{key}` given twice")));
        }
    }
    Ok(out)
}

/// What the generator runs with: the words over the settings stored with the board, as a job step
/// without job-level overrides has them.
fn settings(id: &str, schema: &Schema, board: &BoardSettings, words: &[String]) -> Result<Settings, Failure> {
    let own = given(id, schema, words)?;
    let merged = layer_settings(id, board, &toml::Table::new(), &own).map_err(|x| Usage(x.to_string()))?;
    let out = Settings::from_map(merged.into_iter().map(|(k, s)| (k, s.value)).collect());
    schema.validate(&out).map_err(Usage)?;
    Ok(out)
}

/// Generate as `job.run` does: from one snapshot of the board, with out-of-date zones refilled.
fn generate(e: &mut Engine, id: &str, registry: Registry, settings: Settings, dir: PathBuf) -> Result<Reply, EngineError> {
    let (source, name) = e.output_source()?;
    let generator = id.to_owned();
    let id = id.to_owned();
    Ok(e.run_job(
        "export",
        "Export",
        move |ctx| {
            let (board, warnings) = ticad_engine::refill_for_output(&source, ctx)?;
            let def = OutputDef { generator, settings, name: None };
            let report = write_outputs_partial_ctx(&Snapshot::new(board, name), &dir, &registry, &[def], &ctx.tasks(), None)?;
            Ok::<_, String>((report, warnings))
        },
        move |_, out| match out.and_then(|r| r) {
            Ok((report, warnings)) => {
                for w in warnings {
                    eprintln!("ticad export: {w}");
                }
                let mut text: String = report.files.iter().map(|f| format!("wrote {}\n", f.display())).collect();
                if report.errors.is_empty() {
                    let n = report.files.len();
                    text.push_str(&format!("{id}: done ({n} file{})", if n == 1 { "" } else { "s" }));
                    Reply::text(text)
                } else {
                    if !text.is_empty() {
                        print(&text);
                    }
                    let own = format!("{id}: ");
                    let why: Vec<&str> = report.errors.iter().map(|m| m.strip_prefix(&own).unwrap_or(m)).collect();
                    Reply::error(format!("{id}: failed: {}", why.join("\n")))
                }
            }
            Err(x) => Reply::error(format!("{id}: failed: {x}")),
        },
    ))
}

fn run_export(args: &[String], recover: bool) -> Result<(), Failure> {
    let args = Args::parse(args, &["-o"])?;
    let id = args.positional.first();
    let board = args.positional.get(1);
    if !args.help && (id.is_none() || board.is_none()) {
        return Err(Usage("give a GENERATOR and a BOARD".into()));
    }
    let plugins = PluginState::from_environment();
    let mut e = engine(&plugins);
    if let Some(board) = board {
        open(&mut e, Path::new(board), recover)?;
    }
    let registry = e.output_registry(&plugins.exporter_generators()).map_err(|x| Failed(x.to_string()))?;
    let ids: Vec<&str> = registry.ids().collect();
    let Some(id) = id else {
        print(&format!("{EXPORT_USAGE}\nGENERATORS:\n  {}", ids.join("\n  ")));
        return Ok(());
    };
    let Some(generator) = registry.get(id) else {
        return Err(Usage(format!("unknown generator `{id}` (known: {})", ids.join(", "))));
    };
    let schema = generator.settings();
    if args.help {
        print(&generator_help(id, &schema));
        return Ok(());
    }
    let stored = board_settings(&e, &registry).map_err(Failed)?;
    let settings = settings(id, &schema, &stored, &args.positional[2..])?;
    let dir = PathBuf::from(args.option("-o").unwrap_or("."));
    let reply = generate(&mut e, id, registry, settings, dir).map_err(|x| Failed(x.to_string()))?;
    if reply.is_error {
        return Err(Failed(reply.text));
    }
    print(&reply.text);
    Ok(())
}

/// The board of the job file `job` in `dir`: the only one there, or the one named like the job.
fn board_of(dir: &Path, job: &str) -> Result<PathBuf, Failure> {
    let entries = std::fs::read_dir(dir).map_err(|x| Failed(format!("{}: {x}", dir.display())))?;
    let mut boards: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "kicad_pcb"))
        // Autosave and hidden copies are not the design.
        .filter(|p| p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with(['.', '_'])))
        .collect();
    boards.sort();
    if let Some(i) = boards.iter().position(|p| p.file_stem().is_some_and(|s| s == job)) {
        return Ok(boards.swap_remove(i));
    }
    match boards.len() {
        1 => Ok(boards.swap_remove(0)),
        0 => Err(Failed(format!("{}: no .kicad_pcb beside the job file", dir.display()))),
        n => Err(Usage(format!("{n} boards beside the job file: name one with --board"))),
    }
}

fn folder(path: &Path) -> &Path {
    path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

fn run_output_job(args: &[String], recover: bool) -> Result<(), Failure> {
    let args = Args::parse(args, &["-o", "--variant", "--board"])?;
    if args.help {
        print(JOB_USAGE);
        return Ok(());
    }
    let [file] = args.positional.as_slice() else {
        return Err(Usage("give one job FILE".into()));
    };
    let file = Path::new(file);
    let name = file.file_stem().and_then(|s| s.to_str());
    let Some(name) = name.filter(|_| file.extension().is_some_and(|x| x == JOB_EXT)) else {
        return Err(Usage(format!("`{}` is not a .{JOB_EXT} file", file.display())));
    };
    let board = match args.option("--board") {
        Some(board) => {
            let board = PathBuf::from(board);
            // `job.run` reads the job beside the board, so that must be the file named.
            let same = |p: &Path| std::fs::canonicalize(folder(p)).ok();
            if same(&board).is_some_and(|d| Some(d) != same(file)) {
                return Err(Usage("the job file must be beside its board".into()));
            }
            board
        }
        None => board_of(folder(file), name)?,
    };
    let mut e = engine(&PluginState::from_environment());
    open(&mut e, &board, recover)?;
    let mut call = Params::new().text("job", name);
    for (option, param) in [("-o", "dir"), ("--variant", "variant")] {
        if let Some(value) = args.option(option) {
            call = call.text(param, value);
        }
    }
    let reply = e.invoke("job.run", call);
    if reply.is_error {
        return Err(Failed(reply.text));
    }
    print(&reply.text);
    Ok(())
}

fn status(command: &str, result: Result<(), Failure>) -> i32 {
    let (code, message) = match result {
        Ok(()) => return 0,
        Err(Usage(m)) => (2, format!("{m} (see `ticad {command} --help`)")),
        Err(Failed(m)) => (1, m),
    };
    eprintln!("ticad {command}: {message}");
    code
}

/// Run `ticad export` with the arguments after the subcommand and return the exit status.
pub fn export(args: &[String], recover: bool) -> i32 {
    status("export", run_export(args, recover))
}

/// Run `ticad job` with the arguments after the subcommand and return the exit status.
pub fn job(args: &[String], recover: bool) -> i32 {
    status("job", run_output_job(args, recover))
}
