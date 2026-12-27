//! `lib.filter` (T4.033, REQ_LIB_102): the parts of the footprint libraries whose component
//! parameters pass a filter. The query is `ticad_lib::param_filter`; it changes nothing.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::ops::ControlFlow;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::param_filter::{matching, parse_filters, scan, sources};
use ticad_lib::Resolver;

const DEFAULT_LIMIT: i64 = 200;

fn filter(e: &Engine, p: &Params) -> Reply {
    let filters = match parse_filters(p.str("filter").unwrap_or_default()) {
        Ok(f) => f,
        Err(m) => return Reply::error(m),
    };
    let Ok(limit) = usize::try_from(p.int("limit").unwrap_or(DEFAULT_LIMIT)) else {
        return Reply::error("`limit` cannot be negative");
    };
    let (resolver, table_problems) = Resolver::for_board(e.board_path().as_deref());
    let (mut libs, mut problems) = sources(&resolver);
    if let Some(nick) = p.str("library").map(str::trim).filter(|s| !s.is_empty()) {
        libs.retain(|l| l.nickname == nick);
        if libs.is_empty() {
            let why = match resolver.library_dir(nick) {
                Err(e) => e.to_string(),
                Ok(_) => "the library is hidden".to_owned(),
            };
            return Reply::error(format!("no readable library `{nick}` in the library tables: {why}"));
        }
        // Those are the other entries' problems: the one asked for resolved.
        problems.clear();
    }
    problems.splice(0..0, table_problems.iter().map(ToString::to_string));
    let mut lines = Vec::new();
    let mut found = 0usize;
    problems.extend(scan(&libs, 256, |batch| {
        for part in matching(&batch, &filters) {
            found += 1;
            if lines.len() < limit {
                let mut line = part.id();
                let mut shown: Vec<&str> = Vec::new();
                for f in &filters {
                    let name = f.name();
                    if name.eq_ignore_ascii_case("name") || shown.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                        continue;
                    }
                    shown.push(name);
                    // One part is one line of tab-separated cells, whatever its text holds.
                    let text = part.get(name).unwrap_or_default().replace(char::is_control, " ");
                    line.push_str(&format!("\t{name}={text}"));
                }
                lines.push(line);
            }
        }
        ControlFlow::Continue(())
    }));
    if found > lines.len() {
        lines.push(format!("{} more parts match; raise `limit` to list them", found - lines.len()));
    }
    if found == 0 {
        lines.push("no parts match".to_owned());
    }
    lines.extend(problems.iter().map(|p| format!("warning: {p}")));
    Reply::text(lines.join("\n"))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("lib.filter", "Filter Library Parts");
    s.description = "List the footprint library parts whose component parameters pass a filter, from the libraries of the project and global library tables.".into();
    s.keywords = ["lib", "library", "filter", "parameter", "parametric", "search", "part", "footprint"].map(str::to_owned).to_vec();
    s.params = vec![
        ParamSpec::required("filter", ParamType::Text)
            .doc("Filters `parameter op value`, combined with `;`, `&&` or `and`; op is =, !=, <, <=, >, >= or ~ (contains). A value may carry an SI prefix and unit: `capacitance >= 100 nF and package = 0603`. `name` and `library` are the part's own. Only double quotes protect a separator inside a value.")
            .rest(),
        ParamSpec::optional_keep("library", ParamType::Text).doc("Only the library with this nickname."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(DEFAULT_LIMIT)).doc("The most parts to list."),
    ];
    s.menu = Some("File/Library tables".into());
    s.example = Some("lib.filter capacitance >= 100 nF".into());
    s.read_only = true;
    reg.register(s, Box::new(|e: &mut Engine, p: &Params| filter(e, p)))?;
    Ok(())
}
