//! `lib.compare` (T3.098, `REQ_LIB_108`, `REQ_BRD_183`): how the placed footprints differ from
//! their library sources. The comparison is `ticad_lib::compare`; it changes nothing.

use std::collections::BTreeSet;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use ticad_engine::command::{Params, Value};
use ticad_engine::library_compare::differences;
use ticad_engine::structure::FootprintLibs;
use ticad_engine::{Engine, Reply};
use ticad_lib::compare::{report, Tolerance};
use ticad_model::Board;

const DEFAULT_LIMIT: i64 = 200;

/// The footprints `scope` names, by index; `None` for all of them.
fn chosen(board: &Board, scope: &str, selection: &SelectionHandle) -> Result<Option<BTreeSet<usize>>, String> {
    let indices = |matches: &dyn Fn(&ticad_model::footprint::Footprint) -> bool| -> BTreeSet<usize> {
        board.footprints.iter().enumerate().filter(|(_, f)| matches(f)).map(|(i, _)| i).collect()
    };
    match scope {
        "" | "all" => Ok(None),
        "selection" => {
            let selected: BTreeSet<String> = selection.items().into_iter().collect();
            let found = indices(&|f| selected.contains(&f.uuid));
            if found.is_empty() {
                return Err("no footprint is selected; select footprints or name them".to_owned());
            }
            Ok(Some(found))
        }
        names => {
            let mut out = BTreeSet::new();
            for name in names.split([',', ' ']).filter(|n| !n.is_empty()) {
                let found = indices(&|f| f.reference == name || f.uuid == name);
                if found.is_empty() {
                    return Err(format!("no footprint `{name}` on the board"));
                }
                out.extend(found);
            }
            Ok(Some(out))
        }
    }
}

fn compare(e: &Engine, p: &Params, selection: &SelectionHandle) -> Result<String, String> {
    let board = &e.s().map_err(|e| e.to_string())?.board;
    let only = chosen(board, p.str("scope").unwrap_or_default().trim(), selection)?;
    let tolerance = p.length("tolerance").map_or_else(Tolerance::default, Tolerance::within);
    let limit = usize::try_from(p.int("limit").unwrap_or(DEFAULT_LIMIT)).map_err(|_| "`limit` cannot be negative")?;
    let libs = FootprintLibs::new(&[], e.board_path().as_deref());
    let statuses = differences(board, &libs, &tolerance, |i| only.as_ref().is_none_or(|o| o.contains(&i)));
    Ok(report(board, &statuses, limit))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("lib.compare", "Compare Footprints with Library");
    s.description = "List how placed footprints differ from their library sources, as a table of the library's and the board's values that also names the footprints whose library item cannot be found.".into();
    s.keywords = ["lib", "library", "footprint", "compare", "difference", "mismatch", "check", "update"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::optional_keep("scope", ParamType::Text)
            .doc("Which footprints: all (default), selection, or references or uuids separated by commas."),
        ParamSpec::optional_keep("tolerance", ParamType::Length)
            .unit("mm")
            .doc("Positions and sizes this close are the same (default: positions within 10 nm, sizes exact)."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(DEFAULT_LIMIT)).doc("The most differences to list."),
    ];
    s.menu = Some("File/Libraries".into());
    s.example = Some("lib.compare R1,R2".into());
    s.read_only = true;
    let selection = reg.selection();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| match compare(e, p, &selection) {
            Ok(text) => Reply::text(text),
            Err(message) => Reply::error(message),
        }),
    )
}
