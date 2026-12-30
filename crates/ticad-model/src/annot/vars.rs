//! Text variables (REQ_BRD_080, REQ_LIB_047, REQ_LIB_101). A text keeps its variables as
//! written in the file; [`resolve_text`] gives the string that rendering, checks and outputs
//! show. Board variables are the title block (title, revision, date, company, comments), board
//! thickness, the layer name and the user-defined project variables; footprint variables are
//! the fields and component parameters of the footprint the text belongs to, plus `${REF:FIELD}`
//! cross-references. A project revision stored in `.kicad_pro` (see
//! `ticad_project::RevisionInfo`) takes the place of the title block's revision and adds
//! `REVISION_DATE`, `REVISION_AUTHOR` and `REVISION_DESCRIPTION`.
//!
//! Naming rule: every variable name is case-insensitive, for built-in names, footprint fields
//! and user project variables alike. A built-in name wins over a user variable of the same name.
//!
//! No variable reads the clock: the date is a stored value. An undefined variable is left as
//! written. Substitution is bounded three ways: at most [`MAX_DEPTH`] nested levels, at most
//! [`MAX_EXPANSIONS`] substitutions per text, and no substitution once the output has reached
//! [`MAX_LEN`] bytes. A self-referencing variable therefore terminates, and a branching one
//! cannot make the output grow without bound.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::annot::TextItem;
use crate::board::{Board, Graphic, GraphicGeom};
use crate::ext::{self, ExtError};
use crate::footprint::Footprint;
use crate::layer::LayerId;
use crate::units::fmt_mm;
use ticad_sexpr::Sexpr;

/// How many nested variable levels are expanded before the reference is left as written.
pub const MAX_DEPTH: usize = 8;
/// Most variable substitutions one text may make; later references are left as written.
pub const MAX_EXPANSIONS: usize = 256;
/// Output length (bytes) past which no further substitution is made.
pub const MAX_LEN: usize = 4096;

/// KiCad's title block has nine comment lines.
pub const COMMENT_LINES: usize = 9;

/// Board-level text variables. Title, revision, date, company and comments are stored in the
/// file's `title_block` node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardVars {
    pub title: String,
    pub revision: String,
    /// The issue date as the user stored it (KiCad's `date`, variable `ISSUE_DATE`).
    pub date: String,
    pub company: String,
    /// Comment lines 1 to 9 (`COMMENT1` to `COMMENT9`).
    pub comments: [String; COMMENT_LINES],
    /// User-defined project variables, by name.
    pub user: BTreeMap<String, String>,
}

/// The text of `item` with its variables substituted. `footprint` is the footprint the text
/// belongs to, or None for board text. The item itself is not changed.
pub fn resolve_text(board: &Board, item: &TextItem, footprint: Option<&Footprint>) -> String {
    let mut ctx = Ctx { board, fp: footprint, layer: Some(item.layer), given: None, budget: MAX_EXPANSIONS };
    expand(&mut ctx, &item.text, 0)
}

/// Values a caller gives names of its own, such as the placeholders of an output path template.
/// They are asked before the board's at every level of nesting and are taken as they are.
/// `Some(None)` is a name of the caller's that has no value here.
pub type GivenVars<'a> = &'a dyn Fn(&str) -> Option<Option<String>>;

/// The value of the variable `name` for text that belongs to no item, such as an output path
/// template; None if it, or a variable its value uses, is not defined. Such text is on no layer,
/// so `${LAYER}` is defined only if `given` has it.
pub fn variable_value(board: &Board, name: &str, given: GivenVars) -> Option<String> {
    let mut ctx = Ctx { board, fp: None, layer: None, given: Some(given), budget: MAX_EXPANSIONS };
    let mut unresolved = Vec::new();
    let value = expand_with(&mut ctx, &format!("${{{name}}}"), 0, Some(&mut unresolved));
    unresolved.is_empty().then_some(value)
}

/// Returns the unresolved variable or field reference names in `item` (without `${...}`),
/// in expansion order, using the same resolver as [`resolve_text`].
pub fn unresolved_vars(board: &Board, item: &TextItem, footprint: Option<&Footprint>) -> Vec<String> {
    unresolved_vars_in_str(board, footprint, item.layer, &item.text)
}

/// Returns the unresolved variable or field reference names in raw string `text` on `layer`.
pub fn unresolved_vars_in_str(
    board: &Board,
    footprint: Option<&Footprint>,
    layer: LayerId,
    text: &str,
) -> Vec<String> {
    if !text.contains("${") {
        return Vec::new();
    }
    let mut ctx = Ctx { board, fp: footprint, layer: Some(layer), given: None, budget: MAX_EXPANSIONS };
    let mut out = Vec::new();
    expand_with(&mut ctx, text, 0, Some(&mut out));
    out
}

/// `item` with its variables substituted, for a consumer that lays out or checks the text.
/// Borrowed when the text has no variable, so plain text costs nothing.
pub fn resolved_text<'a>(board: &Board, fp: Option<&Footprint>, item: &'a TextItem) -> Cow<'a, TextItem> {
    if !item.text.contains("${") {
        return Cow::Borrowed(item);
    }
    let mut t = item.clone();
    t.text = resolve_text(board, item, fp);
    Cow::Owned(t)
}

/// `g` with the variables of its text substituted. Only text graphics change. `fp` is the
/// footprint the graphic belongs to, or None for board graphics.
pub fn resolved_graphic<'a>(board: &Board, fp: Option<&Footprint>, g: &'a Graphic) -> Cow<'a, Graphic> {
    let GraphicGeom::Text { item, .. } = &g.geom else {
        return Cow::Borrowed(g);
    };
    if !item.text.contains("${") {
        return Cow::Borrowed(g);
    }
    let text = resolve_text(board, item, fp);
    let mut out = g.clone();
    if let GraphicGeom::Text { item, .. } = &mut out.geom {
        item.text = text;
    }
    Cow::Owned(out)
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

/// The value of a user project variable (case-insensitive).
fn user_value(board: &Board, name: &str) -> Option<String> {
    board.vars.user.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
}

/// The value of a variable, or None if it is not defined.
fn lookup(board: &Board, fp: Option<&Footprint>, layer: Option<LayerId>, name: &str) -> Option<String> {
    if let Some((reference, field)) = name.split_once(':') {
        return footprint_value(board.footprint(reference)?, field);
    }
    if let Some(v) = fp.and_then(|f| footprint_value(f, name)) {
        return Some(v);
    }
    // A project revision, when set, is what `${REVISION}` shows; else the title block's.
    if let Some(v) = board.project_revision.variable(name) {
        return Some(v.to_owned());
    }
    let v = &board.vars;
    let upper = name.to_ascii_uppercase();
    let builtin = match upper.as_str() {
        "TITLE" => v.title.clone(),
        "REVISION" => v.revision.clone(),
        // KiCad's name for the title-block date.
        "DATE" | "ISSUE_DATE" => v.date.clone(),
        "COMPANY" => v.company.clone(),
        "THICKNESS" => format!("{}mm", fmt_mm(board.thickness())),
        "LAYER" => board.layer_name(layer?),
        _ => {
            if let Some(n) = upper.strip_prefix("COMMENT").and_then(|n| n.parse::<usize>().ok())
                && (1..=COMMENT_LINES).contains(&n) {
                    return Some(v.comments[n - 1].clone());
                }
            return user_value(board, name);
        }
    };
    Some(builtin)
}

struct Ctx<'a> {
    board: &'a Board,
    fp: Option<&'a Footprint>,
    /// None for text on no layer.
    layer: Option<LayerId>,
    given: Option<GivenVars<'a>>,
    /// Substitutions still allowed for this text.
    budget: usize,
}

fn expand(ctx: &mut Ctx, s: &str, depth: usize) -> String {
    expand_with(ctx, s, depth, None)
}

fn expand_with(
    ctx: &mut Ctx,
    s: &str,
    depth: usize,
    mut unresolved: Option<&mut Vec<String>>,
) -> String {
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
        rest = &after[end + 1..];
        let allowed = depth < MAX_DEPTH && ctx.budget > 0 && out.len() < MAX_LEN;
        let given = ctx.given.and_then(|g| g(name));
        // A given value is not itself a text with variables.
        let literal = given.is_some();
        match allowed.then(|| given.unwrap_or_else(|| lookup(ctx.board, ctx.fp, ctx.layer, name))).flatten() {
            Some(v) => {
                ctx.budget -= 1;
                if literal {
                    out.push_str(&v);
                } else {
                    let inner = expand_with(ctx, &v, depth + 1, unresolved.as_deref_mut());
                    out.push_str(&inner);
                }
            }
            None => {
                if !name.is_empty()
                    && let Some(u) = unresolved.as_deref_mut()
                {
                    u.push(name.to_owned());
                }
                out.push_str(whole);
            }
        }
    }
    out.push_str(rest);
    out
}

const TITLE_BLOCK: &str = "title_block";
const EXT_USER: &str = "vars.user.";
/// Extension keys written by earlier versions for the title-block values. They are removed on
/// write, since the title block now holds them.
const LEGACY_TITLE_KEYS: [&str; 3] = ["vars.title", "vars.revision", "vars.date"];

/// Read the board variables from the `kicad_pcb` node into `b`. The title block comes from
/// KiCad's `title_block` node; user variables from extension properties. Absent data leaves
/// them empty.
pub fn read(b: &mut Board, root: &Sexpr) {
    let mut vars = BoardVars::default();
    if let Some(tb) = root.child(TITLE_BLOCK) {
        let text = |head: &str| tb.child_str(head).unwrap_or_default().to_string();
        vars.title = text("title");
        vars.revision = text("rev");
        vars.date = text("date");
        vars.company = text("company");
        for c in tb.children("comment") {
            let n = c.arg(0).and_then(Sexpr::as_str).and_then(|n| n.parse::<usize>().ok());
            let v = c.arg(1).and_then(Sexpr::as_str);
            if let (Some(n), Some(v)) = (n, v)
                && (1..=COMMENT_LINES).contains(&n) {
                    vars.comments[n - 1] = v.to_string();
                }
        }
    }
    let text = |key: &str| ext::get(root, key).unwrap_or_default();
    for key in ext::keys(root) {
        if let Some(name) = key.strip_prefix(EXT_USER) {
            vars.user.insert(name.to_string(), text(&key));
        }
    }
    b.vars = vars;
}

/// Write the board variables into `root` (the `kicad_pcb` node). Empty title-block values are
/// omitted, and the `title_block` node is removed when all of them are empty. Empty user
/// variables remove their property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if root.as_list_mut().is_none() {
        return Err(ExtError::NotAList);
    }
    for key in ext::keys(root) {
        if key.starts_with(EXT_USER) {
            ext::remove(root, &key);
        }
    }
    for key in LEGACY_TITLE_KEYS {
        ext::remove(root, key);
    }
    let v = &b.vars;
    let mut tb = vec![Sexpr::atom(TITLE_BLOCK)];
    for (head, value) in [("title", &v.title), ("date", &v.date), ("rev", &v.revision), ("company", &v.company)] {
        if !value.is_empty() {
            tb.push(Sexpr::list(vec![Sexpr::atom(head), Sexpr::string(value.as_str())]));
        }
    }
    for (i, value) in v.comments.iter().enumerate() {
        if !value.is_empty() {
            tb.push(Sexpr::list(vec![Sexpr::atom("comment"), Sexpr::atom((i + 1).to_string()), Sexpr::string(value.as_str())]));
        }
    }
    let items = root.as_list_mut().expect("checked above");
    let pos = items.iter().position(|c| c.is(TITLE_BLOCK));
    match (tb.len() > 1, pos) {
        (true, Some(i)) => items[i] = Sexpr::list(tb),
        (true, None) => items.push(Sexpr::list(tb)),
        (false, Some(i)) => {
            items.remove(i);
        }
        (false, None) => {}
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
