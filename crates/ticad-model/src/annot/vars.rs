//! Text variables (REQ_BRD_080, REQ_LIB_047, REQ_LIB_101). A text keeps its variables as
//! written in the file; [`resolve_text`] gives the string that rendering, checks and outputs
//! show. Board variables are title, revision, date, board thickness, the layer name and the
//! user-defined project variables; footprint variables are the fields and component parameters
//! of the footprint the text belongs to, plus `${REF:FIELD}` cross-references.
//!
//! No variable reads the clock: the date is a stored value. An undefined variable is left as
//! written, and substitution stops at [`MAX_DEPTH`] nested levels, so a variable that refers to
//! itself terminates.

use std::collections::BTreeMap;

use crate::annot::TextItem;
use crate::board::Board;
use crate::ext::{self, ExtError};
use crate::footprint::Footprint;
use crate::layer::LayerId;
use crate::units::fmt_mm;
use ticad_sexpr::Sexpr;

/// How many nested variable levels are expanded before the reference is left as written.
pub const MAX_DEPTH: usize = 8;

/// Board-level text variables that are stored with the design.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardVars {
    pub title: String,
    pub revision: String,
    /// The date as the user stored it.
    pub date: String,
    /// User-defined project variables, by name.
    pub user: BTreeMap<String, String>,
}

/// The text of `item` with its variables substituted. `footprint` is the footprint the text
/// belongs to, or None for board text. The item itself is not changed.
pub fn resolve_text(board: &Board, item: &TextItem, footprint: Option<&Footprint>) -> String {
    expand(board, footprint, item.layer, &item.text, 0)
}

/// The value of a footprint variable: Reference, Value, Description, Datasheet, or a field or
/// user property by name (case-insensitive).
fn footprint_value(fp: &Footprint, name: &str) -> Option<String> {
    match name.to_ascii_uppercase().as_str() {
        "REFERENCE" => Some(fp.reference.clone()),
        "VALUE" => Some(fp.value.clone()),
        "DESCRIPTION" => Some(fp.description.clone()),
        "DATASHEET" => Some(fp.datasheet.clone()),
        _ => fp.prop(name).map(str::to_string),
    }
}

/// The value of a variable, or None if it is not defined.
fn lookup(board: &Board, fp: Option<&Footprint>, layer: LayerId, name: &str) -> Option<String> {
    if let Some((reference, field)) = name.split_once(':') {
        return footprint_value(board.footprint(reference)?, field);
    }
    if let Some(v) = fp.and_then(|f| footprint_value(f, name)) {
        return Some(v);
    }
    Some(match name.to_ascii_uppercase().as_str() {
        "TITLE" => board.vars.title.clone(),
        "REVISION" => board.vars.revision.clone(),
        "DATE" => board.vars.date.clone(),
        "THICKNESS" => format!("{}mm", fmt_mm(board.thickness())),
        "LAYER" => board.layers.iter().find(|d| d.id == layer).map(|d| d.name()).unwrap_or_else(|| layer.name()),
        _ => return board.vars.user.get(name).cloned(),
    })
}

fn expand(board: &Board, fp: Option<&Footprint>, layer: LayerId, s: &str, depth: usize) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            // An unterminated reference is plain text.
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..end];
        let whole = &rest[start..start + 2 + end + 1];
        match (depth < MAX_DEPTH).then(|| lookup(board, fp, layer, name)).flatten() {
            Some(v) => out.push_str(&expand(board, fp, layer, &v, depth + 1)),
            None => out.push_str(whole),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

const EXT_TITLE: &str = "vars.title";
const EXT_REVISION: &str = "vars.revision";
const EXT_DATE: &str = "vars.date";
const EXT_USER: &str = "vars.user.";

/// Read the board variables from the `kicad_pcb` node into `b`. Absent data leaves them empty.
pub fn read(b: &mut Board, root: &Sexpr) {
    let text = |key: &str| ext::get(root, key).unwrap_or_default();
    let mut vars = BoardVars { title: text(EXT_TITLE), revision: text(EXT_REVISION), date: text(EXT_DATE), user: BTreeMap::new() };
    for key in ext::keys(root) {
        if let Some(name) = key.strip_prefix(EXT_USER) {
            vars.user.insert(name.to_string(), text(&key));
        }
    }
    b.vars = vars;
}

/// Write the board variables into `root` (the `kicad_pcb` node). Empty values remove their
/// property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    for key in ext::keys(root) {
        if key.starts_with(EXT_USER) {
            ext::remove(root, &key);
        }
    }
    let v = &b.vars;
    for (key, value) in [(EXT_TITLE, &v.title), (EXT_REVISION, &v.revision), (EXT_DATE, &v.date)] {
        set_or_remove(root, key, value)?;
    }
    for (name, value) in &v.user {
        set_or_remove(root, &format!("{EXT_USER}{name}"), value)?;
    }
    Ok(())
}

fn set_or_remove(root: &mut Sexpr, key: &str, value: &str) -> Result<(), ExtError> {
    if value.is_empty() {
        ext::remove(root, key);
        Ok(())
    } else {
        ext::set(root, key, value)
    }
}

/// True if the board variables differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.vars != b.vars
}
