//! Headless `ticad import` subcommand (T4.085, REQ_LIB_182, ARCH_API_007, ARCH_IO_003).
//!
//! It runs `import.board`, the command behind the File/Import dialog, and saves the result. The
//! options are that command's parameters, so a parameter added there is an option here.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use ticad_edit::params::ParamSpec;
use ticad_engine::command::Params;

/// Why the run failed: a bad command line (exit 2) or a failed import or write (exit 1).
enum Failure {
    Usage(String),
    Failed(String),
}

use Failure::{Failed, Usage};

#[derive(Debug, Default)]
struct Options {
    file: String,
    output: String,
    report: Option<String>,
    /// `import.board` parameters given as `--name value`.
    params: Vec<(String, String)>,
    drop: Vec<String>,
}

fn help(params: &[ParamSpec]) -> String {
    let mut out = String::from(
        "ticad import — translate another tool's board file\n\n\
         USAGE:\n  ticad import FILE -o BOARD [OPTIONS]\n\n\
         OPTIONS:\n\
         \x20 -o BOARD           Board file to write (required)\n\
         \x20 --report FILE      Write the translation report to FILE instead of stdout\n\
         \x20 --drop LAYER       Drop a foreign layer (repeatable)\n",
    );
    for p in params.iter().filter(|p| p.name != "file") {
        let value = if p.name == "map" { "FILE|k=v,...".to_owned() } else { p.name.to_uppercase() };
        out.push_str(&format!("  --{} {value}\n        {}\n", p.name, p.doc));
    }
    out.push_str(
        "\nA --map FILE holds one FOREIGN=NATIVE per line; lines starting with # are comments.\n\n\
         EXIT CODES:\n  0  Board and report written\n  1  The import or a write failed\n  2  Usage error\n",
    );
    out
}

fn parse(args: &[String], params: &[ParamSpec]) -> Result<Options, Failure> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with('-') {
            if !o.file.is_empty() {
                return Err(Usage(format!("unexpected argument `{arg}`")));
            }
            o.file.clone_from(arg);
            continue;
        }
        let name = arg.strip_prefix("--").filter(|n| *n != "file" && params.iter().any(|p| p.name == *n));
        if !matches!(arg.as_str(), "-o" | "--report" | "--drop") && name.is_none() {
            return Err(Usage(format!("unknown option `{arg}`")));
        }
        let Some(value) = it.next().filter(|v| !v.is_empty()) else {
            return Err(Usage(format!("`{arg}` needs a value")));
        };
        match arg.as_str() {
            "-o" => o.output.clone_from(value),
            "--report" => o.report = Some(value.clone()),
            // A layer name with a separator would be read as more than one mapping.
            "--drop" if value.contains(['=', ',', ';']) => {
                return Err(Usage(format!("`--drop {value}`: a layer name has no `=`, `,` or `;`")));
            }
            "--drop" => o.drop.push(value.clone()),
            _ => o.params.extend(name.map(|n| (n.to_owned(), value.clone()))),
        }
    }
    if o.file.is_empty() {
        return Err(Usage("no input FILE".into()));
    }
    if o.output.is_empty() {
        return Err(Usage("no output board: give -o BOARD".into()));
    }
    Ok(o)
}

/// The file `path` names, however it is spelled, whether or not it exists yet.
fn target(path: &str) -> PathBuf {
    let path = Path::new(path);
    path.canonicalize().unwrap_or_else(|_| {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        match (dir.canonicalize(), path.file_name()) {
            (Ok(dir), Some(name)) => dir.join(name),
            _ => path.to_owned(),
        }
    })
}

/// Writing over the input would destroy the source board, and a report written over the output
/// would destroy the translated one.
fn check_paths(o: &Options) -> Result<(), Failure> {
    let (input, output) = (target(&o.file), target(&o.output));
    if input == output {
        return Err(Usage(format!("`-o {}` is the input file", o.output)));
    }
    if let Some(report) = &o.report
        && [input, output].contains(&target(report))
    {
        return Err(Usage(format!("`--report {report}` is the input or the output board")));
    }
    Ok(())
}

/// `--map`: the lines of a mapping file, or the mapping itself.
fn layer_spec(value: &str) -> Result<String, Failure> {
    if Path::new(value).is_file() {
        let text = std::fs::read_to_string(value).map_err(|e| Failed(format!("{value}: {e}")))?;
        let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
        Ok(lines.filter(|l| !l.is_empty() && !l.starts_with('#')).collect::<Vec<_>>().join(","))
    } else if value.contains('=') {
        Ok(value.to_owned())
    } else {
        Err(Usage(format!("`--map {value}`: not a file, and not FOREIGN=NATIVE")))
    }
}

fn import(args: &[String]) -> Result<(), Failure> {
    let mut e = ticad_dsl::front_end_engine();
    e.set_online_drc(false);
    let registry = ticad_edit::commands::registry_from_environment();
    let params = registry.get("import.board").map(|s| s.params.clone()).unwrap_or_default();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        let _ = write!(std::io::stdout(), "{}", help(&params));
        return Ok(());
    }
    let o = parse(args, &params)?;
    check_paths(&o)?;

    let mut call = Params::new().text("file", &o.file);
    let mut map = Vec::new();
    for (name, value) in &o.params {
        if name == "map" {
            map.push(layer_spec(value)?);
        } else {
            call = call.text(name, value);
        }
    }
    // Dropped layers come last, so they win over a mapping of the same layer.
    map.extend(o.drop.iter().map(|layer| format!("{layer}=-")));
    if !map.is_empty() {
        call = call.text("map", &map.join(","));
    }

    let reply = e.invoke("import.board", call);
    if reply.is_error {
        return Err(Failed(reply.text));
    }
    if let Some(w) = &reply.warning {
        eprintln!("ticad import: {w}");
    }
    // The reply is the translation report followed by the board summary.
    let summary = e.info().map_err(|err| Failed(err.to_string()))?;
    let report = reply.text.strip_suffix(&summary).unwrap_or(&reply.text);

    let saved = e.save(Some(Path::new(&o.output))).map_err(|err| Failed(format!("save failed: {err}")))?;
    match &o.report {
        Some(path) => {
            std::fs::write(path, report).map_err(|err| Failed(format!("{path}: {err}")))?;
            let _ = writeln!(std::io::stdout(), "{saved}");
        }
        None => {
            let _ = writeln!(std::io::stdout(), "{report}{saved}");
        }
    }
    Ok(())
}

/// Run `ticad import` with the arguments after the subcommand and return the exit status.
pub fn run(args: &[String]) -> i32 {
    let (code, message) = match import(args) {
        Ok(()) => return 0,
        Err(Usage(m)) => (2, format!("{m} (see `ticad import --help`)")),
        Err(Failed(m)) => (1, m),
    };
    eprintln!("ticad import: {message}");
    code
}
