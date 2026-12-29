//! `footprint.update` (T3.155, `REQ_BRD_178` to `REQ_BRD_180`, `REQ_LIB_107`): replace placed
//! footprints with their current library versions. The work is `ticad_lib::update`.

use std::collections::BTreeSet;

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::SelectionHandle;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_lib::library::FootprintLibs;
use ticad_lib::update::{update, Keep, Options, Scope, Update};

const DEFAULT_LIMIT: i64 = 200;

/// What the summary line of a preview starts with, before the number of footprints to change.
pub const PREVIEW_SUMMARY: &str = "footprint update preview: ";
/// What a truncated preview says after the number of differences it left out.
pub const PREVIEW_TRUNCATED: &str = " more differences; raise `limit` to list them";

fn scope(p: &Params, selection: &SelectionHandle) -> Result<Scope, String> {
    let name = p.str("scope").unwrap_or("all").trim().to_ascii_lowercase();
    let pattern = p.str("match").unwrap_or_default().trim().to_owned();
    let patterned = |make: fn(String) -> Scope| {
        if pattern.is_empty() {
            Err(format!("`match` is needed with scope {name}"))
        } else {
            Ok(make(pattern.clone()))
        }
    };
    let scope = match name.as_str() {
        "" | "all" => Scope::All,
        "selection" => Scope::Selection(selection.items().into_iter().collect::<BTreeSet<_>>()),
        "reference" => return patterned(Scope::Reference),
        "value" => return patterned(Scope::Value),
        "library_id" => return patterned(Scope::LibraryId),
        other => return Err(format!("unknown scope `{other}` (all, selection, reference, value or library_id)")),
    };
    if !pattern.is_empty() {
        return Err("`match` goes with scope reference, value or library_id".to_owned());
    }
    Ok(scope)
}

fn options(p: &Params) -> Options {
    let keep = Keep::default();
    let flag = |name: &str, default: bool| p.bool(name).unwrap_or(default);
    Options {
        keep: Keep {
            text_positions: flag("keep_text_positions", keep.text_positions),
            text_content: flag("keep_text_content", keep.text_content),
            text_effects: flag("keep_text_effects", keep.text_effects),
            fabrication: flag("keep_fabrication", keep.fabrication),
            overrides: flag("keep_overrides", keep.overrides),
            models: flag("keep_models", keep.models),
        },
        remove_missing: flag("remove_missing", false),
    }
}

/// The footprints left alone and the pad numbers that are gone.
fn notes(result: &Update) -> Vec<String> {
    let mut out = Vec::new();
    for c in &result.changed {
        for pad in &c.lost_pads {
            let net = if pad.net.is_empty() { String::new() } else { format!(" (net {})", pad.net) };
            out.push(format!("{}: pad {}{net} is not in the library footprint; its copper stays", c.reference, pad.number));
        }
    }
    out.extend(result.skipped.iter().map(|(reference, why)| format!("skipped {reference}: {why}")));
    out
}

/// The differences as a table: a summary line, a header and a row each, at most `limit`.
fn preview(result: &Update, limit: usize) -> String {
    // One cell, whatever its text holds.
    let cell = |s: &str| s.replace(char::is_control, " ");
    let mut lines = vec![format!(
        "{PREVIEW_SUMMARY}{} to change, {} up to date, {} skipped",
        result.changed.len(),
        result.unchanged,
        result.skipped.len()
    )];
    let total: usize = result.changed.iter().map(|c| c.differences.len()).sum();
    if total > 0 {
        lines.push("reference\tlibrary item\titem\tproperty\tnow\tafter".to_owned());
    }
    let rows = result.changed.iter().flat_map(|c| {
        c.differences.iter().map(|d| [&c.reference, &c.lib_id, &d.item, &d.property, &d.current, &d.new].map(|s| cell(s)).join("\t"))
    });
    lines.extend(rows.take(limit));
    if total > limit {
        lines.push(format!("{}{PREVIEW_TRUNCATED}", total - limit));
    }
    lines.extend(notes(result));
    lines.join("\n")
}

fn run(e: &mut Engine, p: &Params, selection: &SelectionHandle) -> Result<String, String> {
    let scope = scope(p, selection)?;
    let limit = usize::try_from(p.int("limit").unwrap_or(DEFAULT_LIMIT)).map_err(|_| "`limit` cannot be negative")?;
    let libs = FootprintLibs::new(&[], e.board_path().as_deref());
    let session = e.s().map_err(|e| e.to_string())?;
    if let Some(expected) = p.int("expected_rev")
        && expected >= 0
        && u64::try_from(expected) != Ok(session.rev())
    {
        return Err(format!("the board changed since the preview (expected rev {expected}, current rev {})", session.rev()));
    }
    let result = update(session, &libs, &scope, &options(p));
    if result.changed.is_empty() && result.unchanged == 0 && result.skipped.is_empty() {
        return Err(match scope {
            Scope::Selection(_) => "no footprint is selected; select footprints or use another scope".to_owned(),
            _ => "no footprint on the board is in that scope".to_owned(),
        });
    }
    if p.bool("preview").unwrap_or(false) {
        return Ok(preview(&result, limit));
    }
    let mut lines = vec![format!(
        "updated {} footprint(s); {} up to date, {} skipped",
        result.changed.len(),
        result.unchanged,
        result.skipped.len()
    )];
    lines.extend(notes(&result));
    if !result.ops.is_empty() {
        e.apply(result.ops).map_err(|e| e.to_string())?;
    }
    Ok(lines.join("\n"))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("footprint.update", "Update Footprints from Library");
    s.description = "Replace placed footprints with their current library versions, keeping position, rotation, side, reference and nets, with a preview of every difference.".into();
    s.keywords = ["footprint", "library", "update", "refresh", "replace", "lib"].map(str::to_owned).to_vec();
    let keep = Keep::default();
    let flag = |name: &str, default: bool, doc: &str| ParamSpec::optional(name, ParamType::Bool, Value::Bool(default)).doc(doc);
    s.params = vec![
        ParamSpec::optional("scope", ParamType::Text, Value::Text("all".into()))
            .choices(["all", "selection", "reference", "value", "library_id"])
            .doc("Which footprints: all, the selection, or those whose reference, value or library identifier matches."),
        ParamSpec::optional("match", ParamType::Text, Value::Text(String::new()))
            .doc("With scope reference, value or library_id: the patterns (* and ?), separated by commas."),
        flag("preview", false, "List the differences without changing the board."),
        flag("keep_text_positions", keep.text_positions, "Keep where the fields and texts are."),
        flag("keep_text_content", keep.text_content, "Keep the words of the library's own fields and texts."),
        flag("keep_text_effects", keep.text_effects, "Keep the layers, size, style and visibility of fields and texts."),
        flag("keep_fabrication", keep.fabrication, "Keep the fabrication attributes and pad fabrication properties."),
        flag("keep_overrides", keep.overrides, "Keep the clearance, mask, paste, zone connection and thermal overrides."),
        flag("keep_models", keep.models, "Keep the 3D models."),
        flag("remove_missing", false, "Remove the fields and texts that the library footprint does not have."),
        ParamSpec::optional("limit", ParamType::Int, Value::Int(DEFAULT_LIMIT)).doc("The most differences a preview lists."),
        ParamSpec::optional("expected_rev", ParamType::Int, Value::Int(-1))
            .doc("Expected board revision from a preview; fails if the board changed."),
    ];
    s.menu = Some("File/Libraries".into());
    s.mcp_name = Some("footprint_update".into());
    s.example = Some("footprint.update reference R*".into());
    let selection = reg.selection();
    reg.register(
        s,
        Box::new(move |e: &mut Engine, p: &Params| match run(e, p, &selection) {
            Ok(text) => Reply::text(text),
            Err(message) => Reply::error(message),
        }),
    )
}
