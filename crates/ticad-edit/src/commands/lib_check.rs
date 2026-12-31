//! `lib.check` and `lib.report` (T3.161, REQ_LIB_057, REQ_LIB_087): check every footprint of a
//! library against the user's library rules, and write the documentation report of a library, as
//! one background job with one task per footprint. The work is `ticad_lib::lib_check` and
//! `ticad_lib::report`. Neither changes the board or the library.

use std::path::{Path, PathBuf};

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::jobs::JobClass;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::Resolver;
use ticad_lib::check::LibRules;
use ticad_lib::lib_check::{Uncached, check_library};
use ticad_lib::report::{Format, document_library};

const CHECK: &str = "lib.check";
const REPORT: &str = "lib.report";
/// The most lines of violations, or footprints of the report, that a reply lists.
const REPLY_LIMIT: usize = 200;

/// A file argument: `${VAR}` expands as in a library table, and a relative path is relative to
/// the board's directory when a board is open.
fn file(e: &Engine, resolver: &Resolver, text: &str) -> Result<PathBuf, String> {
    let path = resolver.expand(text).map_err(|e| e.to_string())?;
    let board = e.board_path();
    let dir = board.as_deref().and_then(Path::parent).filter(|_| path.is_relative());
    Ok(dir.map_or_else(|| path.clone(), |d| d.join(&path)))
}

/// The `out` argument: the file and the format its extension asks for. Other extensions are
/// refused, so that a report never takes the place of a design or library file.
fn out_file(e: &Engine, resolver: &Resolver, p: &Params) -> Result<Option<(PathBuf, Format)>, String> {
    let Some(text) = p.str("out").map(str::trim).filter(|t| !t.is_empty()) else { return Ok(None) };
    let path = file(e, resolver, text)?;
    let format = Format::from_path(&path).ok_or_else(|| format!("`out={text}` must end in .txt, .csv or .json"))?;
    Ok(Some((path, format)))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The library the command names, and its directory.
fn library(resolver: &Resolver, p: &Params) -> Result<(String, PathBuf), String> {
    let name = p.str("library").unwrap_or_default().trim().to_owned();
    if resolver.entry(&name).is_none() {
        return Err(format!("unknown library `{name}`: see lib.table_list"));
    }
    let dir = resolver.library_dir(&name).map_err(|e| e.to_string())?;
    Ok((name, dir))
}

fn check(e: &mut Engine, p: &Params) -> Result<String, String> {
    let (resolver, _) = Resolver::for_board(e.board_path().as_deref());
    let (name, dir) = library(&resolver, p)?;
    let rules = match p.str("rules").map(str::trim).filter(|t| !t.is_empty()) {
        None => LibRules::default(),
        Some(text) => {
            let path = file(e, &resolver, text)?;
            let source = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            LibRules::parse(&source).map_err(|problems| format!("{}:\n{}", path.display(), problems.join("\n")))?
        }
    };
    let out = out_file(e, &resolver, p)?;
    let handle = e.jobs().spawn(JobClass::Background, CHECK, move |ctx| check_library(&Uncached::open(dir), &rules, &ctx.tasks()));
    let Some(Ok(report)) = handle.recv() else { return Err("the library check did not finish".to_owned()) };
    let mut report = report.map_err(|e| e.to_string())?;
    report.library = name;
    match out {
        Some((path, format)) => {
            write(&path, &report.render(format))?;
            Ok(format!("{}\nwritten to {}", report.summary(), path.display()))
        }
        None => Ok(report.to_text(Some(REPLY_LIMIT))),
    }
}

fn document(e: &mut Engine, p: &Params) -> Result<String, String> {
    let (resolver, _) = Resolver::for_board(e.board_path().as_deref());
    let (name, dir) = library(&resolver, p)?;
    let out = out_file(e, &resolver, p)?;
    let handle = e
        .jobs()
        .spawn(JobClass::Background, REPORT, move |ctx| document_library(&Uncached::open(dir), &LibRules::default(), &ctx.tasks()));
    let Some(Ok(doc)) = handle.recv() else { return Err("the library report did not finish".to_owned()) };
    let mut doc = doc.map_err(|e| e.to_string())?;
    doc.library = name;
    match out {
        Some((path, format)) => {
            write(&path, &doc.render(format))?;
            Ok(format!("library report of {}: {} footprints\nwritten to {}", doc.library, doc.entries.len(), path.display()))
        }
        None => Ok(doc.to_text(Some(REPLY_LIMIT))),
    }
}

fn library_param() -> ParamSpec {
    ParamSpec::required("library", ParamType::Text).doc("Nickname of a native library of the tables (see lib.table_list).")
}

fn out_param() -> ParamSpec {
    ParamSpec::optional("out", ParamType::Text, Value::Text(String::new()))
        .doc("Write the report to this .txt, .csv or .json file; a relative path is relative to the board. Without it the reply holds the text report.")
}

fn add(reg: &mut Registry, mut s: CommandSpec, run: fn(&mut Engine, &Params) -> Result<String, String>) -> Result<(), String> {
    let id = s.id.clone();
    s.menu = Some("File/Libraries".into());
    s.read_only = true;
    s.long = true;
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| match run(e, p) {
            Ok(text) => Reply::text(text),
            Err(message) => Reply::error(format!("{id}: {message}")),
        }),
    )
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new(CHECK, "Check Footprint Library");
    s.description = "Run the footprint checker on every footprint of a library, with the library rules of a rule file (silk_clearance, courtyard_margin, line_width, text_height, text_thickness, required_field, footprint_name), and reply with or write the violations per footprint.".into();
    s.keywords = ["library", "footprint", "check", "rules", "quality", "lint", "naming", "courtyard", "silkscreen"].map(str::to_owned).to_vec();
    s.params = vec![
        library_param(),
        ParamSpec::optional("rules", ParamType::Text, Value::Text(String::new())).doc(
            "Library rule file in .kicad_dru syntax, e.g. (rule \"silk\" (constraint silk_clearance (min 0.15mm))). Without it only the footprint checker runs.",
        ),
        out_param(),
    ];
    s.example = Some("lib.check Mine rules=library.kicad_dru out=check.csv".into());
    add(reg, s, check)?;

    let mut s = CommandSpec::new(REPORT, "Export Library Report");
    s.description = "Document every footprint of a library: name, description, keywords, pad count, dimensions, attributes and footprint check status, as a reply or a file.".into();
    s.keywords = ["library", "footprint", "report", "documentation", "export", "list", "review"].map(str::to_owned).to_vec();
    s.params = vec![library_param(), out_param()];
    s.example = Some("lib.report Mine out=library.csv".into());
    add(reg, s, document)
}
