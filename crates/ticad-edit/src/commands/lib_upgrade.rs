//! `lib.upgrade` (T3.159, REQ_LIB_083): rewrite the footprints of older file-format versions in the
//! current one, for the native libraries of the library tables, as one background job with one
//! task per file. The rewrite is `ticad_lib::upgrade`. It does not change the board, so it makes
//! no history entry.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::jobs::JobClass;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::Resolver;
use ticad_lib::upgrade::{targets, upgrade};

const ID: &str = "lib.upgrade";

fn run(e: &mut Engine, p: &Params) -> Result<String, String> {
    let (resolver, problems) = Resolver::for_board(e.board_path().as_deref());
    // Commas separate nicknames; so do spaces, except within a nickname that exists.
    let names: Vec<String> = p
        .str("library")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .flat_map(|n| if resolver.entry(n).is_some() { vec![n] } else { n.split_whitespace().collect() })
        .map(str::to_owned)
        .collect();
    let libraries = targets(&resolver, &names)?;
    let dry_run = p.bool("dry_run").unwrap_or(false);
    let handle = e.jobs().spawn(JobClass::Background, ID, move |ctx| upgrade(&libraries, dry_run, &ctx.tasks()));
    let Some(Ok(report)) = handle.recv() else { return Err("the upgrade job did not finish".to_owned()) };
    let mut out = report.to_text();
    for problem in problems {
        out.push_str(&format!("\nwarning: {problem}"));
    }
    Ok(out)
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new(ID, "Upgrade Footprint Libraries");
    s.description = "Rewrite the footprints that are in an older file-format version (the KiCad 5 module form included) in the current one, in the named native libraries or in all of them, replacing a file only when the new one reads as the same footprint (which cannot be undone; dry_run=true only reports), skipping read-only libraries and legacy .mod libraries (which have no reader), and reply with the files upgraded, unchanged and failed.".into();
    s.menu = Some("File/Libraries".into());
    s.keywords = ["library", "footprint", "upgrade", "format", "version", "convert", "migrate", "batch"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::optional("library", ParamType::TextList, Value::Text("all".into()))
            .rest()
            .doc("Library nicknames (see lib.table_list), e.g. [\"Mine\", \"Parts\"] or Mine,Parts, or all for every library of the tables (default all)."),
        ParamSpec::optional("dry_run", ParamType::Bool, Value::Bool(false)).doc("Only report what would be upgraded and change nothing (default false)."),
    ];
    s.example = Some("lib.upgrade Mine dry_run=true".into());
    s.long = true;
    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| match run(e, p) {
            Ok(text) => Reply::text(text),
            Err(message) => Reply::error(format!("{ID}: {message}")),
        }),
    )
}
