//! `model.remap_paths` (T4.034, REQ_BRD_192, REQ_LIB_119): list the 3D model paths of the board
//! or of a footprint library, and rewrite them in bulk. On the board the change is one commit; a
//! library's files are rewritten in place and are not part of the board's history.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::PathBuf;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::model_paths::{apply_to_board, apply_to_library, board_refs, library_refs, parse_rules, plan, Change, ModelPathResolver, ModelRef, Status};
use ticad_lib::Resolver;

fn status_text(s: &Status) -> String {
    match s {
        Status::Found(_) => "found".into(),
        Status::Embedded => "embedded".into(),
        Status::Missing(p) => format!("missing: {}", p.display()),
        Status::Unresolved(e) => e.clone(),
    }
}

/// The `.pretty` directory `name` names: a library table nickname, or else a directory path.
fn library_dir(e: &Engine, resolver: &ModelPathResolver, name: &str) -> Result<PathBuf, String> {
    let (table, _) = Resolver::for_board(e.board_path().as_deref());
    match table.entries().into_iter().find(|r| r.entry.nickname == name) {
        Some(r) => r.location.map_err(|e| e.to_string()),
        None => resolver.expand(name),
    }
}

fn list_reply(refs: &[ModelRef]) -> String {
    let missing = refs.iter().filter(|r| !r.status.resolves()).count();
    let mut lines = vec![format!("{} 3D model path(s), {missing} not resolved", refs.len())];
    lines.extend(refs.iter().map(|r| format!("{}\t{}\t{}", r.owner, r.path, status_text(&r.status))));
    lines.join("\n")
}

fn change_reply(changes: &[Change], dry_run: bool) -> String {
    let verb = if dry_run { "would change" } else { "changed" };
    let mut lines = vec![format!("{verb} {} 3D model path(s)", changes.len())];
    lines.extend(changes.iter().map(|c| format!("{}\t{} -> {}\t{}", c.owner, c.old, c.new, status_text(&c.status))));
    lines.join("\n")
}

fn remap(e: &mut Engine, p: &Params) -> Result<String, String> {
    let rules = parse_rules(p.str("rules").unwrap_or_default())?;
    let dry_run = p.bool("dry_run").unwrap_or(false);
    let missing_only = p.bool("missing_only").unwrap_or(false);
    let resolver = ModelPathResolver::for_board(e.board_path().as_deref());
    let library = match p.str("library").map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => Some(library_dir(e, &resolver, name)?),
        None => None,
    };
    let refs = match &library {
        Some(dir) => library_refs(dir, &resolver).map_err(|e| e.to_string())?,
        None => board_refs(e.board().map_err(|e| e.0)?, &resolver),
    };
    if rules.is_empty() {
        return Ok(list_reply(&refs));
    }
    // A dry run and an apply report and write this one plan.
    let changes = plan(&refs, &rules, missing_only, &resolver);
    if !dry_run && !changes.is_empty() {
        match &library {
            Some(dir) => apply_to_library(dir, &changes).map_err(|e| e.to_string())?,
            None => {
                let paths = apply_to_board(e.board().map_err(|e| e.0)?, &changes);
                e.apply(vec![Op::SetBoardPart(BoardPart::ModelPaths(paths))]).map_err(|e| e.0)?;
            }
        }
    }
    Ok(change_reply(&changes, dry_run))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("model.remap_paths", "Remap 3D Model Paths");
    s.description = "List the 3D model paths of the board's footprints or of a footprint library with whether each resolves, and with rules rewrite them in bulk without moving or fetching any model file.".into();
    s.menu = Some("Edit/Global Edit".into());
    s.keywords = ["model", "3d", "path", "remap", "migrate", "step", "wrl", "library", "variable"].map(String::from).to_vec();
    s.mcp_name = Some("model_remap_paths".into());
    s.example = Some("model.remap_paths rules=var:KICAD10_3DMODEL_DIR=MY_3DMODEL_DIR".into());
    s.params = vec![
        ParamSpec::optional("rules", ParamType::Text, Value::Text(String::new())).doc(
            "Rewrite rules separated by `;`, each `kind:OLD=NEW`: `prefix` (leading text), `pattern` (regular expression, `$1` in NEW is its first group), `library` (a library directory, whole path components), `var` (a variable name; NEW is a name or a path). The first rule that changes a path wins. Empty: only list the paths.",
        ),
        ParamSpec::optional("dry_run", ParamType::Bool, Value::Bool(false)).doc("True lists the changes and makes none."),
        ParamSpec::optional("missing_only", ParamType::Bool, Value::Bool(false)).doc("True changes only paths that do not resolve."),
        ParamSpec::optional_keep("library", ParamType::Text).doc("A footprint library to work on instead of the board: a library table nickname or a .pretty directory."),
    ];
    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| match remap(e, p) {
            Ok(text) => Reply::text(text),
            Err(text) => Reply::error(text),
        }),
    )
}
